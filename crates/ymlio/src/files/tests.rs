//! The promises of safe writing, also when somebody disturbs it in the middle.

use super::check::{entries, names};
use super::journal::State;
use super::name::{CONTROL_FILE, random};
use super::run::Trace;
use super::*;
use std::collections::BTreeMap;
use std::sync::atomic::AtomicUsize;
use std::time::Instant;

/// A folder that goes at the end of its test.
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
                names.push(path.strip_prefix(&self.0).unwrap().to_string_lossy().into_owned());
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
    wait: Duration::from_secs(30),
    stop: None,
    undo: None,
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
    let planned = vec![file("a.yml", "").with_mode(0o4755)];
    expect(
        write(&parent.join("target"), planned, &FORCE),
        &["more than permissions"],
    );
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
fn files_can_go_together_with_new_ones() {
    let folder = TestFolder::new();
    folder.add("old.yml", "old");
    expect(
        write(&folder, vec![Planned::removal("old.yml")], &CAREFUL),
        &["old.yml exists already"],
    );
    let planned = vec![
        file("new.yml", "new"),
        Planned::removal("old.yml"),
        Planned::removal("never.yml"),
    ];
    let outcome = write(&folder, planned, &FORCE).unwrap();
    let expected = [
        ("new.yml", Action::Create),
        ("old.yml", Action::Remove),
        ("never.yml", Action::Unchanged),
    ];
    assert_eq!(actions(&outcome), expected);
    assert_eq!(folder.names(), ["new.yml"]);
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

/// Does something in the middle of a run, between the copies and the first file that changes.
fn disturb(folder: &Path, planned: Vec<Planned>, action: &mut dyn FnMut()) -> Result<Outcome, Problems> {
    let trace = Trace {
        interruption: Some((0, action)),
        ..Trace::default()
    };
    write_with_trace(folder, planned, &FORCE, trace)
}

#[test]
fn a_problem_in_the_middle_brings_everything_back() {
    let planned = || {
        vec![
            file("a.yml", "a"),
            file("deep/b.yml", "b"),
            file("new/deeper/c.yml", "c"),
            Planned::removal("gone.yml"),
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
        folder.add("gone.yml", "old");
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
            let trace = Trace {
                interruption,
                ..Trace::default()
            };
            expect(
                write_with_trace(&parent.join(target), planned(), &options, trace),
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

/// Leaves everything as a killed run would, after so many steps.
pub(super) fn kill(folder: &Path, planned: Vec<Planned>, state: State, steps: usize) {
    Session::open(folder, &FORCE)
        .unwrap()
        .die(names(planned, 0o644, false).unwrap(), state, steps);
}

#[test]
fn the_next_run_repairs_what_a_killed_one_has_left() {
    let planned = || {
        vec![
            file("a.yml", "new a"),
            file("new/deep/b.yml", "new b"),
            Planned::removal("c.yml"),
            file("sub/d.yml", "new d"),
        ]
    };
    let all_states = [
        (State::Writing, 0),
        (State::Planned, 0),
        (State::Planned, 2),
        (State::Ready, 0),
        (State::Ready, 1),
    ];
    let more = [(State::Ready, 2), (State::Ready, 3), (State::Back, 2), (State::Back, 4)];
    let all: Vec<(State, usize)> = all_states.into_iter().chain(more).collect();
    for (number, (state, steps)) in all.iter().chain(&all).copied().enumerate() {
        #[cfg(unix)]
        super::folder::WITHOUT_LINKS.set(number >= all.len());
        let folder = TestFolder::new();
        folder.add("a.yml", "old a");
        folder.add("c.yml", "old c");
        folder.add("sub/d.yml", "old d");
        let before = folder.snapshot();
        kill(&folder, planned(), state, steps);
        assert!(folder.join(CONTROL_FILE).exists());
        assert_eq!(unfinished(&folder).is_some(), state != State::Writing);
        repair(&folder, &FORCE).unwrap();
        assert_eq!(
            folder.snapshot(),
            before,
            "number {number}: {state:?} after {steps} steps"
        );
        assert_eq!(unfinished(&folder), None);
    }
}

#[test]
fn a_run_that_was_killed_after_its_last_file_is_finished() {
    for (state, steps) in [(State::Ready, 2), (State::Done, 2)] {
        let folder = TestFolder::new();
        folder.add("a.yml", "old");
        kill(&folder, vec![file("a.yml", "new"), file("b/c.yml", "c")], state, steps);
        assert!(folder.names().iter().any(|name| name.ends_with(".old")));
        let outcome = write(&folder, vec![file("d.yml", "d")], &CAREFUL).unwrap();
        assert!(
            outcome.notes[0].message.contains("its rests are removed"),
            "{outcome:?}"
        );
        assert_eq!(folder.names(), ["a.yml", "b", "b/c.yml", "d.yml"]);
        assert_eq!(folder.text("a.yml"), "new");
    }
}

#[test]
fn a_run_that_was_killed_while_it_removed_old_copies_is_finished() {
    let folder = TestFolder::new();
    folder.add("a.yml", "old a");
    folder.add("b.yml", "old b");
    kill(
        &folder,
        vec![file("a.yml", "new a"), file("b.yml", "new b")],
        State::Ready,
        2,
    );
    let copy = folder.names().into_iter().find(|name| name.ends_with(".old")).unwrap();
    fs::remove_file(folder.join(copy)).unwrap();
    repair(&folder, &FORCE).unwrap();
    assert_eq!(
        (folder.text("a.yml"), folder.text("b.yml")),
        ("new a".into(), "new b".into())
    );
    assert_eq!(folder.names(), ["a.yml", "b.yml"]);
}

#[test]
fn a_run_that_began_to_remove_old_copies_is_never_taken_back() {
    let folder = TestFolder::new();
    folder.add("a.yml", "old a");
    folder.add("b.yml", "old b");
    kill(
        &folder,
        vec![file("a.yml", "new a"), file("b.yml", "new b")],
        State::Ready,
        2,
    );
    let copy = folder
        .names()
        .into_iter()
        .find(|name| name.ends_with("-0.old"))
        .unwrap();
    fs::remove_file(folder.join(copy)).unwrap();
    folder.add("b.yml", "changed b");
    repair(&folder, &FORCE).unwrap();
    assert_eq!(
        (folder.text("a.yml"), folder.text("b.yml")),
        ("new a".into(), "changed b".into())
    );
    assert_eq!(folder.names(), ["a.yml", "b.yml"]);
}

#[test]
fn the_only_copy_of_a_file_never_goes() {
    for (state, steps) in [
        (State::Planned, 2),
        (State::Ready, 0),
        (State::Ready, 1),
        (State::Back, 1),
    ] {
        let folder = TestFolder::new();
        folder.add("a.yml", "old a");
        folder.add("b.yml", "old b");
        kill(
            &folder,
            vec![file("a.yml", "new a"), file("b.yml", "new b")],
            state,
            steps,
        );
        fs::remove_file(folder.join("a.yml")).unwrap();
        let notes = repair(&folder, &FORCE).unwrap();
        assert!(
            notes
                .iter()
                .any(|note| note.message.contains("a.yml was missing and is back")),
            "{notes:?}"
        );
        assert_eq!(
            (folder.text("a.yml"), folder.text("b.yml")),
            ("old a".into(), "old b".into()),
            "{state:?} {steps}"
        );
        assert_eq!(folder.names(), ["a.yml", "b.yml"]);
    }
}

#[test]
fn a_file_that_was_changed_after_the_kill_stays() {
    let folder = TestFolder::new();
    folder.add("a.yml", "old a");
    folder.add("b.yml", "old b");
    kill(
        &folder,
        vec![file("a.yml", "new a"), file("b.yml", "new b"), file("c.yml", "new c")],
        State::Ready,
        1,
    );
    folder.add("a.yml", "changed a");
    folder.add("b.yml", "changed b");
    folder.add("c.yml", "from somebody else");
    let notes = repair(&folder, &FORCE).unwrap();
    assert_eq!(folder.text("a.yml"), "changed a");
    assert_eq!(folder.text("b.yml"), "changed b");
    assert_eq!(folder.text("c.yml"), "from somebody else");
    // only a.yml had its new content already, so only its old content would be lost
    let names = folder.names();
    let copies: Vec<&String> = names.iter().filter(|name| name.starts_with(".ymlio")).collect();
    assert_eq!(copies.len(), 1, "{names:?}");
    assert_eq!(folder.text(copies[0]), "old a");
    assert!(
        notes
            .iter()
            .any(|note| note.message.contains("a.yml was changed since")),
        "{notes:?}"
    );
}

#[test]
fn half_a_copy_is_never_put_back() {
    let folder = TestFolder::new();
    folder.add("a.yml", "old content");
    kill(&folder, vec![file("a.yml", "new")], State::Planned, 1);
    let copy = folder.names().into_iter().find(|name| name.ends_with(".old")).unwrap();
    fs::remove_file(folder.join("a.yml")).unwrap();
    fs::write(folder.join(copy), "old").unwrap();
    repair(&folder, &FORCE).unwrap();
    assert!(!folder.join("a.yml").exists());
}

#[test]
fn foreign_files_are_never_removed() {
    let folder = TestFolder::new();
    let foreign = [
        ".ymlio-0123456789abcdef-0.old",
        ".ymlio-0123456789abcdef-1.new",
        ".ymlio-notes.tmp",
    ];
    for name in foreign {
        folder.add(name, "mine");
    }
    write(&folder, vec![file("a.yml", "a")], &CAREFUL).unwrap();
    assert!(foreign.iter().all(|name| folder.text(name) == "mine"));
    folder.add(CONTROL_FILE, "my own notes\n");
    let before = folder.snapshot();
    expect(
        write(&folder, vec![file("b.yml", "b")], &CAREFUL),
        &["is not from this version of ymlio"],
    );
    assert_eq!(folder.snapshot(), before);
}

#[test]
fn notes_of_a_stranger_cannot_reach_out_of_the_folder() {
    let parent = TestFolder::new();
    parent.add("outside.yml", "x");
    let print = Fingerprint::of(b"x");
    let mut journal = Journal {
        run: "0123456789abcdef".into(),
        state: State::Ready,
        folders: Vec::new(),
        changes: Vec::new(),
    };
    journal.changes.push(journal::Change {
        number: 0,
        name: "../outside.yml".into(),
        before: None,
        after: Some(print),
    });
    let text = journal.text().replacen("writing", "ready  ", 1);
    parent.add(&format!("target/{CONTROL_FILE}"), &text);
    expect(repair(&parent.join("target"), &FORCE), &["is not from this version"]);
    assert_eq!(parent.text("outside.yml"), "x");
}

#[test]
fn one_run_waits_for_the_other() {
    let folder = TestFolder::new();
    let session = Session::open(&folder, &FORCE).unwrap();
    assert!(
        unfinished(&folder)
            .unwrap()
            .message
            .contains("another run of ymlio is writing")
    );
    let short = Options {
        wait: Duration::from_millis(50),
        ..FORCE
    };
    expect(
        write(&folder, vec![file("a.yml", "a")], &short),
        &["another run of ymlio works in the folder", "50ms"],
    );
    assert_eq!(folder.names(), [CONTROL_FILE]);
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| {
            let start = Instant::now();
            write(&folder, vec![file("a.yml", "a")], &FORCE).unwrap();
            start.elapsed()
        });
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(folder.names(), [CONTROL_FILE]);
        drop(session);
        assert!(waiting.join().unwrap() >= Duration::from_millis(50));
    });
    assert_eq!(folder.names(), ["a.yml"]);
}

#[test]
fn the_lock_belongs_to_one_run_only() {
    let folder = TestFolder::new();
    let is_taken = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..300 {
                    let session = Session::open(&folder, &FORCE).unwrap();
                    assert!(!is_taken.swap(true, Ordering::SeqCst), "two runs have the lock");
                    std::thread::yield_now();
                    is_taken.store(false, Ordering::SeqCst);
                    drop(session);
                }
            });
        }
    });
    assert!(folder.names().is_empty());
}

#[test]
fn runs_at_the_same_time_come_one_after_the_other() {
    let parent = TestFolder::new();
    for round in 0..20 {
        let target = parent.join(format!("new-{round}/deep"));
        std::thread::scope(|scope| {
            for letter in ["a", "b", "c", "d"] {
                let target = &target;
                scope.spawn(move || {
                    let planned = (0..5).map(|number| file(&format!("{number}/x.yml"), letter)).collect();
                    write(target, planned, &FORCE).unwrap();
                });
            }
        });
        let read = |number: usize| fs::read_to_string(target.join(format!("{number}/x.yml"))).unwrap();
        assert!((1..5).all(|number| read(number) == read(0)), "round {round}");
        assert_eq!(fs::read_dir(&target).unwrap().count(), 5);
    }
}

#[test]
fn a_run_that_fails_never_takes_the_folder_away_from_another() {
    let parent = TestFolder::new();
    for round in 0..100 {
        let target = parent.join(format!("new-{round}/deep"));
        std::thread::scope(|scope| {
            for number in 0..4 {
                let target = &target;
                scope.spawn(move || {
                    if number % 2 == 0 {
                        write(target, vec![file(&format!("{number}.yml"), "x")], &FORCE).unwrap();
                    } else {
                        let planned = vec![file("a.yml", "x"), file("b.yml", "x").made_from("old")];
                        expect(write(target, planned, &FORCE), &["b.yml was removed in the meantime"]);
                    }
                });
            }
        });
        assert_eq!(fs::read_dir(&target).unwrap().count(), 2, "round {round}");
    }
}

#[test]
fn no_change_of_the_same_file_is_lost() {
    let folder = TestFolder::new();
    let path = folder.add("a.yml", "");
    let add = |line: String| {
        change_file(&path, &CAREFUL, |old| Ok([old, line.as_bytes()].concat())).unwrap();
    };
    std::thread::scope(|scope| {
        for thread in 0..4 {
            scope.spawn(move || (0..25).for_each(|number| add(format!("{thread}-{number}\n"))));
        }
    });
    let text = folder.text("a.yml");
    assert_eq!(text.lines().collect::<std::collections::BTreeSet<_>>().len(), 100);
    assert_eq!((text.lines().count(), folder.names().len()), (100, 1));
}

#[test]
fn a_change_that_fails_leaves_the_file_alone() {
    let folder = TestFolder::new();
    let path = folder.add("a.yml", "old");
    let before = folder.snapshot();
    let fail = |_: &[u8]| Err(Problem::new("test", "no such key", "look"));
    expect(change_file(&path, &FORCE, fail), &["no such key"]);
    let dry = Options { dry_run: true, ..FORCE };
    let outcome = change_file(&path, &dry, |_| Ok(b"new".to_vec())).unwrap();
    assert_eq!(actions(&outcome), [("a.yml", Action::Overwrite)]);
    expect(
        change_file(&folder.join("b.yml"), &FORCE, |_| Ok(Vec::new())),
        &["there is no file", "b.yml"],
    );
    expect(
        change_file(&folder, &FORCE, |_| Ok(Vec::new())),
        &["is a folder", "name a file in it"],
    );
    assert_eq!(folder.snapshot(), before);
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
    for path in ["new.yml/", "x/", "..", "/"] {
        expect(
            write_file(&folder.join(path), b"a".to_vec(), None, &FORCE),
            &["is a folder"],
        );
    }
}

#[test]
fn a_check_alone_changes_nothing_in_the_folder() {
    let folder = TestFolder::new();
    folder.add("a.yml", "old");
    let before = folder.snapshot();
    let mut planned = names(vec![file("a.yml", "new"), file("b/c.yml", "c")], 0o644, false).unwrap();
    entries(&Folder::open(&folder).unwrap(), &folder, &mut planned, true).unwrap();
    assert_eq!(folder.snapshot(), before);
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn mode(path: PathBuf) -> u32 {
        fs::metadata(path).unwrap().mode() & 0o777
    }

    fn is_root() -> bool {
        rustix::process::geteuid().is_root()
    }

    #[test]
    fn links_that_nobody_named_are_refused() {
        let parent = TestFolder::new();
        parent.add("outside/a.yml", "outside");
        parent.add("target/real/a.yml", "inside");
        let folder = parent.join("target");
        for (target, name) in [
            ("../outside", "out"),
            (parent.join("outside").to_str().unwrap(), "absolute"),
            ("real", "in"),
            ("../outside/a.yml", "file.yml"),
            ("nowhere", "broken.yml"),
            ("loop", "loop"),
        ] {
            symlink(target, folder.join(name)).unwrap();
        }
        let before = parent.snapshot();
        for name in [
            "out/a.yml",
            "out/new.yml",
            "absolute/a.yml",
            "in/a.yml",
            "in/deep/new.yml",
            "file.yml",
            "broken.yml",
            "loop",
            "loop/a.yml",
        ] {
            expect(
                write(&folder, vec![file("new.yml", "new"), file(name, "bad")], &FORCE),
                &["does not write through links"],
            );
            expect(write(&folder, vec![Planned::removal(name)], &FORCE), &["symbolic link"]);
        }
        expect(write(&folder, vec![Planned::folder("out")], &FORCE), &["symbolic link"]);
        assert_eq!(parent.snapshot(), before);
    }

    #[test]
    fn the_link_to_the_target_folder_is_followed() {
        let parent = TestFolder::new();
        fs::create_dir(parent.join("real")).unwrap();
        symlink("real", parent.join("link")).unwrap();
        symlink("nowhere", parent.join("broken")).unwrap();
        write(&parent.join("link"), vec![file("a.yml", "a")], &CAREFUL).unwrap();
        assert_eq!(parent.text("real/a.yml"), "a");
        expect(
            write(&parent.join("broken"), vec![file("a.yml", "a")], &CAREFUL),
            &["leads to nothing"],
        );
        expect(
            write(&parent.join("broken/new"), vec![file("a.yml", "a")], &CAREFUL),
            &["leads to nothing"],
        );
    }

    #[test]
    fn the_link_that_somebody_named_is_followed_and_stays() {
        let parent = TestFolder::new();
        parent.add("real/a.yml", "old");
        fs::create_dir(parent.join("links")).unwrap();
        symlink("../real/a.yml", parent.join("links/a.yml")).unwrap();
        symlink("a.yml", parent.join("links/again.yml")).unwrap();
        symlink("nowhere", parent.join("links/broken.yml")).unwrap();
        symlink("loop.yml", parent.join("links/loop.yml")).unwrap();
        for name in ["links/a.yml", "links/again.yml"] {
            change_file(&parent.join(name), &CAREFUL, |old| Ok([old, b"+"].concat())).unwrap();
            assert!(fs::symlink_metadata(parent.join(name)).unwrap().is_symlink());
        }
        assert_eq!(parent.text("real/a.yml"), "old++");
        write_file(&parent.join("links/a.yml"), b"new".to_vec(), None, &FORCE).unwrap();
        assert_eq!(parent.text("real/a.yml"), "new");
        for name in ["links/broken.yml", "links/loop.yml"] {
            let result = write_file(&parent.join(name), b"x".to_vec(), None, &FORCE);
            expect(result, &["is a symbolic link that leads to nothing"]);
        }
        assert_eq!(fs::read_dir(parent.join("links")).unwrap().count(), 4);
        assert!(!parent.join("links/nowhere").exists());
    }

    #[test]
    fn a_link_that_appears_in_the_middle_leads_nowhere() {
        let parent = TestFolder::new();
        parent.add("outside/a.yml", "outside");
        parent.add("target/deep/a.yml", "old");
        let (folder, outside) = (parent.join("target"), parent.join("outside"));
        let result = disturb(
            &folder,
            vec![file("deep/a.yml", "new"), file("deep/b.yml", "b")],
            &mut || {
                fs::rename(folder.join("deep"), folder.join("moved")).unwrap();
                symlink(&outside, folder.join("deep")).unwrap();
            },
        );
        expect(result, &["deep was replaced in the meantime", "nothing was changed"]);
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
        assert_eq!(
            (parent.text("outside/a.yml"), parent.text("target/moved/a.yml")),
            ("outside".into(), "old".into())
        );
        assert_eq!(fs::read_dir(folder.join("moved")).unwrap().count(), 1);
        fs::remove_file(folder.join("deep")).unwrap();
        fs::rename(folder.join("moved"), folder.join("deep")).unwrap();

        let result = disturb(&folder, vec![file("deep/a.yml", "new")], &mut || {
            fs::remove_file(folder.join("deep/a.yml")).unwrap();
            symlink(outside.join("a.yml"), folder.join("deep/a.yml")).unwrap();
        });
        expect(result, &["deep/a.yml was changed in the meantime"]);
        assert_eq!(parent.text("outside/a.yml"), "outside");
        assert!(fs::symlink_metadata(folder.join("deep/a.yml")).unwrap().is_symlink());
    }

    #[test]
    fn modes_are_kept_or_set() {
        let folder = TestFolder::new();
        for (name, old) in [
            ("script.yml", 0o755),
            ("secret.yml", 0o600),
            ("shared.yml", 0o666),
            ("narrow.yml", 0o644),
        ] {
            set_mode(&folder.add(name, "old"), old);
        }
        let planned = vec![
            file("script.yml", "new"),
            file("secret.yml", "new"),
            file("shared.yml", "new"),
            file("narrow.yml", "new").with_mode(0o600),
            file("own.yml", "new").with_mode(0o644),
            file("new.yml", "new"),
        ];
        write(
            &folder,
            planned,
            &Options {
                new_mode: 0o600,
                ..FORCE
            },
        )
        .unwrap();
        for (name, expected) in [
            ("script.yml", 0o755),
            ("secret.yml", 0o600),
            ("shared.yml", 0o666),
            ("narrow.yml", 0o600),
            ("new.yml", 0o600),
        ] {
            assert_eq!(mode(folder.join(name)), expected, "{name}");
        }
        assert_eq!(mode(folder.join("own.yml")) & !0o644, 0);
    }

    #[test]
    fn a_secret_is_never_readable_for_others() {
        let folder = TestFolder::new();
        set_mode(&folder.add("secret.yml", "old"), 0o600);
        let mut count = 0;
        disturb(
            &folder,
            vec![file("secret.yml", "new"), file("new.yml", "new").with_mode(0o600)],
            &mut || {
                for name in folder
                    .names()
                    .into_iter()
                    .filter(|name| name.ends_with(".new") || name.ends_with(".old"))
                {
                    assert_eq!(mode(folder.join(&name)), 0o600, "{name}");
                    count += 1;
                }
            },
        )
        .unwrap();
        assert_eq!(count, 3);
    }

    #[test]
    fn the_group_is_kept() {
        let folder = TestFolder::new();
        let path = folder.add("a.yml", "old");
        let own = fs::metadata(&path).unwrap().gid();
        let groups = rustix::process::getgroups().unwrap();
        let other = groups
            .iter()
            .map(|group| group.as_raw())
            .find(|group| *group != own && std::os::unix::fs::chown(&path, None, Some(*group)).is_ok());
        let Some(other) = other else {
            eprintln!("not tested, the user is in one group only");
            return;
        };
        write(&folder, vec![file("a.yml", "new")], &FORCE).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().gid(), other);
    }

    #[test]
    fn missing_permissions_are_noticed_before_the_first_write() {
        if is_root() {
            eprintln!("not tested, root may do everything");
            return;
        }
        let folder = TestFolder::new();
        let locked = folder.join("locked");
        folder.add("locked/a.yml", "old");
        set_mode(&folder.add("read-only.yml", "old"), 0o444);
        set_mode(&folder.add("unreadable.yml", "old"), 0o200);
        for (name, locked_mode, expected) in [
            ("read-only.yml", 0o755, "read-only.yml is read-only"),
            ("unreadable.yml", 0o755, "no permission for"),
            ("locked/new.yml", 0o555, "no permission to write in the folder"),
            ("locked/a.yml", 0o555, "no permission to write in the folder"),
            ("locked/deep/new.yml", 0o555, "no permission to write in the folder"),
            ("locked/new.yml", 0o000, "no permission for"),
        ] {
            for dry_run in [true, false] {
                set_mode(&locked, locked_mode);
                let planned = vec![file("first.yml", "new"), file(name, "new")];
                expect(write(&folder, planned, &Options { dry_run, ..FORCE }), &[expected]);
                set_mode(&locked, 0o755);
                assert!(!folder.join("first.yml").exists(), "{name}");
            }
        }
        set_mode(&locked, 0o555);
        let below = write(&locked.join("new/deeper"), vec![file("a.yml", "a")], &FORCE);
        let changed = write(&locked, vec![file("a.yml", "new")], &FORCE);
        let same = write(&locked, vec![file("a.yml", "old")], &CAREFUL);
        set_mode(&locked, 0o755);
        expect(below, &["no permission to write in the folder"]);
        expect(changed, &["no permission to write in the folder"]);
        assert!(same.unwrap().is_unchanged());
        assert_eq!(
            folder.names(),
            ["locked", "locked/a.yml", "read-only.yml", "unreadable.yml"]
        );
    }

    #[test]
    fn a_permission_that_goes_in_the_middle_is_repaired_by_the_next_run() {
        if is_root() {
            eprintln!("not tested, root may do everything");
            return;
        }
        let folder = TestFolder::new();
        folder.add("a.yml", "old");
        folder.add("locked/b.yml", "old");
        set_mode(&folder.join("locked"), 0o755);
        let before = folder.snapshot();
        let result = disturb(
            &folder,
            vec![file("a.yml", "new"), file("locked/b.yml", "new")],
            &mut || {
                set_mode(&folder.join("locked"), 0o555);
            },
        );
        expect(
            result,
            &[
                "no permission for",
                "locked/b.yml",
                "could not be restored completely",
                ".ymlio-*.old",
            ],
        );
        expect(
            write(&folder, vec![file("c.yml", "c")], &FORCE),
            &["cannot be taken back yet", "locked/b.yml"],
        );
        set_mode(&folder.join("locked"), 0o755);
        repair(&folder, &FORCE).unwrap();
        assert_eq!(folder.snapshot(), before);
    }

    #[test]
    fn pipes_and_links_in_place_of_files_are_refused() {
        let folder = TestFolder::new();
        let pipe = |name: &str| {
            let status = std::process::Command::new("mkfifo")
                .arg(folder.join(name))
                .status()
                .unwrap();
            assert!(status.success());
        };
        pipe("pipe.yml");
        expect(
            write(&folder, vec![file("pipe.yml", "")], &FORCE),
            &["pipe.yml is a device or a pipe"],
        );
        pipe(CONTROL_FILE);
        let short = Options {
            wait: Duration::from_millis(50),
            ..FORCE
        };
        expect(
            write(&folder, vec![file("a.yml", "")], &short),
            &[CONTROL_FILE, "no normal file"],
        );
        fs::remove_file(folder.join(CONTROL_FILE)).unwrap();
        folder.add("real", "important");
        symlink("real", folder.join(CONTROL_FILE)).unwrap();
        expect(
            write(&folder, vec![file("a.yml", "")], &short),
            &[CONTROL_FILE, "symbolic link"],
        );
        assert_eq!(folder.text("real"), "important");
    }

    #[test]
    fn a_second_name_of_a_file_is_mentioned() {
        let folder = TestFolder::new();
        fs::hard_link(folder.add("a.yml", "old"), folder.join("second.yml")).unwrap();
        let outcome = write(&folder, vec![file("a.yml", "new")], &FORCE).unwrap();
        assert!(
            outcome.notes[0].message.contains("a.yml has a second name"),
            "{outcome:?}"
        );
        assert_eq!(
            (folder.text("a.yml"), folder.text("second.yml")),
            ("new".into(), "old".into())
        );
    }

    /// Runs [`helper_in_another_process`] with a job. The shell sets the limits.
    fn helper(job: &str, folder: &Path, limit: &str) -> std::process::Command {
        let mut command = std::process::Command::new("sh");
        let name = "files::tests::unix::helper_in_another_process";
        let script = format!("trap '' XFSZ; ulimit -f {limit}; ulimit -n 200; exec \"$0\" --exact {name} --nocapture");
        command.args(["-c", &script]).arg(std::env::current_exe().unwrap());
        command.env("YMLIO_TEST_JOB", job).env("YMLIO_TEST_FOLDER", folder);
        command
    }

    const ENDLESS: usize = 20;

    #[test]
    fn helper_in_another_process() {
        let (Ok(job), Ok(folder)) = (std::env::var("YMLIO_TEST_JOB"), std::env::var("YMLIO_TEST_FOLDER")) else {
            return;
        };
        let folder = Path::new(&folder);
        if job == "full disk" {
            let planned = vec![file("small.yml", "new"), file("new/big.yml", &"x".repeat(100_000))];
            println!("{}", write(folder, planned, &FORCE).unwrap_err());
            return;
        }
        if job == "relative names" {
            std::env::set_current_dir(folder).unwrap();
            change_file(Path::new("a.yml"), &CAREFUL, |old| Ok([old, b"+"].concat())).unwrap();
            write_file(Path::new("b.yml"), b"b".to_vec(), None, &CAREFUL).unwrap();
            write(Path::new(""), vec![file("c.yml", "c")], &CAREFUL).unwrap();
            write(Path::new("new/deep"), vec![file("d.yml", "d")], &CAREFUL).unwrap();
            assert_eq!(repair(Path::new("."), &CAREFUL).unwrap(), []);
            return;
        }
        if job == "many folders" {
            let planned = || (0..600).map(|number| file(&format!("{number}/a.yml"), "a")).collect();
            write(folder, planned(), &CAREFUL).unwrap();
            assert!(write(folder, planned(), &CAREFUL).unwrap().is_unchanged());
            return;
        }
        for letter in ["a", "b", "c"].into_iter().cycle() {
            let planned =
                (0..ENDLESS).map(|number| file(&format!("{}/{number}.yml", number % 3), &letter.repeat(20_000)));
            write(folder, planned.collect(), &FORCE).unwrap();
        }
    }

    #[test]
    fn a_full_disk_changes_nothing() {
        let folder = TestFolder::new();
        folder.add("small.yml", "old");
        let before = folder.snapshot();
        let output = helper("full disk", &folder, "40").output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(
            text.contains("new/big.yml") && text.contains("nothing was changed"),
            "{output:?}"
        );
        assert_eq!(folder.snapshot(), before);
    }

    #[test]
    fn relative_names_belong_to_the_current_folder() {
        let folder = TestFolder::new();
        folder.add("a.yml", "a");
        let output = helper("relative names", &folder, "unlimited").output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            folder.names(),
            ["a.yml", "b.yml", "c.yml", "new", "new/deep", "new/deep/d.yml"]
        );
        assert_eq!(folder.text("a.yml"), "a+");
    }

    #[test]
    fn a_disk_without_hard_links_is_no_problem() {
        super::super::folder::WITHOUT_LINKS.set(true);
        let folder = TestFolder::new();
        set_mode(&folder.add("a.yml", "old"), 0o600);
        let planned = || vec![file("a.yml", "new"), file("b/c.yml", "c"), file("z.yml", "z")];
        let before = folder.snapshot();
        let result = disturb(&folder, planned(), &mut || {
            folder.add("z.yml", "somebody");
        });
        expect(result, &["z.yml was created in the meantime", "nothing was changed"]);
        fs::remove_file(folder.join("z.yml")).unwrap();
        assert_eq!(folder.snapshot(), before);
        write(&folder, planned(), &FORCE).unwrap();
        assert_eq!(folder.names(), ["a.yml", "b", "b/c.yml", "z.yml"]);
        assert_eq!(
            (folder.text("a.yml"), mode(folder.join("a.yml"))),
            ("new".into(), 0o600)
        );
    }

    #[test]
    fn nothing_in_the_folder_is_touched_if_nothing_is_different() {
        let folder = TestFolder::new();
        folder.add("a.yml", "a");
        let time = || fs::metadata(&*folder).unwrap().modified().unwrap();
        let before = time();
        std::thread::sleep(Duration::from_millis(20));
        assert!(
            write(&folder, vec![file("a.yml", "a")], &CAREFUL)
                .unwrap()
                .is_unchanged()
        );
        assert_eq!(time(), before);
    }

    #[test]
    fn a_kill_never_leaves_half_a_run_for_long() {
        for round in 0..10 {
            let folder = TestFolder::new();
            let mut process = helper("endless", &folder, "unlimited")
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            let start = Instant::now();
            while !folder.join("1/19.yml").exists() && start.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(1));
            }
            std::thread::sleep(Duration::from_millis(round * 3));
            process.kill().unwrap();
            process.wait().unwrap();
            repair(&folder, &FORCE).unwrap();
            let texts: std::collections::BTreeSet<String> = (0..ENDLESS)
                .map(|number| folder.text(&format!("{}/{number}.yml", number % 3)))
                .collect();
            assert!(
                texts.len() == 1 && texts.iter().all(|text| text.len() == 20_000),
                "round {round}"
            );
            assert_eq!(folder.names().len(), ENDLESS + 3, "round {round}");
        }
    }

    #[test]
    fn more_folders_than_may_be_open_are_no_problem() {
        let folder = TestFolder::new();
        let output = helper("many folders", &folder, "unlimited").output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(folder.names().len(), 1200);
    }

    #[test]
    fn a_replacement_is_private_until_its_mode_is_set() {
        let folder = TestFolder::new();
        super::super::run::write_private(&Folder::open(&folder).unwrap(), "a.yml", b"secret").unwrap();
        assert_eq!(
            (mode(folder.join("a.yml")), folder.text("a.yml")),
            (0o600, "secret".into())
        );
    }
}

mod undo {
    use super::super::undo::{Kind, Limits, Store};
    use super::*;

    fn store(folder: &TestFolder) -> Store {
        Store::at(folder.join("state/undo"))
    }

    fn keeping(store: &Store) -> Options<'_> {
        Options {
            undo: Some(store),
            ..FORCE
        }
    }

    fn kept(folder: &TestFolder) -> usize {
        fs::read_dir(folder.join("state/undo")).map_or(0, Iterator::count)
    }

    #[test]
    fn a_write_can_be_taken_back_and_done_again() {
        let (folder, state) = (TestFolder::new(), TestFolder::new());
        let store = store(&state);
        folder.add("out/a.yml", "old a");
        folder.add("out/gone.yml", "old");
        let before = folder.snapshot();
        let planned = vec![
            file("a.yml", "new a"),
            file("deep/er/b.yml", "b"),
            Planned::removal("gone.yml"),
            Planned::folder("empty"),
        ];
        write(&folder.join("out"), planned, &keeping(&store)).unwrap();
        let after = folder.snapshot();
        assert_ne!(before, after);
        for _ in 0..3 {
            let record = store.last(&folder, Kind::Write).unwrap();
            let names: Vec<PathBuf> = record.places().collect();
            assert_eq!(
                names,
                ["a.yml", "deep/er/b.yml", "gone.yml"].map(|name| folder.join("out").join(name))
            );
            assert_eq!(
                record.contents().unwrap(),
                [Some(b"old a".to_vec()), None, Some(b"old".to_vec())]
            );
            assert!(record.time().elapsed().unwrap() < Duration::from_secs(60));
            store.take_back(&record, &CAREFUL).unwrap();
            assert_eq!(folder.snapshot(), before);
            assert!(store.last(&folder, Kind::Write).is_none());
            store
                .take_back(&store.last(&folder, Kind::Undo).unwrap(), &CAREFUL)
                .unwrap();
            assert_eq!(folder.snapshot(), after);
            assert!(store.last(&folder, Kind::Undo).is_none());
        }
        assert_eq!(kept(&state), 1);
    }

    #[test]
    fn several_writes_are_taken_back_one_after_the_other() {
        let (folder, state) = (TestFolder::new(), TestFolder::new());
        let store = store(&state);
        for text in ["1", "2", "3"] {
            write(&folder, vec![file("a.yml", text)], &keeping(&store)).unwrap();
        }
        for expected in ["2", "1"] {
            store
                .take_back(&store.last(&folder, Kind::Write).unwrap(), &CAREFUL)
                .unwrap();
            assert_eq!(folder.text("a.yml"), expected);
        }
        store
            .take_back(&store.last(&folder, Kind::Write).unwrap(), &CAREFUL)
            .unwrap();
        assert!(folder.names().is_empty() && store.last(&folder, Kind::Write).is_none());
        for expected in ["1", "2", "3"] {
            store
                .take_back(&store.last(&folder, Kind::Undo).unwrap(), &CAREFUL)
                .unwrap();
            assert_eq!(folder.text("a.yml"), expected);
        }
        assert!(store.last(&folder, Kind::Undo).is_none());
    }

    #[test]
    fn a_new_target_folder_goes_again() {
        let (folder, state) = (TestFolder::new(), TestFolder::new());
        let store = store(&state);
        write(&folder.join("new/deeper"), vec![file("a.yml", "a")], &keeping(&store)).unwrap();
        store
            .take_back(&store.last(&folder, Kind::Write).unwrap(), &CAREFUL)
            .unwrap();
        assert!(folder.names().is_empty(), "{:?}", folder.names());
        store
            .take_back(&store.last(&folder, Kind::Undo).unwrap(), &CAREFUL)
            .unwrap();
        assert_eq!(folder.text("new/deeper/a.yml"), "a");
        folder.add("new/mine.yml", "mine");
        store
            .take_back(&store.last(&folder, Kind::Write).unwrap(), &CAREFUL)
            .unwrap();
        assert_eq!(folder.names(), ["new", "new/mine.yml"]);
    }

    #[test]
    fn a_file_that_changed_since_is_only_replaced_by_force() {
        let (folder, state) = (TestFolder::new(), TestFolder::new());
        let store = store(&state);
        folder.add("a.yml", "old a");
        write(
            &folder,
            vec![file("a.yml", "new a"), file("b.yml", "new b")],
            &keeping(&store),
        )
        .unwrap();
        folder.add("b.yml", "changed by a person");
        let before = folder.snapshot();
        let record = store.last(&folder, Kind::Write).unwrap();
        expect(
            store.take_back(&record, &CAREFUL),
            &["b.yml was changed after ymlio wrote it", "--force"],
        );
        assert_eq!(folder.snapshot(), before);
        let outcome = store.take_back(&record, &Options { dry_run: true, ..FORCE }).unwrap();
        assert_eq!(
            actions(&outcome),
            [("a.yml", Action::Overwrite), ("b.yml", Action::Remove)]
        );
        assert_eq!(folder.snapshot(), before);
        store.take_back(&record, &FORCE).unwrap();
        assert_eq!((folder.text("a.yml"), folder.names().len()), ("old a".into(), 1));
        store
            .take_back(&store.last(&folder, Kind::Undo).unwrap(), &CAREFUL)
            .unwrap();
        assert_eq!(folder.snapshot(), before);
    }

    #[test]
    fn a_file_or_folder_that_is_gone_is_noticed() {
        let (folder, state) = (TestFolder::new(), TestFolder::new());
        let store = store(&state);
        let path = folder.add("out/a.yml", "old");
        write_file(&path, b"new".to_vec(), None, &keeping(&store)).unwrap();
        let record = store.last(&path, Kind::Write).unwrap();
        fs::remove_file(&path).unwrap();
        for dry_run in [true, false, true] {
            let options = Options { dry_run, ..CAREFUL };
            expect(
                store.take_back(&record, &options),
                &["a.yml was removed after ymlio wrote it"],
            );
            let _ = fs::remove_dir(folder.join("out"));
        }
        assert!(folder.names().is_empty());
        store.take_back(&record, &FORCE).unwrap();
        assert_eq!(folder.text("out/a.yml"), "old");
    }

    #[test]
    fn taking_back_what_is_already_back_changes_nothing() {
        let (folder, state) = (TestFolder::new(), TestFolder::new());
        let store = store(&state);
        let path = folder.add("a.yml", "old");
        write(&folder, vec![file("a.yml", "new")], &keeping(&store)).unwrap();
        fs::write(path, "old").unwrap();
        let outcome = store
            .take_back(&store.last(&folder, Kind::Write).unwrap(), &CAREFUL)
            .unwrap();
        assert!(outcome.is_unchanged() && store.records().next().is_none());
    }

    #[test]
    fn only_writes_of_the_place_are_found() {
        let (folder, state) = (TestFolder::new(), TestFolder::new());
        let store = store(&state);
        write(
            &folder.join("one"),
            vec![file("a.yml", "1"), file("b.yml", "1")],
            &keeping(&store),
        )
        .unwrap();
        write(&folder.join("two"), vec![file("a.yml", "2")], &keeping(&store)).unwrap();
        let folder_of = |place: &str| {
            store
                .last(&folder.join(place), Kind::Write)
                .map(|record| record.folder().to_path_buf())
        };
        assert_eq!(folder_of(""), Some(folder.join("two")));
        for place in ["one", "one/a.yml", "two/../one/b.yml"] {
            assert_eq!(folder_of(place), Some(folder.join("one")), "{place}");
        }
        assert_eq!(
            (folder_of("on"), folder_of("one/c.yml"), folder_of("three")),
            (None, None, None)
        );
        fs::remove_file(folder.join("one/b.yml")).unwrap();
        assert_eq!(folder_of("one/b.yml"), Some(folder.join("one")));
    }

    #[test]
    fn secrets_are_only_kept_if_somebody_asks() {
        let (folder, state) = (TestFolder::new(), TestFolder::new());
        folder.add("a.yml", "user: a\npassword: hunter2\n");
        let careful = store(&state);
        let outcome = write(&folder, vec![file("a.yml", "a: 1")], &keeping(&careful)).unwrap();
        assert_eq!((folder.text("a.yml"), kept(&state)), ("a: 1".into(), 0));
        let note = &outcome.notes[0].message;
        assert!(
            note.contains("cannot be taken back later") && note.contains("line 2: password"),
            "{note}"
        );
        assert!(!note.contains("hunter2"));
        folder.add("a.yml", "password: hunter2\n");
        let asked = careful.clone().with_secrets();
        assert!(
            write(&folder, vec![file("a.yml", "a: 1")], &keeping(&asked))
                .unwrap()
                .notes
                .is_empty()
        );
        asked
            .take_back(&asked.last(&folder, Kind::Write).unwrap(), &CAREFUL)
            .unwrap();
        assert_eq!(folder.text("a.yml"), "password: hunter2\n");
        // a new file leaves no content in the store
        assert!(
            write(&folder, vec![file("b.yml", "password: x\n")], &keeping(&careful))
                .unwrap()
                .notes
                .is_empty()
        );
    }

    #[test]
    fn old_and_large_writes_are_forgotten() {
        let (folder, state) = (TestFolder::new(), TestFolder::new());
        let big = "x".repeat(1000);
        folder.add("a.yml", &big);
        let small = store(&state).with_limits(Limits {
            size: 5000,
            ..Limits::default()
        });
        for number in 0..20 {
            write(
                &folder,
                vec![file("a.yml", &format!("{number}{big}"))],
                &keeping(&small),
            )
            .unwrap();
        }
        assert_eq!(kept(&state), 4);
        let record = small.last(&folder, Kind::Write).unwrap();
        assert_eq!(record.contents().unwrap(), [Some(format!("18{big}").into_bytes())]);
        let tiny = small.clone().with_limits(Limits {
            size: 100,
            ..Limits::default()
        });
        let outcome = write(&folder, vec![file("a.yml", "a")], &keeping(&tiny)).unwrap();
        assert!(outcome.notes[0].message.contains("larger than"), "{outcome:?}");
        let young = small.clone().with_limits(Limits {
            age: Duration::ZERO,
            ..Limits::default()
        });
        write(&folder, vec![file("a.yml", "b")], &keeping(&young)).unwrap();
        assert_eq!(kept(&state), 1);
        assert_eq!((small.clear().unwrap(), kept(&state)), (1, 0));
    }

    #[test]
    fn a_damaged_store_is_never_used() {
        let (folder, state) = (TestFolder::new(), TestFolder::new());
        let store = store(&state);
        folder.add("a.yml", "old content");
        write(&folder, vec![file("a.yml", "new")], &keeping(&store)).unwrap();
        let record = fs::read_dir(store.folder()).unwrap().next().unwrap().unwrap().path();
        let good = fs::read(&record).unwrap();
        for end in 0..good.len() {
            fs::write(&record, &good[..end]).unwrap();
            if let Some(record) = store.last(&folder, Kind::Write) {
                expect(store.take_back(&record, &FORCE), &["damaged"]);
            }
        }
        fs::write(
            &record,
            String::from_utf8(good).unwrap().replace("\ta.yml", "\t../a.yml"),
        )
        .unwrap();
        assert!(store.records().next().is_none());
        assert_eq!(folder.text("a.yml"), "new");
    }

    #[cfg(unix)]
    #[test]
    fn the_store_is_private() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let (folder, state) = (TestFolder::new(), TestFolder::new());
        let store = store(&state);
        write(&folder, vec![file("a.yml", "a")], &keeping(&store)).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().mode() & 0o777;
        fs::set_permissions(store.folder(), fs::Permissions::from_mode(0o755)).unwrap();
        write(&folder, vec![file("a.yml", "b")], &keeping(&store)).unwrap();
        assert_eq!((mode(store.folder()), mode(&state.join("state"))), (0o700, 0o700));
        for file in fs::read_dir(store.folder()).unwrap() {
            assert_eq!(mode(&file.unwrap().path()), 0o600);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_write_works_without_a_store() {
        use std::os::unix::fs::PermissionsExt;
        let (folder, state) = (TestFolder::new(), TestFolder::new());
        state.add("state", "a file and no folder");
        let outcome = write(&folder, vec![file("a.yml", "a")], &keeping(&store(&state))).unwrap();
        assert!(
            outcome.notes[0].message.contains("cannot be taken back later"),
            "{outcome:?}"
        );
        let locked = state.join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
        let outcome = write(
            &folder,
            vec![file("a.yml", "b")],
            &keeping(&Store::at(locked.join("undo"))),
        )
        .unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            rustix::process::geteuid().is_root() || outcome.notes.len() == 1,
            "{outcome:?}"
        );
        assert_eq!(folder.text("a.yml"), "b");
    }

    #[test]
    fn a_mode_comes_back_too() {
        let (folder, state) = (TestFolder::new(), TestFolder::new());
        let store = store(&state);
        folder.add("a.yml", "old");
        let before = folder.snapshot();
        write(&folder, vec![file("a.yml", "new").with_mode(0o600)], &keeping(&store)).unwrap();
        store
            .clone()
            .with_secrets()
            .take_back(&store.last(&folder, Kind::Write).unwrap(), &CAREFUL)
            .unwrap();
        assert_eq!(folder.snapshot(), before);
    }
}
