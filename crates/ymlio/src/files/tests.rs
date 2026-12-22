//! The promises of safe writing, also when somebody disturbs it in the middle.

mod stopped;
mod together;
#[cfg(unix)]
mod unix;

use super::check::names;
use super::journal::State;
use super::name::{CONTROL_FILE, random};
use super::*;
use std::collections::BTreeMap;
use std::sync::atomic::AtomicUsize;

/// A folder that is removed at the end of its test.
pub(crate) struct TestFolder(PathBuf);

impl TestFolder {
    pub(crate) fn new() -> TestFolder {
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("ymlio-test-{}-{number}-{}", std::process::id(), random()));
        fs::create_dir(&path).unwrap();
        TestFolder(fs::canonicalize(path).unwrap())
    }

    pub(crate) fn add(&self, name: &str, content: &str) -> PathBuf {
        let path = self.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    pub(crate) fn text(&self, name: &str) -> String {
        fs::read_to_string(self.join(name)).unwrap_or_else(|error| format!("{name}: {error}"))
    }

    /// Every name with its kind, its mode and its content.
    pub(crate) fn snapshot(&self) -> BTreeMap<String, String> {
        let describe = |name: String| {
            let path = self.join(&name);
            let found = fs::symlink_metadata(&path).unwrap();
            let content = if found.is_file() {
                fs::read_to_string(&path).unwrap()
            } else {
                String::new()
            };
            (
                name,
                format!("{:?} {:?} {content}", found.file_type(), found.permissions()),
            )
        };
        self.names().into_iter().map(describe).collect()
    }

    /// The names of all files and folders.
    pub(crate) fn names(&self) -> Vec<String> {
        let mut names = Vec::new();
        let mut open = vec![self.0.clone()];
        while let Some(folder) = open.pop() {
            for path in fs::read_dir(folder).unwrap().map(|found| found.unwrap().path()) {
                let name = path.strip_prefix(&self.0).unwrap().to_string_lossy();
                names.push(name.replace(std::path::MAIN_SEPARATOR, "/"));
                if fs::symlink_metadata(&path).unwrap().is_dir() {
                    open.push(path);
                }
            }
        }
        names.sort();
        names
    }
}

impl std::ops::Deref for TestFolder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) const FORCE: Options<'static> = Options {
    force: true,
    dry_run: false,
    new_mode: 0o644,
    // long enough for a computer that is busy with other things
    wait: Duration::from_secs(120),
    stop: None,
};
const CAREFUL: Options<'static> = Options { force: false, ..FORCE };

pub(super) fn file(name: &str, content: &str) -> Planned {
    Planned::file(name, content)
}

fn actions(outcome: &Outcome) -> Vec<(&str, Action)> {
    outcome
        .files
        .iter()
        .map(|file| (file.name.as_str(), file.action))
        .collect()
}

pub(super) fn expect<Value: fmt::Debug>(result: Result<Value, Problems>, parts: &[&str]) {
    let text = result.unwrap_err().to_string();
    for part in parts {
        assert!(
            text.contains(part),
            "the problem is {text:?}, it should contain {part:?}"
        );
    }
}

#[test]
fn new_files_are_written() {
    let folder = TestFolder::new();
    let planned = vec![
        file("./a.yml", "a: 1\n"),
        file("folder/deep/b.yml", ""),
        file("c.yml", "c"),
    ];
    let outcome = write(&folder, planned, &CAREFUL).unwrap();
    assert_eq!(
        actions(&outcome),
        [
            ("a.yml", Action::Create),
            ("folder/deep/b.yml", Action::Create),
            ("c.yml", Action::Create)
        ]
    );
    assert!(outcome.notes.is_empty() && !outcome.is_unchanged());
    assert_eq!(
        (folder.text("a.yml"), folder.text("folder/deep/b.yml")),
        ("a: 1\n".into(), "".into())
    );
    assert_eq!(
        folder.names(),
        ["a.yml", "c.yml", "folder", "folder/deep", "folder/deep/b.yml"]
    );
}

#[test]
fn the_target_folder_is_created() {
    let parent = TestFolder::new();
    write(&parent.join("new/deeper"), vec![file("a.yml", "a")], &CAREFUL).unwrap();
    assert_eq!(parent.text("new/deeper/a.yml"), "a");
    let outcome = write(&parent.join("other"), Vec::new(), &CAREFUL).unwrap();
    assert!(outcome.files.is_empty() && !parent.join("other").exists());
}

#[test]
fn existing_files_need_force_and_unchanged_ones_are_not_touched() {
    let folder = TestFolder::new();
    let same = folder.add("same.yml", "same");
    folder.add("other.yml", "old");
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    fs::File::options()
        .write(true)
        .open(&same)
        .unwrap()
        .set_modified(long_ago)
        .unwrap();
    let time = fs::metadata(&same).unwrap().modified().unwrap();
    let planned = || {
        vec![
            file("new.yml", "new"),
            file("same.yml", "same"),
            file("other.yml", "now"),
        ]
    };
    let before = folder.snapshot();
    expect(
        write(&folder, planned(), &CAREFUL),
        &["other.yml exists already with other content", "use --force"],
    );
    assert_eq!(folder.snapshot(), before);
    let outcome = write(&folder, planned(), &FORCE).unwrap();
    let expected = [
        ("new.yml", Action::Create),
        ("same.yml", Action::Unchanged),
        ("other.yml", Action::Overwrite),
    ];
    assert_eq!(actions(&outcome), expected);
    assert_eq!(folder.text("other.yml"), "now");
    assert_eq!(fs::metadata(&same).unwrap().modified().unwrap(), time);
    assert_eq!(folder.names(), ["new.yml", "other.yml", "same.yml"]);
    assert!(write(&folder, planned(), &CAREFUL).unwrap().is_unchanged());
}

#[test]
fn a_dry_run_writes_nothing() {
    let parent = TestFolder::new();
    parent.add("a.yml", "old");
    let before = parent.snapshot();
    let planned = || vec![file("a.yml", "new"), file("b/c.yml", "c")];
    let dry = Options { dry_run: true, ..FORCE };
    let outcome = write(&parent, planned(), &dry).unwrap();
    assert_eq!(
        actions(&outcome),
        [("a.yml", Action::Overwrite), ("b/c.yml", Action::Create)]
    );
    write(&parent.join("new"), planned(), &dry).unwrap();
    expect(
        write(
            &parent,
            planned(),
            &Options {
                dry_run: true,
                ..CAREFUL
            },
        ),
        &["a.yml exists already"],
    );
    assert_eq!(parent.snapshot(), before);
}

#[test]
fn one_bad_name_stops_everything() {
    let parent = TestFolder::new();
    parent.add("target/x.yml", "x");
    let before = parent.snapshot();
    for name in [
        "../a.yml",
        "/a.yml",
        "C:/a.yml",
        "nul.yml",
        "a/../../b.yml",
        "",
        CONTROL_FILE,
    ] {
        let planned = vec![file("good.yml", "good"), file(name, "bad")];
        expect(write(&parent.join("target"), planned, &FORCE), &["the file name"]);
    }
    assert_eq!(parent.snapshot(), before);
}

#[test]
fn two_names_for_one_file_are_refused() {
    let folder = TestFolder::new();
    for (first, second, expected) in [
        ("a.yml", "a.yml", "a.yml is there twice"),
        ("a.yml", "./a.yml", "a.yml is there twice"),
        (
            "a.yml",
            "A.yml",
            "a.yml and A.yml are the same file on Windows and macOS",
        ),
        ("über/a.yml", "ÜBER/a.yml", "are the same file"),
        ("é.yml", "e\u{301}.yml", "differ only in the form of a letter"),
        ("한.yml", "\u{1112}\u{1161}\u{11ab}.yml", "are the same file on macOS"),
        ("a", "a/b.yml", "a is a file and also the folder of a/b.yml"),
        ("x/a/b.yml", "X/A", "is a file and also the folder"),
    ] {
        expect(
            write(&folder, vec![file(first, "1"), file(second, "2")], &FORCE),
            &[expected],
        );
        assert!(folder.names().is_empty());
    }
}

#[test]
fn many_problems_stay_readable() {
    let folder = TestFolder::new();
    let planned = (0..100).map(|number| file(&format!("../{number}.yml"), "")).collect();
    let problems = write(&folder, planned, &CAREFUL).unwrap_err();
    let text = problems.to_string();
    assert!(
        text.contains("../9.yml") && text.ends_with("and 90 more problems"),
        "{text}"
    );
    assert_eq!((text.lines().count(), problems.0.len()), (11, 100));
}

#[test]
fn a_file_is_no_folder_and_a_folder_no_file() {
    let folder = TestFolder::new();
    folder.add("folder.yml/x.yml", "x");
    folder.add("file", "x");
    let before = folder.snapshot();
    let new = || file("new.yml", "new");
    expect(
        write(&folder, vec![new(), file("folder.yml", "x")], &FORCE),
        &["folder.yml is a folder"],
    );
    expect(
        write(&folder, vec![new(), file("file/a.yml", "x")], &FORCE),
        &["file is a file, so file/a.yml cannot"],
    );
    expect(
        write(&folder, vec![new(), Planned::folder("file")], &FORCE),
        &["so no folder can have this name"],
    );
    expect(
        write(&folder.join("file"), vec![new()], &FORCE),
        &["file is a file, not a folder"],
    );
    expect(
        write(&folder.join("file/below"), vec![new()], &FORCE),
        &["file is a file, not a folder"],
    );
    assert_eq!(folder.snapshot(), before);
}

#[test]
fn empty_folders_are_created() {
    let folder = TestFolder::new();
    let planned = || {
        vec![
            Planned::folder("logs/old/"),
            file("a.yml", "a"),
            Planned::folder("conf"),
            file("conf/b.yml", "b"),
        ]
    };
    let outcome = write(&folder, planned(), &CAREFUL).unwrap();
    let names: Vec<&str> = outcome.files.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(names, ["logs/old/", "a.yml", "conf/", "conf/b.yml"]);
    assert_eq!(folder.names(), ["a.yml", "conf", "conf/b.yml", "logs", "logs/old"]);
    assert!(write(&folder, planned(), &CAREFUL).unwrap().is_unchanged());
    expect(
        write(&folder, vec![Planned::folder("../logs")], &CAREFUL),
        &["contains \"..\""],
    );
}

#[test]
fn new_content_made_from_old_content_needs_this_old_content() {
    let folder = TestFolder::new();
    folder.add("a.yml", "old");
    write(&folder, vec![file("a.yml", "new").made_from("old")], &CAREFUL).unwrap();
    expect(
        write(&folder, vec![file("a.yml", "x").made_from("old")], &FORCE),
        &["a.yml was changed in the meantime"],
    );
    expect(
        write(&folder, vec![file("b.yml", "x").made_from("old")], &FORCE),
        &["b.yml was removed in the meantime"],
    );
    assert_eq!(
        (folder.text("a.yml"), folder.names()),
        ("new".into(), vec!["a.yml".into()])
    );
}

/// Does something between the copies and the first file that changes.
fn disturb(folder: &Path, planned: Vec<Planned>, action: &mut dyn FnMut()) -> Result<Outcome, Problems> {
    write_or_interrupt(folder, planned, &FORCE, Some((0, action)))
}

#[test]
fn a_problem_in_the_middle_brings_everything_back() {
    let planned = || {
        vec![
            file("a.yml", "a"),
            file("deep/b.yml", "b"),
            file("new/deeper/c.yml", "c"),
            file("z.yml", "z"),
        ]
    };
    for (disturbance, expected) in [
        ("folder", "z.yml was created in the meantime"),
        ("file", "z.yml was created in the meantime"),
        ("copy", "z.yml"),
    ] {
        let folder = TestFolder::new();
        folder.add("a.yml", "old a");
        folder.add("deep/b.yml", "old b");
        let before = folder.snapshot();
        let result = disturb(&folder, planned(), &mut || match disturbance {
            "folder" => fs::create_dir(folder.join("z.yml")).unwrap(),
            "file" => fs::write(folder.join("z.yml"), "from somebody else").unwrap(),
            _ => {
                let copy = folder
                    .names()
                    .into_iter()
                    .find(|name| name.ends_with(".new") && folder.text(name) == "z");
                fs::remove_file(folder.join(copy.unwrap())).unwrap();
            }
        });
        expect(result, &[expected, "nothing was changed"]);
        match disturbance {
            "folder" => fs::remove_dir(folder.join("z.yml")).unwrap(),
            "file" => {
                assert_eq!(folder.text("z.yml"), "from somebody else");
                fs::remove_file(folder.join("z.yml")).unwrap();
            }
            _ => {}
        }
        assert_eq!(folder.snapshot(), before, "{disturbance}");
    }
}

#[test]
fn the_change_of_somebody_else_is_never_lost() {
    for (disturbance, expected) in [
        ("other content", "z.yml was changed in the meantime"),
        ("same length", "z.yml was changed in the meantime"),
        ("replaced", "z.yml was changed in the meantime"),
        ("removed", "z.yml was removed in the meantime"),
    ] {
        let folder = TestFolder::new();
        let path = folder.add("z.yml", "old");
        let time = fs::metadata(&path).unwrap().modified().unwrap();
        let result = disturb(
            &folder,
            vec![file("a.yml", "a"), file("z.yml", "new")],
            &mut || match disturbance {
                "other content" => fs::write(&path, "from somebody else").unwrap(),
                "same length" => {
                    fs::write(&path, "OLD").unwrap();
                    fs::File::options()
                        .write(true)
                        .open(&path)
                        .unwrap()
                        .set_modified(time)
                        .unwrap();
                }
                "replaced" => {
                    fs::write(folder.join("x"), "another file").unwrap();
                    fs::rename(folder.join("x"), &path).unwrap();
                }
                _ => fs::remove_file(&path).unwrap(),
            },
        );
        expect(result, &[expected, "nothing was changed"]);
        let (names, text) = (folder.names(), folder.text("z.yml"));
        match disturbance {
            "other content" => assert_eq!(text, "from somebody else"),
            "same length" => assert_eq!(text, "OLD"),
            "replaced" => assert_eq!(text, "another file"),
            _ => assert!(names.is_empty(), "{names:?}"),
        }
        assert!(names.len() < 2, "{disturbance} leaves {names:?}");
    }
}

#[test]
fn somebody_can_stop_at_any_moment() {
    let parent = TestFolder::new();
    parent.add("target/a.yml", "old");
    let before = parent.snapshot();
    let planned = || vec![file("a.yml", "new"), file("b.yml", "b"), file("deep/c.yml", "c")];
    for steps in 0..3 {
        for target in ["target", "new/deeper"] {
            let stop = AtomicBool::new(false);
            let options = Options {
                stop: Some(&stop),
                ..FORCE
            };
            let mut action = || stop.store(true, Ordering::Relaxed);
            let interruption = Some((steps, &mut action as &mut dyn FnMut()));
            expect(
                write_or_interrupt(&parent.join(target), planned(), &options, interruption),
                &["stopped", "nothing was changed"],
            );
            assert_eq!(parent.snapshot(), before, "{target} after {steps} steps");
        }
    }
    let stop = AtomicBool::new(true);
    expect(
        write(
            &parent.join("new"),
            planned(),
            &Options {
                stop: Some(&stop),
                ..FORCE
            },
        ),
        &["stopped"],
    );
    assert_eq!(parent.snapshot(), before);
}

#[cfg(unix)]
#[test]
fn a_file_of_somebody_else_with_the_same_content_stays() {
    let folder = TestFolder::new();
    let result = disturb(&folder, vec![file("a.yml", "a"), file("z.yml", "same")], &mut || {
        folder.add("z.yml", "same");
    });
    expect(result, &["z.yml was created in the meantime", "nothing was changed"]);
    assert_eq!(
        (folder.names(), folder.text("z.yml")),
        (vec!["z.yml".into()], "same".into())
    );
}

/// Leaves the folder like a run that was killed after so many steps.
pub(super) fn kill(folder: &Path, planned: Vec<Planned>, state: State, steps: usize) {
    Session::open(folder, &FORCE)
        .unwrap()
        .die(names(planned, false).unwrap(), state, steps);
}

/// Git runs a program that the settings of a repository name, also for a command such as `git status`.
#[test]
fn no_plan_makes_a_repository_of_git() {
    let planned = |names: &[&str]| names.iter().map(|name| file(name, "x")).collect::<Vec<_>>();
    for (there, names) in [
        (vec![], vec!["HEAD", "config", "objects/x.yml", "refs/x.yml"]),
        (vec![], vec!["sub/head", "sub/Objects/x.yml", "sub/refs/x.yml"]),
        (vec![], vec!["HEAD", "commondir"]),
        (vec!["objects/x", "refs/x"], vec!["HEAD"]),
        (vec!["HEAD", "refs/x"], vec!["objects/a.yml"]),
    ] {
        let folder = TestFolder::new();
        for name in &there {
            folder.add(name, "old");
        }
        let before = folder.snapshot();
        let expected = ["would be a repository of git", "choose other names"];
        expect(write(&folder, planned(&names), &FORCE), &expected);
        if there.is_empty() {
            expect(write(&folder.join("new"), planned(&names), &FORCE), &expected);
        }
        assert_eq!(folder.snapshot(), before, "{names:?}");
    }
    let folder = TestFolder::new();
    write(
        &folder,
        planned(&["HEAD", "config", "refs.yml", "objects/x.yml"]),
        &FORCE,
    )
    .unwrap();
}

#[test]
fn a_named_file_may_have_an_unusual_name() {
    let folder = TestFolder::new();
    write_file(&folder.join("new.yml"), b"a".to_vec(), None, &CAREFUL).unwrap();
    assert_eq!(folder.text("new.yml"), "a");
    if cfg!(unix) {
        for name in ["aux.yml", "a\\b.yml", "end.", "two\nlines.yml", "100%.yml"] {
            folder.add(name, "old");
            write_file(&folder.join(name), b"new".to_vec(), Some(b"old".to_vec()), &CAREFUL).unwrap();
            assert_eq!(folder.text(name), "new");
            kill(
                &folder,
                vec![Planned {
                    is_named: true,
                    ..file(name, "newer")
                }],
                State::Ready,
                0,
            );
            repair(&folder, &FORCE).unwrap();
            assert_eq!(folder.text(name), "new");
        }
    }
    // `join` would take the sign at the end away on Windows
    let below = |name: &str| PathBuf::from(format!("{}{}{name}", folder.display(), std::path::MAIN_SEPARATOR));
    for path in [below("new.yml/"), below("x/"), below(".."), "/".into()] {
        expect(write_file(&path, b"a".to_vec(), None, &FORCE), &["is a folder"]);
    }
}
