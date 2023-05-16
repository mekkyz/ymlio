//! Links, modes and everything else that Windows does not have.

use super::run::is_other_name_allowed;
use super::*;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::time::Instant;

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
        write_file(&parent.join(name), name.into(), None, &FORCE).unwrap();
        assert!(fs::symlink_metadata(parent.join(name)).unwrap().is_symlink());
        assert_eq!(parent.text("real/a.yml"), name);
    }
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
    for (name, old) in [("script.yml", 0o755), ("secret.yml", 0o600), ("shared.yml", 0o666)] {
        set_mode(&folder.add(name, "old"), old);
    }
    let planned = vec![
        file("script.yml", "new"),
        file("secret.yml", "new"),
        file("shared.yml", "new"),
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
        ("new.yml", 0o600),
    ] {
        assert_eq!(mode(folder.join(name)), expected, "{name}");
    }
}

#[test]
fn a_secret_is_never_readable_for_others() {
    let folder = TestFolder::new();
    set_mode(&folder.add("secret.yml", "old"), 0o600);
    let mut count = 0;
    disturb(&folder, vec![file("secret.yml", "new")], &mut || {
        for name in folder
            .names()
            .into_iter()
            .filter(|name| name.ends_with(".new") || name.ends_with(".old"))
        {
            assert_eq!(mode(folder.join(&name)), 0o600, "{name}");
            count += 1;
        }
    })
    .unwrap();
    assert_eq!(count, 2);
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
    assert!(!is_other_name_allowed(&locked.join("new")));
    set_mode(&locked, 0o755);
    assert!(is_other_name_allowed(&locked.join("new")));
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

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn extended_attributes_stay_with_the_file() {
    use rustix::fs::{XattrFlags, getxattr, setxattr};
    let folder = TestFolder::new();
    let path = folder.add("a.yml", "old");
    if setxattr(&path, "user.owner", b"team-a", XattrFlags::empty()).is_err() {
        return; // this disk has none
    }
    for without_links in [false, true] {
        crate::files::folder::WITHOUT_LINKS.set(without_links);
        write(
            &folder,
            vec![file("a.yml", if without_links { "2" } else { "1" })],
            &FORCE,
        )
        .unwrap();
        let mut value = [0_u8; 20];
        let length = getxattr(&path, "user.owner", &mut value).unwrap();
        assert_eq!(&value[..length], b"team-a");
        // the old content comes back with them
        kill(&folder, vec![file("a.yml", "new")], State::Ready, 1);
        repair(&folder, &FORCE).unwrap();
        assert_eq!(getxattr(&path, "user.owner", &mut value), Ok(6));
    }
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

/// Runs [`helper_in_another_process`] with limits that the shell sets.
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
        let planned = (0..ENDLESS).map(|number| file(&format!("{}/{number}.yml", number % 3), &letter.repeat(20_000)));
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
    let output = helper("relative names", &folder, "unlimited").output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(folder.names(), ["b.yml", "c.yml", "new", "new/deep", "new/deep/d.yml"]);
}

#[test]
fn a_disk_without_hard_links_is_no_problem() {
    crate::files::folder::WITHOUT_LINKS.set(true);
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
    crate::files::run::write_private(&Folder::open(&folder).unwrap(), "a.yml", b"secret").unwrap();
    assert_eq!(
        (mode(folder.join("a.yml")), folder.text("a.yml")),
        (0o600, "secret".into())
    );
}
