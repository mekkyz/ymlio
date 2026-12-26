//! Runs that are stopped or killed, and several runs at the same time.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

#[cfg(unix)]
#[test]
fn a_stopped_split_changes_nothing() {
    use std::process::Stdio;
    for count in [4000, 16000, 64000, 64000, 64000] {
        let text: String = (0..count).map(|number| format!("key{number}: {number}\n")).collect();
        let place = Workplace::new(&[("all.yml", &text)]);
        let mut command = place.command(&["split", "all.yml", "-o", "out"]);
        let mut child = command.stderr(Stdio::piped()).spawn().unwrap();
        while !place.path("out").exists() && child.try_wait().unwrap().is_none() {
            std::thread::yield_now();
        }
        let stopped = std::process::Command::new("kill")
            .args(["-INT", &child.id().to_string()])
            .status()
            .unwrap();
        let output = child.wait_with_output().unwrap();
        if output.status.success() || !stopped.success() {
            continue;
        }
        let messages = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(
            output.status.code() == Some(2) && messages.contains("stopped, nothing was changed"),
            "{messages}"
        );
        assert_eq!(place.names(), ["all.yml"]);
        return;
    }
    panic!("the program was always faster than the signal");
}

/// Kills a run in the middle of writing. The files had `a: 1`, and the run wanted 777 there.
#[cfg(test)]
#[cfg(unix)]
fn killed_in_the_middle(start: &[&str]) -> Workplace {
    use std::process::Stdio;
    for count in [300, 1200, 4800, 19200, 19200] {
        let place = Workplace::new(&[]);
        let name = |number| format!("v/{}f{number:04}.yml", if number % 2 == 1 { "sub/" } else { "" });
        for number in 0..count {
            place.write(&name(number), "a: 1 # keep\nb: 2\n");
        }
        let first = place.path(&name(0));
        let mut command = place.command(start);
        let mut child = command.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        while std::fs::read_to_string(&first).unwrap().starts_with("a: 1") && child.try_wait().unwrap().is_none() {
            std::thread::yield_now();
        }
        child.kill().unwrap();
        child.wait().unwrap();
        // near its end the run has written all files and still has its copies of the old ones
        let is_left = place.path("v/.confq-unfinished").exists();
        if is_left && (0..count).any(|number| place.read(&name(number)).starts_with("a: 1")) {
            return place;
        }
    }
    panic!("the program was always faster than the kill");
}

#[cfg(unix)]
#[test]
fn the_same_command_after_a_kill_changes_all_files() {
    let set = ["set", "v/**/*.yml", "a", "777"];
    let place = killed_in_the_middle(&set);
    let ran = place.run(&set);
    ran.expect(0, "", &["its changes are undone: v/f0000.yml", " values in "]);
    assert!(!ran.messages.contains("are so already"), "{}", ran.messages);
    let all = place.all();
    let texts: Vec<_> = all.iter().filter(|(name, _)| !name.ends_with('/')).collect();
    assert!(
        texts.len() >= 300 && texts.iter().all(|(_, text)| *text == "a: 777 # keep\nb: 2\n"),
        "{texts:?}"
    );

    let place = killed_in_the_middle(&set);
    place
        .run(&["set", "v/f0000.yml", "a", "777"])
        .expect(0, "", &["its changes are undone", "changed v/f0000.yml"]);
    assert!(!place.path("v/.confq-unfinished").exists());
}

#[cfg(unix)]
#[test]
fn a_script_that_saves_after_a_kill_undoes_the_changes_first() {
    let place = killed_in_the_middle(&["set", "v/**/*.yml", "a", "777"]);
    let name = "v/sub/f0001.yml";
    let before = confq_core::json::string(&place.read(name));
    let version = env!("CARGO_PKG_VERSION");
    let fields = format!("\"file\": \"{name}\", \"text\": \"b: 3\\n\", \"before\": {before}, \"document\": null");
    let request = format!("{{\"version\": \"{version}\", \"language\": \"python\", \"do\": \"save\", {fields}}}");
    let ran = place.run_with(&request, &["--library"]);
    assert!(ran.code == 0 && ran.messages.is_empty(), "{}", ran.messages);
    // the killed run perhaps came to this file, and then the script has read a value that is gone now
    let is_refused = ran.output.contains(&format!("{name} was changed in the meantime"));
    let expected = if is_refused { "a: 1 # keep\nb: 2\n" } else { "b: 3\n" };
    assert_eq!(place.read(name), expected, "{}", ran.output);
    assert!(
        is_refused || ran.output.contains("its changes are undone"),
        "{}",
        ran.output
    );
    assert!(!place.path("v/.confq-unfinished").exists() && place.read("v/f0000.yml").starts_with("a: 1"));
}

#[cfg(unix)]
#[test]
fn whoever_reads_after_a_kill_hears_of_it_once() {
    let place = killed_in_the_middle(&["set", "v/**/*.yml", "a", "777"]);
    let before = place.all();
    let note = "note: a run of confq was stopped in the middle of writing into v, so some files there are new";
    for arguments in [
        vec!["get", "v/f0000.yml", "a"],
        vec!["lint", "v"],
        vec!["diff", "v/f0000.yml", "v/sub/f0001.yml"],
        vec!["paths", "v/sub/f0001.yml"],
        vec!["set", "v/*.yml", "b", "3", "--dry-run"],
    ] {
        let ran = place.run(&arguments);
        assert_eq!(ran.messages.matches(note).count(), 1, "{arguments:?}: {}", ran.messages);
    }
    assert_eq!(place.all(), before);
    // the notes are one folder higher here
    place.run(&["set", "v/sub/f0001.yml", "b", "3"]).expect(
        0,
        "",
        &["its changes are undone", "changed v/sub/f0001.yml"],
    );
    assert_eq!(place.read("v/f0000.yml"), "a: 1 # keep\nb: 2\n");
}

#[cfg(unix)]
#[test]
fn check_and_a_trial_never_repair_a_folder() {
    let place = killed_in_the_middle(&["set", "v/**/*.yml", "a", "777"]);
    place.write("all.yml", "f0000.yml:\n  a: 1 # keep\n  b: 2\n");
    let before = place.all();
    let note = "a run of confq was stopped in the middle of writing into v, so some files there are new";
    for arguments in [
        vec!["check", "all.yml", "v"],
        vec!["combine", "v", "-o", "new.yml", "--dry-run"],
        vec!["combine", "v", "--into", "all.yml", "--dry-run"],
    ] {
        let ran = place.run(&arguments);
        assert_eq!(ran.messages.matches(note).count(), 1, "{arguments:?}: {}", ran.messages);
        assert_eq!(place.all(), before, "{arguments:?}");
    }
    place
        .run(&["combine", "v", "--into", "all.yml"])
        .expect(0, "", &["its changes are undone"]);
    assert_eq!(place.read("v/f0000.yml"), "a: 1 # keep\nb: 2\n");
    assert!(place.read("all.yml").starts_with("f0000.yml:\n  a: 1 # keep\n  b: 2\n"));
}

#[cfg(unix)]
#[test]
fn a_killed_split_is_repaired_before_the_parts_are_read() {
    use std::process::Stdio;
    for count in [2000, 8000, 32000, 64000, 64000] {
        let text: String = (0..count).map(|number| format!("key{number}: {number}\n")).collect();
        let place = Workplace::new(&[("all.yml", &text), ("out/mine.txt", "x\n")]);
        let mut command = place.command(&["split", "all.yml", "-o", "out"]);
        let mut child = command.stderr(Stdio::null()).spawn().unwrap();
        // the first part is there, and many others are not
        while !place.path("out/key0.yml").exists() && child.try_wait().unwrap().is_none() {
            std::thread::yield_now();
        }
        child.kill().unwrap();
        child.wait().unwrap();
        let last = place.path(&format!("out/key{}.yml", count - 1));
        if !place.path("out/.confq-unfinished").exists() || last.exists() {
            continue;
        }
        let ran = place.run(&["combine", "out", "--stdout"]);
        ran.expect(0, "mine.txt:\n  __RAW: |\n    x\n", &["a run of confq was stopped"]);
        assert_eq!(place.names(), ["all.yml", "out/", "out/mine.txt"]);
        return;
    }
    panic!("the program was always faster than the kill");
}

/// A repository can hold the notes of a stopped run too.
#[test]
fn notes_that_come_with_a_repository_change_nothing() {
    let header = "# This file is from confq. If no confq is running, one was stopped in the middle: the next run in this \
                  folder repairs it.\nconfq run 1\nstate back   \nrun 0123456789abcdef\n";
    // the length and the fingerprint of "x\n"
    let notes = format!("{header}file\t0\t-\t2:08f0de07b58d2b17\t.env\nproof 0123456789abcdef\n");
    let place = Workplace::new(&[("a.yml", "a: 1\n"), (".env", "x\n"), (".confq-unfinished", &notes)]);
    let before = place.all();
    for arguments in [
        vec!["set", "a.yml", "a", "2"],
        vec!["split", "a.yml", "--name", "{key}.txt.yml"],
    ] {
        place.run(&arguments).expect(
            2,
            "",
            &["you did not write it on this computer", "remove it and all files"],
        );
        assert_eq!(place.all(), before);
    }
    place.run(&["get", "a.yml", "a"]).expect(0, "1\n", &[]);
}

#[test]
fn several_runs_into_one_folder_never_mix_their_files() {
    let text = |number: usize| (0..40).map(|key| format!("key{key}: {number}\n")).collect::<String>();
    let names: Vec<String> = (0..6).map(|number| format!("{number}.yml")).collect();
    let place = Workplace::new(&[]);
    for (number, name) in names.iter().enumerate() {
        place.write(name, &text(number));
    }
    for _ in 0..5 {
        let run = |name: &String| {
            place
                .command(&["split", name, "-o", "out", "--force"])
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap()
        };
        for mut child in names.iter().map(run).collect::<Vec<_>>() {
            assert!(child.wait().unwrap().success());
        }
        let written: Vec<String> = (0..40).map(|key| place.read(&format!("out/key{key}.yml"))).collect();
        assert!(written.iter().all(|content| *content == written[0]), "{written:?}");
        let all = place.names();
        assert!(!all.iter().any(|name| name.contains(".confq")), "{all:?}");
    }
}

#[cfg(unix)]
#[test]
fn a_file_of_another_user_in_a_shared_folder_leaves_nothing_behind() {
    use std::os::unix::fs::{PermissionsExt, chown};
    use std::os::unix::process::CommandExt;
    const NOBODY: u32 = 65534;
    if !rustix::process::geteuid().is_root() {
        eprintln!("not tested, only root can work as another user");
        return;
    }
    let place = Workplace::new(&[("a.yml", "a: 1\n"), ("own.yml", "a: 1\n")]);
    let set_mode = |name: &str, mode| {
        std::fs::set_permissions(place.path(name), std::fs::Permissions::from_mode(mode)).unwrap();
    };
    // such as /tmp
    set_mode("", 0o1777);
    set_mode("a.yml", 0o666);
    chown(place.path("own.yml"), Some(NOBODY), None).unwrap();
    chown(place.home(), Some(NOBODY), None).unwrap();
    let run = |arguments: &[&str]| place.finish(place.command(arguments).uid(NOBODY).output().unwrap());
    if place.command(&["--version"]).uid(NOBODY).output().is_err() {
        eprintln!("not tested, another user cannot start the program from this folder");
        return;
    }
    let before = place.all();
    for _ in 0..2 {
        run(&["set", "a.yml", "a", "2"]).expect(2, "", &["no permission for a.yml (nothing was changed)"]);
        assert_eq!(place.all(), before);
    }
    run(&["set", "own.yml", "a", "2"]).expect(0, "", &["changed own.yml"]);
}
