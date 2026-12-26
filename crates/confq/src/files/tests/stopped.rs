//! The next run repairs what a killed one left.

use super::*;
use crate::files::journal::{Change, Fingerprint};

#[test]
fn the_next_run_repairs_what_a_killed_one_has_left() {
    let planned = || {
        vec![
            file("a.yml", "new a"),
            file("new/deep/b.yml", "new b"),
            file("c.yml", "new c"),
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
        crate::files::folder::WITHOUT_LINKS.set(number >= all.len());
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
            outcome.notes[0].message.contains("what it left behind is removed"),
            "{outcome:?}"
        );
        assert_eq!(folder.names(), ["a.yml", "b", "b/c.yml", "d.yml"]);
        assert_eq!(folder.text("a.yml"), "new");
    }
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
    let copies: Vec<&String> = names.iter().filter(|name| name.starts_with(".confq")).collect();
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
        ".confq-0123456789abcdef-0.old",
        ".confq-0123456789abcdef-1.new",
        ".confq-notes.tmp",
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
        &["is not from this version of confq"],
    );
    assert_eq!(folder.snapshot(), before);
}

#[test]
fn only_files_of_a_stopped_run_are_taken_back_by_name() {
    let folder = TestFolder::new();
    for name in ["a.yml", "sub/b.yml", "other.yml"] {
        folder.add(name, "old");
    }
    let planned = vec![file("a.yml", "new"), file("sub/b.yml", "new"), file("sub/c.yml", "c")];
    kill(&folder, planned, State::Ready, 1);
    let mut runs = StoppedRuns::new();
    assert!(runs.notes(&folder.join("other.yml")).is_empty());
    assert!(runs.take_back(&folder.join("other.yml"), &FORCE).unwrap().is_empty());
    assert!(
        runs.notes(&folder.join("sub/b.yml"))[0]
            .message
            .contains("some files there are new")
    );
    let notes = runs.take_back(&folder.join("sub/b.yml"), &FORCE).unwrap();
    assert!(
        notes[0].message.contains("its changes are undone") && notes[0].message.ends_with("a.yml"),
        "{notes:?}"
    );
    assert_eq!(folder.names(), ["a.yml", "other.yml", "sub", "sub/b.yml"]);
    assert_eq!(folder.text("a.yml"), "old");
}

#[test]
fn notes_of_a_stranger_change_nothing() {
    use crate::files::key::{Key, tests::KEY};
    let own = KEY.get();
    for stranger in [Some(Key::of_a_test(9)), None] {
        let folder = TestFolder::new();
        folder.add("a.yml", "old");
        KEY.set(stranger);
        kill(&folder, vec![file("a.yml", "new"), file("b.yml", "b")], State::Ready, 1);
        KEY.set(own);
        let before = folder.snapshot();
        expect(
            write(&folder, vec![file("c.yml", "c")], &FORCE),
            &["you did not write it on this computer", "nothing is undone"],
        );
        let mut runs = StoppedRuns::new();
        assert!(runs.take_back(&folder.join("a.yml"), &FORCE).unwrap().is_empty());
        let notes = runs.notes(&folder.join("a.yml"));
        assert!(
            notes.len() == 1 && notes[0].message.contains("you did not write it"),
            "{notes:?}"
        );
        assert!(runs.notes(&folder.join("a.yml")).is_empty(), "it is said once");
        assert_eq!(folder.snapshot(), before);
    }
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
    journal.changes.push(Change {
        number: 0,
        name: "../outside.yml".into(),
        before: None,
        after: print,
    });
    let text = journal.text().replacen("writing", "ready  ", 1);
    parent.add(&format!("target/{CONTROL_FILE}"), &text);
    expect(repair(&parent.join("target"), &FORCE), &["is not from this version"]);
    assert_eq!(parent.text("outside.yml"), "x");
}
