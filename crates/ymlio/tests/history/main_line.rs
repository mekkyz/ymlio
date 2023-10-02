//! Which side of a merge counts, and what is said about the other one.

use super::*;

/// Both sides start at the first commit, each is a list of authors and texts.
fn merged(name: &str, first: &str, side: &[(&str, &str)], main: &[(&str, &str)], merge: &str) -> Repository {
    let repository = Repository::new(name);
    repository.commit("Alice", "first", &[("a.yml", first)]);
    repository.git(&["switch", "-qc", "side"]);
    for (author, text) in side {
        repository.commit(author, "side", &[("a.yml", text)]);
    }
    repository.git(&["switch", "-q", "main"]);
    for (author, text) in main {
        repository.commit(author, "main", &[("a.yml", text)]);
    }
    repository.merge("Max", "merge", "side", &[("a.yml", merge)]);
    repository
}

fn short_head(repository: &Repository) -> String {
    let head = repository.git(&["rev-parse", "--short=8", "HEAD"]);
    head.trim().to_string()
}

/// Both sides have the value, and the main line counts.
#[test]
fn a_value_that_a_branch_removed_and_brought_back() {
    let repository = merged(
        "back-on-a-branch",
        "image: nginx:1\nlimit: 5\nport: 80\n",
        &[
            ("Bob", "image: nginx:2\nport: 80\n"),
            ("Bill", "image: nginx:2\nlimit: 5\nport: 80\n"),
        ],
        &[("Cora", "image: nginx:1\nlimit: 5\nport: 80\n# the shop\n")],
        "image: nginx:2\nlimit: 5\nport: 80\n# the shop\n",
    );
    expect(&repository, "a.yml", "limit", &["Alice added limit: 5"]);
    let expected = [
        "Bob changed image: nginx:1 -> nginx:2",
        "Alice added limit: 5",
        "Alice added port: 80",
    ];
    assert_eq!(overview(&repository, "a.yml"), expected);
    expect_list_like_paths(&repository, "a.yml");
}

#[test]
fn a_merge_that_throws_a_change_of_the_main_line_away() {
    let text = |limit: &str, other: &str, third: &str| format!("limit: {limit}\nother: {other}\nthird: {third}\n");
    let undone = [
        "Max changed limit: 2 -> 1",
        "Mia changed limit: 1 -> 2",
        "Alice added limit: 1",
    ];
    // the merge has the file of the branch, a mixed one, or the branch never changed the file
    for (name, side, main, merge) in [
        (
            "thrown-away",
            text("1", "7", "1"),
            text("2", "1", "1"),
            text("1", "7", "1"),
        ),
        (
            "thrown-away-mixed",
            text("1", "7", "1"),
            text("2", "1", "3"),
            text("1", "7", "3"),
        ),
        (
            "thrown-away-old",
            text("1", "1", "1"),
            text("2", "1", "1"),
            text("1", "1", "1"),
        ),
    ] {
        let repository = merged(name, &text("1", "1", "1"), &[("Lea", &side)], &[("Mia", &main)], &merge);
        expect(&repository, "a.yml", "limit", &undone);
        let report = ask(&repository, "a.yml", "limit");
        assert_eq!(report.notes, [""; 0]);
        let list = overview(&repository, "a.yml");
        assert!(list.contains(&undone[0].to_string()), "{list:?}");
        expect_list_like_paths(&repository, "a.yml");
        let whole = lines(&ask(&repository, "a.yml", ""));
        assert!(whole.contains(&undone[0].to_string()), "{whole:?}");
    }
    // a value that was removed on the main line is back
    let repository = merged(
        "thrown-away-removal",
        "a: 1\ndebug: on\nc: 1\n",
        &[("Lea", "a: 2\ndebug: on\nc: 1\n")],
        &[("Mia", "a: 1\nc: 1\n")],
        "a: 2\ndebug: on\nc: 1\n",
    );
    expect(
        &repository,
        "a.yml",
        "debug",
        &[
            "Max came back debug: on",
            "Mia removed debug: on",
            "Alice added debug: on",
        ],
    );
    let debug = list(&repository, "a.yml")
        .changes
        .into_iter()
        .find(|change| change.place.path == "debug");
    assert_eq!(debug.unwrap().kind, ChangeKind::CameBack);
}

/// Somebody merges the main line into the branch and keeps the old value.
#[test]
fn a_change_of_the_main_line_is_lost_on_a_branch() {
    let repository = Repository::new("lost-on-a-branch");
    let text = |limit: &str, other: &str| format!("limit: {limit}\nother: {other}\nlast: 1\n");
    repository.commit("Alice", "first", &[("a.yml", &text("1", "1"))]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Lea", "other", &[("a.yml", &text("1", "7"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Mia", "limit", &[("a.yml", &text("2", "1"))]);
    repository.git(&["switch", "-q", "side"]);
    repository.merge("Lea", "main into side", "main", &[("a.yml", &text("1", "7"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.merge("Max", "side into main", "side", &[("a.yml", &text("1", "7"))]);
    let expected = [
        "Lea changed limit: 2 -> 1",
        "Mia changed limit: 1 -> 2",
        "Alice added limit: 1",
    ];
    expect(&repository, "a.yml", "limit", &expected);
    expect_list_like_paths(&repository, "a.yml");
}

/// Such a value was never on the main line, or somebody had to choose one of two.
#[test]
fn a_note_says_what_a_merge_did_not_take() {
    let text = |limit: &str, other: &str| format!("limit: {limit}\nother: {other}\n");
    let repository = merged(
        "kept-the-main-line",
        &text("1", "1"),
        &[("Lea", &text("2", "1"))],
        &[("Mia", &text("1", "3"))],
        &text("1", "3"),
    );
    let report = ask(&repository, "a.yml", "limit");
    assert_eq!(lines(&report), ["Alice added limit: 1"]);
    let merge = short_head(&repository);
    assert_eq!(
        report.notes,
        [format!("the merge {merge} did not take over \"2\" from its other side")]
    );
    assert_eq!(
        ask(&repository, "a.yml", "").notes,
        [format!(
            "the merge {merge} did not take over limit \"2\" from its other side"
        )]
    );
    let mut late = request(&repository, "a.yml", "limit");
    late.since = Some("2026-06-01".into());
    assert_eq!(history(&late).unwrap().notes, [""; 0], "the merge is older");

    let repository = merged(
        "both-changed",
        &text("1", "1"),
        &[("Lea", &text("2", "1"))],
        &[("Mia", &text("3", "1"))],
        &text("2", "1"),
    );
    let report = ask(&repository, "a.yml", "limit");
    assert_eq!(lines(&report), ["Lea changed limit: 1 -> 2", "Alice added limit: 1"]);
    let merge = short_head(&repository);
    let note = format!("the main line had \"3\" until the merge {merge}, which took the value of its other side");
    assert_eq!(report.notes, [note]);
    let note = format!("the main line had limit \"3\" until the merge {merge}, which took the value of its other side");
    assert_eq!(
        ask(&repository, "a.yml", "").notes,
        [note],
        "the whole file has the note too"
    );
    // on a branch the main line goes on with its own value
    let repository = Repository::new("both-changed-on-a-branch");
    repository.commit("Alice", "first", &[("a.yml", &text("1", "1"))]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Lea", "limit", &[("a.yml", &text("2", "1"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Mia", "limit", &[("a.yml", &text("3", "1"))]);
    repository.git(&["switch", "-q", "side"]);
    repository.merge("Lea", "main into side", "main", &[("a.yml", &text("2", "1"))]);
    let before = short_head(&repository);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Mia", "other", &[("a.yml", &text("3", "5"))]);
    repository.merge("Max", "side into main", "side", &[("a.yml", &text("2", "5"))]);
    let notes = ask(&repository, "a.yml", "limit").notes;
    assert!(notes.iter().all(|note| !note.contains(&before)), "{notes:?}");
    // several values of one merge are one note
    let [first, side, main] = ["1", "2", "3"].map(|value| text(value, value));
    let repository = merged("both-of-both", &first, &[("Lea", &side)], &[("Mia", &main)], &side);
    let merge = short_head(&repository);
    let note = format!(
        "the main line had limit \"3\", other \"3\" until the merge {merge}, which took the values of its other side"
    );
    assert_eq!(ask(&repository, "a.yml", "").notes, [note]);
    // both changes are in the merge, so there is no note
    let repository = merged(
        "both-taken",
        &text("1", "1"),
        &[("Lea", &text("2", "1"))],
        &[("Mia", &text("1", "3"))],
        &text("2", "3"),
    );
    for path in ["limit", "other"] {
        assert_eq!(ask(&repository, "a.yml", path).notes, [""; 0]);
    }
}

/// Git leaves out a side if the merge has the whole file of the other one.
#[test]
fn a_change_that_was_taken_back_is_told_whatever_else_changed() {
    let text = |limit: &str, other: &str, third: &str| format!("limit: {limit}\nother: {other}\nthird: {third}\n");
    for third in ["1", "3"] {
        let repository = merged(
            &format!("taken-back-{third}"),
            &text("1", "1", "1"),
            &[("Lea", &text("1", "7", "1"))],
            &[("Mia", &text("2", "1", "1")), ("Mia", &text("1", "1", third))],
            &text("1", "7", third),
        );
        let expected = [
            "Mia changed limit: 2 -> 1",
            "Mia changed limit: 1 -> 2",
            "Alice added limit: 1",
        ];
        expect(&repository, "a.yml", "limit", &expected);
        expect_list_like_paths(&repository, "a.yml");
    }
}

/// Both sides are merged into each other, so they have two last commits in common.
#[test]
fn sides_that_were_merged_crosswise() {
    let repository = Repository::new("crosswise");
    let text = |one: &str, two: &str| format!("one: {one}\ntwo: {two}\n");
    repository.commit("Alice", "first", &[("a.yml", &text("1", "1"))]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Lea", "two", &[("a.yml", &text("1", "2"))]);
    repository.git(&["branch", "side-before"]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Mia", "one", &[("a.yml", &text("2", "1"))]);
    repository.git(&["branch", "main-before"]);
    repository.merge("Max", "side into main", "side-before", &[("a.yml", &text("2", "2"))]);
    repository.git(&["switch", "-q", "side"]);
    repository.merge("Lea", "main into side", "main-before", &[("a.yml", &text("2", "2"))]);
    repository.commit("Lea", "three", &[("a.yml", &text("3", "2"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Mia", "three", &[("a.yml", &text("2", "3"))]);
    repository.merge("Max", "again", "side", &[("a.yml", &text("3", "3"))]);
    let one = [
        "Lea changed one: 2 -> 3",
        "Mia changed one: 1 -> 2",
        "Alice added one: 1",
    ];
    let two = [
        "Mia changed two: 2 -> 3",
        "Lea changed two: 1 -> 2",
        "Alice added two: 1",
    ];
    for (path, expected) in [("one", one), ("two", two)] {
        expect(&repository, "a.yml", path, &expected);
        assert_eq!(ask(&repository, "a.yml", path).notes, [""; 0]);
    }
    expect_list_like_paths(&repository, "a.yml");
}

/// In a fork the main line is the second side of a merge, and the first commits of the fork are copies.
#[test]
fn the_main_line_is_followed_also_if_it_is_merged_into_a_branch() {
    let repository = Repository::new("fork");
    let text = |one: &str, two: &str| format!("one: {one}\ntwo: {two}\nlast: 1\n");
    repository.commit("Alice", "first", &[("a.yml", &text("1", "1"))]);
    repository.commit("Bob", "one", &[("a.yml", &text("2", "1"))]);
    repository.git(&["switch", "-q", "--orphan", "fork"]);
    repository.commit("Eve", "a copy of everything", &[("a.yml", &text("2", "1"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "two", &[("a.yml", &text("2", "2"))]);
    repository.git(&["switch", "-q", "fork"]);
    let merge = [
        "-c",
        "user.name=x",
        "-c",
        "user.email=x",
        "merge",
        "-q",
        "--no-commit",
        "--allow-unrelated-histories",
        "main",
    ];
    repository.try_git(&merge);
    repository.commit(
        "Eve",
        "main into the fork",
        &[("a.yml", &format!("{}# mine\n", text("2", "2")))],
    );
    repository.commit("Eve", "new", &[("a.yml", &format!("{}new: 1\n", text("2", "2")))]);
    repository.git(&["switch", "-q", "main"]);
    repository.merge("Dave", "merge the fork", "fork", &[]);
    let expected = [
        "Eve added new: 1",
        "Carol changed two: 1 -> 2",
        "Bob changed one: 1 -> 2",
        "Alice added last: 1",
    ];
    assert_eq!(overview(&repository, "a.yml"), expected);
    expect_list_like_paths(&repository, "a.yml");
}

/// The main line got a copy of a file that had been written on a branch, so the branch has its history.
#[test]
fn a_copy_on_the_main_line_does_not_hide_the_original() {
    for copy in ["one: 2\ntwo: 2\nlast: 1\n", "one: 2\ntwo: 2\nlast: 1\n# a copy\n"] {
        let repository = Repository::new("original-on-a-branch");
        repository.commit("Alice", "something else", &[("other", "x")]);
        repository.git(&["switch", "-qc", "beta"]);
        repository.commit("Bob", "first", &[("a.yml", "one: 1\ntwo: 1\nlast: 1\n")]);
        repository.commit("Bob", "one", &[("a.yml", "one: 2\ntwo: 1\nlast: 1\n")]);
        repository.commit("Carol", "two", &[("a.yml", "one: 2\ntwo: 2\nlast: 1\n")]);
        repository.git(&["switch", "-q", "main"]);
        repository.commit("Dave", "a copy", &[("a.yml", copy)]);
        repository.git(&["switch", "-q", "beta"]);
        repository.merge(
            "Erin",
            "main into beta",
            "main",
            &[("a.yml", "one: 2\ntwo: 2\nlast: 1\n")],
        );
        repository.git(&["switch", "-q", "main"]);
        repository.merge(
            "Frank",
            "beta into main",
            "beta",
            &[("a.yml", "one: 2\ntwo: 2\nlast: 1\n")],
        );
        let expected = [
            "Carol changed two: 1 -> 2",
            "Bob changed one: 1 -> 2",
            "Bob added : 3 values",
        ];
        expect(&repository, "a.yml", "", &expected);
        expect_list_like_paths(&repository, "a.yml");
    }
}
