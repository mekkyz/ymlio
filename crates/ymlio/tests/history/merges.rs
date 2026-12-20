//! Branches, merges and what they leave out.

use super::*;

/// Today's part comes from a side that never had the value.
#[test]
fn a_value_went_away_with_its_part_on_a_merged_branch() {
    for (name, rest) in [("gone-with-its-part", ""), ("gone-with-its-part-2", "y: 1\n")] {
        let repository = Repository::new(name);
        let web = "web:\n  image: nginx:1\n";
        repository.commit("Alice", "first", &[("a.yml", &format!("{web}x: 1\n"))]);
        repository.git(&["switch", "-qc", "side"]);
        repository.commit("Bob", "other", &[("a.yml", &format!("{web}x: 2\n"))]);
        repository.git(&["switch", "-q", "main"]);
        repository.commit("Carol", "port", &[("a.yml", &format!("{web}  port: 80\nx: 1\n"))]);
        repository.commit("Dave", "no web", &[("a.yml", &format!("x: 1\n{rest}"))]);
        let merged = format!("{web}x: 2\n{rest}");
        repository.merge("Erin", "web from the side", "side", &[("a.yml", &merged)]);
        let report = ask(&repository, "a.yml", "web.port");
        let expected = ["Dave removed web.port: 80", "Carol added web.port: 80"];
        assert_eq!(lines(&report), expected, "{name}");
        // it was on the main line, so nobody may be told that it was only on a branch
        assert!(report.is_single && report.notes.is_empty(), "{report:?}");
    }
}

/// The part of today comes from the side that lost the value, so the other side has nothing to say about it.
#[test]
fn a_value_is_lost_on_the_side_that_the_merge_took() {
    let repository = Repository::new("lost-on-a-side");
    let web = "web:\n  image: nginx:1\n  user: shop\n";
    let first = format!("{web}  restart: always\nx: 1\n");
    repository.commit("Alice", "first", &[("a.yml", &first)]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "no restart", &[("a.yml", &format!("{web}x: 1\n"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "no web", &[("a.yml", "x: 2\n")]);
    repository.merge(
        "Dave",
        "web from the side",
        "side",
        &[("a.yml", &format!("{web}x: 2\n"))],
    );
    let expected = ["Bob removed web.restart: always", "Alice added web.restart: always"];
    expect(&repository, "a.yml", "web.restart", &expected);
}

#[test]
fn a_merge_that_took_over_a_change_is_not_listed() {
    let repository = Repository::new("merge");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "web on the side", &[("a.yml", &COMPOSE.replace("1.27", "1.28"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit(
        "Carol",
        "db on main",
        &[("a.yml", &COMPOSE.replace("postgres:16", "postgres:17"))],
    );
    let both = COMPOSE.replace("1.27", "1.28").replace("postgres:16", "postgres:17");
    repository.merge("Dave", "merge side", "side", &[("a.yml", &both)]);
    let web = "Bob changed services.web.image: nginx:1.27 -> nginx:1.28";
    let db = "Carol changed services.db.image: postgres:16 -> postgres:17";
    expect(
        &repository,
        "a.yml",
        "services.web.image",
        &[web, "Alice added services.web.image: nginx:1.27"],
    );
    expect(
        &repository,
        "a.yml",
        "services.db.image",
        &[db, "Alice added services.db.image: postgres:16"],
    );
    expect(
        &repository,
        "a.yml",
        "services",
        &[db, web, "Alice added services: 6 values"],
    );
    let overview = overview(&repository, "a.yml");
    assert_eq!(overview[..2], [db, web]);
    assert_eq!(overview.len(), 6);
}

#[test]
fn a_change_that_a_merge_gave_up_is_not_listed() {
    let repository = Repository::new("merge-ours");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "side", &[("a.yml", "a: 2\nb: 2\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "main", &[("a.yml", "a: 3\nb: 1\n")]);
    repository.merge("Dave", "a from main, b from side", "side", &[("a.yml", "a: 3\nb: 2\n")]);
    expect(
        &repository,
        "a.yml",
        "a",
        &["Carol changed a: 1 -> 3", "Alice added a: 1"],
    );
    expect(
        &repository,
        "a.yml",
        "",
        &[
            "Carol changed a: 1 -> 3",
            "Bob changed b: 1 -> 2",
            "Alice added : 2 values",
        ],
    );
}

#[test]
fn a_change_in_the_merge_itself_is_listed() {
    let repository = Repository::new("merge-own");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "side", &[("a.yml", "a: 2\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "main", &[("a.yml", "a: 3\n")]);
    repository.merge("Dave", "merge", "side", &[("a.yml", "a: 4\n")]);
    expect(
        &repository,
        "a.yml",
        "a",
        &[
            "Dave changed a: 3 -> 4",
            "Carol changed a: 1 -> 3",
            "Bob changed a: 1 -> 2",
            "Alice added a: 1",
        ],
    );
}

#[test]
fn a_value_that_was_only_on_a_merged_branch() {
    let repository = Repository::new("only-on-a-branch");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "limit", &[("a.yml", "a: 1\nlimit: 5\n")]);
    repository.commit("Carol", "limit away", &[("a.yml", "a: 1\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Dave", "other", &[("other", "x")]);
    repository.merge("Erin", "merge side", "side", &[]);
    let expected = ["Carol removed limit: 5", "Bob added limit: 5"];
    expect(&repository, "a.yml", "limit", &expected);
    let note = "this was only on a branch, and it was gone before the branch was merged";
    assert_eq!(ask(&repository, "a.yml", "limit").notes, [note]);
    assert_eq!(
        history(&request(&repository, "a.yml", "limits")).unwrap_err().code,
        "no-such-key"
    );
    // a merge that leaves it out
    for (branch, main) in [("second", "a: 1\n"), ("third", "a: 2\n")] {
        repository.git(&["switch", "-qc", branch]);
        repository.commit("Frank", branch, &[("a.yml", &format!("a: 1\n{branch}: 5\n"))]);
        repository.git(&["switch", "-q", "main"]);
        repository.commit("Grace", "main", &[("a.yml", main), ("other", branch)]);
        repository.merge("Heidi", "merge", branch, &[("a.yml", main)]);
        let merge = repository.newest();
        let report = ask(&repository, "a.yml", branch);
        assert_eq!(lines(&report), [format!("Frank added {branch}: 5")]);
        let note = format!("this was only on a branch, and the merge {merge} did not take it over");
        assert_eq!(report.notes, [note]);
    }
}

#[test]
fn a_key_renamed_on_one_side_and_changed_on_the_other() {
    let repository = Repository::new("merge-rename");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "change", &[("a.yml", &COMPOSE.replace("1.27", "1.28"))]);
    repository.git(&["switch", "-q", "main"]);
    let renamed = COMPOSE.replace("web:", "frontend:");
    repository.commit("Carol", "rename", &[("a.yml", &renamed)]);
    repository.merge("Dave", "merge", "side", &[("a.yml", &renamed.replace("1.27", "1.28"))]);
    expect(
        &repository,
        "a.yml",
        "services.frontend.image",
        &[
            "Carol renamed services.frontend from a.yml services.web (3 of 3)",
            "Bob changed services.web.image: nginx:1.27 -> nginx:1.28",
            "Alice added services.web.image: nginx:1.27",
        ],
    );
}

#[test]
fn a_file_renamed_on_one_side_and_changed_on_the_other() {
    let repository = Repository::new("merge-file");
    repository.commit("Alice", "first", &[("old.yml", COMPOSE)]);
    repository.git(&["switch", "-qc", "side"]);
    let changed = COMPOSE.replace("1.27", "1.28");
    repository.commit("Bob", "change", &[("old.yml", &changed)]);
    repository.git(&["switch", "-q", "main"]);
    repository.delete("old.yml");
    repository.commit("Carol", "rename", &[("new.yml", COMPOSE)]);
    repository.delete("old.yml");
    repository.merge("Dave", "merge", "side", &[("new.yml", &changed)]);
    expect(
        &repository,
        "new.yml",
        "services.web.image",
        &[
            "Carol renamed  from old.yml (6 of 6)",
            "Bob changed services.web.image: nginx:1.27 -> nginx:1.28",
            "Alice added services.web.image: nginx:1.27",
        ],
    );
    expect(
        &repository,
        "new.yml",
        "services.db.user",
        &[
            "Carol renamed  from old.yml (6 of 6)",
            "Alice added services.db.user: shop",
        ],
    );
}

#[test]
fn a_key_renamed_in_the_merge_itself() {
    let repository = Repository::new("merge-own-rename");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "side", &[("a.yml", &COMPOSE.replace("1.27", "1.28"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "main", &[("a.yml", &COMPOSE.replace("shop", "store"))]);
    let merged = COMPOSE.replace("1.27", "1.28").replace("web:", "frontend:");
    repository.merge("Dave", "merge", "side", &[("a.yml", &merged)]);
    expect(
        &repository,
        "a.yml",
        "services.frontend.image",
        &[
            "Dave renamed services.frontend from a.yml services.web (3 of 3)",
            "Bob changed services.web.image: nginx:1.27 -> nginx:1.28",
            "Alice added services.web.image: nginx:1.27",
        ],
    );
}

/// The side added the value under the name that the key had before both new ones.
#[test]
fn a_key_renamed_twice_while_a_side_added_a_value() {
    let repository = Repository::new("merge-renamed-twice");
    let web =
        |name: &str, user: &str| format!("x:\n  {name}:\n    image: nginx:1.27\n    host: example.org\n{user}y: 1\n");
    let user = "    user: shop\n";
    repository.commit("Alice", "first", &[("a.yml", &web("api", ""))]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "user", &[("a.yml", &web("api", user))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "job", &[("a.yml", &web("job", ""))]);
    repository.commit("Dave", "site", &[("a.yml", &web("site", ""))]);
    repository.merge("Erin", "merge", "side", &[("a.yml", &web("site", user))]);
    let expected = [
        "Dave renamed x.site from a.yml x.job (2 of 2)",
        "Carol renamed x.job from a.yml x.api (2 of 2)",
        "Bob added x.api.user: shop",
    ];
    expect(&repository, "a.yml", "x.site.user", &expected);
}

/// Nobody renamed the key on the side that has the new name, so the merge has to say where the value comes from.
#[test]
fn a_value_from_another_key_of_the_other_side() {
    let repository = Repository::new("merge-other-key");
    repository.commit("Alice", "first", &[("a.yml", "old: value-1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "side", &[("a.yml", "old: value-2\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "main", &[("a.yml", "new: value-3\n")]);
    repository.merge("Dave", "merge", "side", &[("a.yml", "new: value-2\n")]);
    expect(
        &repository,
        "a.yml",
        "new",
        &[
            "Dave renamed new from a.yml old (1 of 1)",
            "Bob changed old: value-1 -> value-2",
            "Alice added old: value-1",
        ],
    );
}

#[test]
fn a_file_deleted_on_one_side_and_kept_by_the_merge() {
    let repository = Repository::new("merge-deleted");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.delete("a.yml");
    repository.commit("Bob", "delete", &[]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "main", &[("a.yml", "a: 2\nb: 1\n")]);
    repository.merge("Dave", "merge", "side", &[("a.yml", "a: 3\n")]);
    // the new value is different from both sides, and b is gone as on the side of Bob
    expect(
        &repository,
        "a.yml",
        "a",
        &[
            "Dave changed a: 2 -> 3",
            "Carol changed a: 1 -> 2",
            "Bob removed a: 1",
            "Alice added a: 1",
        ],
    );
    expect(&repository, "a.yml", "b", &["Bob removed b: 1", "Alice added b: 1"]);
}

#[test]
fn many_merges_one_after_another() {
    let repository = Repository::new("merge-many");
    let text = |numbers: &[usize]| {
        numbers
            .iter()
            .map(|number| format!("k{number}: 1\n"))
            .collect::<String>()
    };
    repository.commit("Alice", "first", &[("a.yml", "start: 1\n")]);
    let mut there = Vec::new();
    for number in 0..12 {
        repository.git(&["switch", "-qc", &format!("side{number}")]);
        let mut own = there.clone();
        own.push(number);
        repository.commit(
            &format!("Side{number}"),
            "add",
            &[("a.yml", &format!("start: 1\n{}", text(&own)))],
        );
        repository.git(&["switch", "-q", "main"]);
        repository.commit("Main", "other file", &[("b.txt", &number.to_string())]);
        there.push(number);
        repository.merge("Merger", "merge", &format!("side{number}"), &[]);
    }
    let report = ask(&repository, "a.yml", "");
    let mut expected: Vec<_> = (0..12)
        .rev()
        .map(|number| format!("Side{number} added k{number}: 1"))
        .collect();
    expected.push("Alice added : 1 values".into());
    assert_eq!(lines(&report), expected);
}

/// The branch never had the value, but it got the main line before it was merged.
#[test]
fn a_value_of_the_main_line_is_not_only_on_a_branch() {
    let repository = Repository::new("main-line");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "side", &[("a.yml", "a: 2\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "limit", &[("a.yml", "a: 1\nlimit: 5\n")]);
    repository.commit("Dave", "no limit", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.git(&["switch", "-q", "side"]);
    repository.merge("Erin", "main into side", "main", &[("a.yml", "a: 2\nb: 1\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.merge("Frank", "side into main", "side", &[]);
    let report = ask(&repository, "a.yml", "limit");
    assert_eq!(lines(&report), ["Dave removed limit: 5", "Carol added limit: 5"]);
    assert_eq!(report.notes, [""; 0]);
}

#[test]
fn a_merge_that_leaves_a_value_of_the_main_line_out() {
    let repository = Repository::new("left-out");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "side", &[("a.yml", "a: 2\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Carol", "limit", &[("a.yml", "a: 1\nlimit: 5\n")]);
    repository.merge("Dave", "take side", "side", &[("a.yml", "a: 2\n")]);
    repository.commit("Erin", "later", &[("a.yml", "a: 3\n")]);
    let report = ask(&repository, "a.yml", "limit");
    assert_eq!(lines(&report), ["Dave removed limit: 5", "Carol added limit: 5"]);
    assert_eq!(report.notes, [""; 0]);
    // the side says who removed it, but not that it was there again
    repository.git(&["switch", "-qc", "second"]);
    repository.commit("Frank", "second", &[("a.yml", "a: 4\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Grace", "limit again", &[("a.yml", "a: 3\nlimit: 6\n")]);
    repository.git(&["switch", "-q", "second"]);
    repository.commit("Heidi", "limit on the branch", &[("a.yml", "a: 4\nlimit: 7\n")]);
    repository.commit("Ivan", "not on the branch", &[("a.yml", "a: 4\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.merge("Judy", "take second", "second", &[("a.yml", "a: 4\n")]);
    let expected = [
        "Ivan removed limit: 7",
        "Heidi came back limit: 7",
        "Dave removed limit: 5",
        "Carol added limit: 5",
    ];
    let report = ask(&repository, "a.yml", "limit");
    assert_eq!(lines(&report), expected);
    let merge = repository.newest();
    let note = format!("the main line had it until the merge {merge}, which did not take it over");
    assert_eq!(report.notes, [note]);
}

/// On the main line both names meet in a merge, and by then most of the values are other ones.
#[test]
fn a_file_renamed_and_changed_on_a_branch_had_the_value_on_the_main_line() {
    let repository = Repository::new("renamed-on-a-branch");
    let text = |tag: &str| {
        let keys = ["image", "host", "mail", "zone", "team"].map(|key| format!("{key}: {key}-{tag}\n"));
        format!("{}user: shop\n", keys.concat())
    };
    let with_limit = format!("{}limit: 5\n", text("1"));
    repository.commit("Alice", "first", &[("old.yml", &with_limit)]);
    repository.commit("Bob", "no limit", &[("old.yml", &text("1"))]);
    repository.git(&["switch", "-qc", "side"]);
    repository.delete("old.yml");
    repository.commit("Carol", "other name", &[("new.yml", &text("1"))]);
    repository.commit("Dave", "other values", &[("new.yml", &text("2"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Erin", "something else", &[("x", "x")]);
    repository.merge("Frank", "merge", "side", &[]);
    let report = ask(&repository, "new.yml", "limit");
    assert_eq!(lines(&report), ["Bob removed limit: 5", "Alice added limit: 5"]);
    assert_eq!(report.notes, [""; 0]);
    // the side removes it under the new name, the main line has it under the old one until the merge
    let removed_later = Repository::new("removed-after-the-rename");
    removed_later.commit("Alice", "first", &[("old.yml", &with_limit)]);
    removed_later.git(&["switch", "-qc", "side"]);
    removed_later.delete("old.yml");
    removed_later.commit("Carol", "other name", &[("new.yml", &with_limit)]);
    removed_later.commit("Dave", "no limit, other values", &[("new.yml", &text("2"))]);
    removed_later.git(&["switch", "-q", "main"]);
    removed_later.commit("Erin", "something else", &[("x", "x")]);
    removed_later.merge("Frank", "merge", "side", &[]);
    let report = ask(&removed_later, "new.yml", "limit");
    let expected = [
        "Dave removed limit: 5",
        "Carol renamed  from old.yml (7 of 7)",
        "Alice added limit: 5",
    ];
    assert_eq!(lines(&report), expected);
    assert_eq!(report.notes, [""; 0]);
    // a value that is only on the branch is still called so, also under the older name
    repository.git(&["switch", "-qc", "second", "main~1"]);
    repository.commit("Grace", "only here", &[("old.yml", &format!("{}only: 1\n", text("1")))]);
    repository.commit("Heidi", "not any more", &[("old.yml", &text("1"))]);
    repository.delete("old.yml");
    repository.commit("Ivan", "other name", &[("third.yml", &text("1"))]);
    repository.commit("Judy", "other values", &[("third.yml", &text("3"))]);
    repository.git(&["switch", "-q", "main"]);
    repository.merge("Karl", "merge", "second", &[]);
    let report = ask(&repository, "third.yml", "only");
    assert_eq!(lines(&report), ["Heidi removed only: 1", "Grace added only: 1"]);
    let note = "this was only on a branch, and it was gone before the branch was merged";
    assert_eq!(report.notes, [note]);
}

/// The same file name was there before, so git lists commits behind the one that gave the file this name again.
#[test]
fn a_value_on_a_branch_before_the_file_was_renamed_there_and_back() {
    let repository = Repository::new("there-and-back");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    repository.delete("a.yml");
    repository.commit("Bob", "other name", &[("b.yml", COMPOSE)]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Carol", "limit", &[("b.yml", &format!("{COMPOSE}limit: 5\n"))]);
    repository.git(&["switch", "-q", "main"]);
    let main = COMPOSE.replace("1.27", "1.28");
    repository.commit("Dave", "main", &[("b.yml", &main)]);
    repository.merge("Erin", "no limit", "side", &[("b.yml", &main)]);
    let merge = repository.newest();
    repository.delete("b.yml");
    repository.commit("Frank", "the first name", &[("a.yml", &main)]);
    let report = ask(&repository, "a.yml", "limit");
    assert_eq!(lines(&report), ["Carol added limit: 5"]);
    let note = format!("this was only on a branch, and the merge {merge} did not take it over");
    assert_eq!(report.notes, [note]);
    // and one that was on the main line under the older name
    let expected = ["Dave changed services.web.image: nginx:1.27 -> nginx:1.28"];
    let found = lines(&ask(&repository, "a.yml", "services.web.image"));
    assert!(found.contains(&expected[0].to_string()), "{found:?}");
}

/// An older answer is true, but not the whole story: the value was there once more.
#[test]
fn a_value_that_was_there_again_before_a_merge() {
    let repository = Repository::new("there-again");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nlimit: 3\n")]);
    repository.commit("Bob", "no limit", &[("a.yml", "a: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Carol", "side", &[("a.yml", "a: 2\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.commit("Dave", "limit again", &[("a.yml", "a: 1\nlimit: 5\n")]);
    repository.merge("Erin", "take side", "side", &[("a.yml", "a: 2\n")]);
    let merge = repository.newest();
    let report = ask(&repository, "a.yml", "limit");
    assert_eq!(lines(&report), ["Bob removed limit: 3", "Alice added limit: 3"]);
    let note = format!("the main line had it until the merge {merge}, which did not take it over");
    assert_eq!(report.notes, [note]);
}

/// One line of the history deleted the file, another one changed it once more, and the merge keeps it away.
#[test]
fn a_value_of_a_deleted_file_is_found_on_every_side() {
    let repository = Repository::new("deleted-elsewhere");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n"), ("o.yml", "o: 1\n")]);
    repository.git(&["switch", "-qc", "side"]);
    repository.commit("Bob", "new value", &[("a.yml", "a: 1\nnew: on\n")]);
    repository.git(&["switch", "-q", "main"]);
    repository.delete("a.yml");
    repository.commit("Carol", "away", &[]);
    let merge_away = |author: &str, branch: &str| {
        repository.try_git(&[
            "-c",
            "user.name=x",
            "-c",
            "user.email=x",
            "merge",
            "-q",
            "--no-commit",
            branch,
        ]);
        repository.delete("a.yml");
        repository.commit(author, "merge", &[]);
    };
    // the side takes over that the file is gone
    repository.git(&["switch", "-q", "side"]);
    merge_away("Dave", "main");
    let report = ask(&repository, "a.yml", "new");
    assert_eq!(lines(&report), ["Dave removed new: on", "Bob added new: on"]);
    assert!(report.is_single && report.notes.is_empty(), "{report:?}");
    expect(&repository, "a.yml", "a", &["Carol removed a: 1", "Alice added a: 1"]);
    // seen from the line that deleted the file the value was only on a branch
    repository.git(&["switch", "-q", "main"]);
    repository.git(&["branch", "-qf", "side", "side~1"]);
    merge_away("Erin", "side");
    let report = ask(&repository, "a.yml", "new");
    assert_eq!(lines(&report), ["Bob added new: on"]);
    let merge = repository.newest();
    let note = format!("this was only on a branch, and the merge {merge} did not take it over");
    assert_eq!(report.notes, [note]);
    expect(&repository, "a.yml", "a", &["Carol removed a: 1", "Alice added a: 1"]);
    // a value that never was there is not only an answer about the file
    let problem = history(&request(&repository, "a.yml", "b.c")).unwrap_err();
    assert_eq!(problem.message, "the file is deleted, and no version of it has b.c");
    assert_eq!(problem.hint, "the last version had a");
    let problem = history(&request(&repository, "a.yml", "x.a")).unwrap_err();
    assert_eq!(problem.hint, "the last version had a", "{problem}");
}

/// Git names only one side of such a merge.
#[test]
fn a_merge_that_takes_only_a_part_of_a_branch() {
    let repository = Repository::new("partly-taken");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    repository.git(&["switch", "-qc", "side"]);
    let front = COMPOSE.replace("web:", "front:").replace("postgres:16", "postgres:17");
    repository.commit("Bob", "other name", &[("a.yml", &format!("{front}limit: 5\n"))]);
    repository.git(&["switch", "-q", "main"]);
    let taken = COMPOSE.replace("postgres:16", "postgres:17");
    repository.merge("Carol", "only postgres", "side", &[("a.yml", &taken)]);
    let merge = repository.newest();
    repository.commit("Dave", "later", &[("a.yml", &taken.replace("1.27", "1.28"))]);
    let note = format!("this was only on a branch, and the merge {merge} did not take it over");
    for (path, expected) in [
        ("limit", &["Bob added limit: 5"][..]),
        (
            "services.front.image",
            &[
                "Bob renamed services.front from a.yml services.web (3 of 3)",
                "Alice added services.web.image: nginx:1.27",
            ],
        ),
    ] {
        let report = ask(&repository, "a.yml", path);
        assert_eq!(lines(&report), expected, "{path}");
        assert_eq!(report.notes, [note.as_str()], "{path}");
    }
    // the merge itself can remove what both sides have
    repository.git(&["switch", "-qc", "second"]);
    repository.commit("Erin", "second", &[("a.yml", &COMPOSE.replace("1.27", "1.29"))]);
    repository.git(&["switch", "-q", "main"]);
    let without = COMPOSE.replace("1.27", "1.29").replace("    restart: always\n", "");
    repository.merge("Frank", "no restart", "second", &[("a.yml", &without)]);
    let expected = [
        "Frank removed services.web.restart: always",
        "Alice added services.web.restart: always",
    ];
    expect(&repository, "a.yml", "services.web.restart", &expected);
}

const ONE_FILE: &str =
    "web:\n  image: nginx\ndb:\n  image: postgres\n  cpu: 2\n  memory: 4\n  host: db\n  port: 5432\n";

const OWN_FILE: &str = "image: postgres\ncpu: 2\nmemory: 4\nhost: db\nport: 5432\n";

const BACKUP: &str = "backup:\n  time: \"03:00\"\n  keep: 14\n";

/// One side gives a part its own file, the other one changes it at its old place.
#[test]
fn a_merge_brings_changes_into_a_file_that_was_split_in_the_meantime() {
    let split = |repository: &Repository| {
        repository.commit(
            "Cora",
            "split",
            &[("all.yml", "web:\n  image: nginx\n"), ("db.yml", OWN_FILE)],
        );
    };
    let change = |repository: &Repository| {
        let backup = "  backup:\n    time: \"03:00\"\n    keep: 14\n";
        let text = ONE_FILE.replace("memory: 4", "memory: 8") + backup;
        repository.commit("Bob", "backup and more memory", &[("all.yml", &text)]);
    };
    for is_split_on_main in [true, false] {
        let repository = Repository::new(&format!("split-meanwhile-{is_split_on_main}"));
        repository.commit("Alice", "first", &[("all.yml", ONE_FILE)]);
        repository.git(&["switch", "-qc", "side"]);
        if is_split_on_main {
            change(&repository)
        } else {
            split(&repository)
        }
        repository.git(&["switch", "-q", "main"]);
        if is_split_on_main {
            split(&repository)
        } else {
            change(&repository)
        }
        let db = OWN_FILE.replace("memory: 4", "memory: 8") + BACKUP;
        let files = [("all.yml", "web:\n  image: nginx\n"), ("db.yml", db.as_str())];
        repository.merge("Dora", "merge", "side", &files);
        let mut list = overview(&repository, "db.yml");
        list.sort_unstable();
        let expected = [
            "Alice added cpu: 2",
            "Alice added host: db",
            "Alice added image: postgres",
            "Alice added port: 5432",
            "Bob added backup.keep: 14",
            "Bob added backup.time: \"03:00\"",
            "Bob changed memory: 4 -> 8",
        ];
        assert_eq!(list, expected);
        expect_list_like_paths(&repository, "db.yml");
        let moved = "Cora moved  from all.yml db (5 of 5)";
        let changed = "Bob changed db.memory: 4 -> 8";
        let added = "Bob added db.backup.keep: 14";
        let first = "Alice added db.memory: 4";
        if is_split_on_main {
            expect(&repository, "db.yml", "memory", &[moved, changed, first]);
            expect(&repository, "db.yml", "backup.keep", &[moved, added]);
        } else {
            // the new name is older than the value, so the merge brought it into the new file
            let merge = "Dora moved backup from all.yml db.backup (2 of 2)";
            expect(&repository, "db.yml", "memory", &[changed, moved, first]);
            expect(&repository, "db.yml", "backup.keep", &[merge, added]);
        }
        let whole = lines(&ask(&repository, "db.yml", ""));
        assert_eq!(
            whole.iter().filter(|line| line.contains("db.memory")).count(),
            1,
            "{whole:?}"
        );
    }
}

/// Too few values are still at the same place, but the branch changed exactly this one to exactly this text.
#[test]
fn a_merge_has_a_value_from_a_file_that_got_another_name_and_other_keys() {
    let repository = Repository::new("renamed-and-changed");
    let parts = |one: &str, two: &str| {
        let part = |name: &str| format!("{name}:\n  host: {name}-host\n  user: {name}-user\n  mail: {name}-mail\n");
        part("a") + &part("b").replace("b:", &format!("{one}:")) + &part("c").replace("c:", &format!("{two}:"))
    };
    let old = format!("image: shop-1\n{}", parts("b", "c"));
    repository.commit("Alice", "first", &[("old.yml", &old)]);
    repository.git(&["switch", "-qc", "side"]);
    let changed = old.replace("shop-1", "shop-2") + "queue: fast-one\n";
    repository.commit("Bob", "new image", &[("old.yml", &changed)]);
    repository.git(&["switch", "-q", "main"]);
    repository.delete("old.yml");
    repository.commit(
        "Cora",
        "other names",
        &[("new.yml", &format!("image: shop-1\n{}", parts("x", "y")))],
    );
    let more = format!(
        "image: shop-1\n{}d: {{one: first, two: second, three: third}}\n",
        parts("x", "y")
    );
    repository.commit("Cora", "more", &[("new.yml", &more)]);
    repository.delete("old.yml");
    let merge = more.replace("shop-1", "shop-2") + "queue: fast-one\n";
    repository.merge("Dora", "merge", "side", &[("new.yml", &merge)]);
    let list = overview(&repository, "new.yml");
    let bob: Vec<_> = list.iter().filter(|line| line.starts_with("Bob")).collect();
    assert_eq!(
        bob,
        ["Bob changed image: shop-1 -> shop-2", "Bob added queue: fast-one"]
    );
    assert!(list.iter().all(|line| !line.starts_with("Dora")), "{list:?}");
    expect_list_like_paths(&repository, "new.yml");
    // a third value on both sides is nobody's but the one of the merge
    repository.git(&["switch", "-qc", "second", "main~1"]);
    repository.delete("old.yml");
    repository.commit("Erin", "own value", &[("new.yml", &more.replace("shop-1", "shop-3"))]);
    repository.merge(
        "Frank",
        "merge",
        "side",
        &[("new.yml", &more.replace("shop-1", "shop-4"))],
    );
    let image = lines(&ask(&repository, "new.yml", "image"));
    assert_eq!(
        image[..2],
        [
            "Frank changed image: shop-3 -> shop-4",
            "Erin changed image: shop-1 -> shop-3"
        ]
    );
}
