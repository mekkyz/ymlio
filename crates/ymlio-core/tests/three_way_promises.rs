//! The promise of a merge: the result is the base plus exactly the changes of both sides, or a conflict.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a test may stop")]

use ymlio_core::compare::What;
use ymlio_core::three_way::{Labels, Merged, Origin, Side, merge};

fn text(merged: &Merged) -> String {
    merged.text(&Labels::default())
}

fn notes(merged: &Merged) -> Vec<String> {
    merged.notes.iter().map(|note| note.message.clone()).collect()
}

/// The merge in both directions.
fn both_ways(base: &str, ours: &str, theirs: &str) -> [Merged; 2] {
    [merge(base, ours, theirs), merge(base, theirs, ours)]
}

fn has_conflict(base: &str, ours: &str, theirs: &str) {
    for merged in both_ways(base, ours, theirs) {
        assert!(merged.has_conflicts(), "no conflict:\n{}", text(&merged));
        assert!(merged.conflicts() > 0, "no marks:\n{}", text(&merged));
    }
}

/// The same result in both directions, with a note or without one.
fn is_clean(base: &str, ours: &str, theirs: &str, expected: &str, has_note: bool) {
    for merged in both_ways(base, ours, theirs) {
        assert!(!merged.has_conflicts(), "a conflict:\n{}", text(&merged));
        assert_eq!(text(&merged), expected);
        assert_eq!(!merged.notes.is_empty(), has_note, "{:?}", merged.notes);
    }
}

/// The list as lines, such as `ours b: 1 -> 2`.
fn list(merged: &Merged) -> Vec<String> {
    let value = |what: &What| match what {
        What::Changed { old, new } => format!("{} -> {}", old.text, new.text),
        What::Added(new) => new.text.clone(),
        What::Removed(_) => "removed".into(),
        What::Moved { to, .. } => format!("moved to {to}"),
    };
    let line = |change: &ymlio_core::three_way::MergedChange| {
        let origin = match change.origin {
            Origin::One(Side::Ours) => "ours",
            Origin::One(Side::Theirs) => "theirs",
            Origin::Both => "both",
            Origin::Together => "together",
            Origin::Undecided => "undecided",
        };
        format!("{origin} {}: {}", change.path, value(&change.what))
    };
    merged.changes().unwrap().list.iter().map(line).collect()
}

// ---- aliases and merge keys

#[test]
fn a_value_that_all_three_have_stays_behind_aliases() {
    let map = |first: &str, second: &str| format!("base: &b\n{first}web:\n{second}");
    for (base, ours, theirs) in [
        // a copy becomes an alias, and the other side changes the original
        ("a: &x 1\nb: 1\n", "a: &x 2\nb: 1\n", "a: &x 1\nb: *x\n"),
        ("a: &x 1\nb: 1\n", "a: &x \"1\"\nb: 1\n", "a: &x 1\nb: *x\n"),
        (
            "d: &d\n  m: 2\n  k: 3\nu:\n  m: 2\n  k: 3\n",
            "d: &d\n  m: 2\n  k: 3\nu: *d\n",
            "d: &d\n  k: 3\nu:\n  m: 2\n  k: 3\n",
        ),
        (
            "d: &d\n  cpu: 1\nl:\n  - cpu: 1\n  - z\n",
            "d: &d\n  cpu: 8\nl:\n  - cpu: 1\n  - z\n",
            "d: &d\n  cpu: 1\nl:\n  - *d\n  - z\n",
        ),
        (
            "a: &x 1\nc: &y 1\nb: *x\n",
            "a: &x 1\nc: &y 2\nb: *x\n",
            "a: &x 1\nc: &y 1\nb: *y\n",
        ),
        // copied keys become a merge key, and the other side changes, removes or adds a key there
        (
            &map("  k: 1\n", "  <<: *b\n  k: 1\n"),
            &map("  k: 2\n", "  <<: *b\n  k: 1\n"),
            &map("  k: 1\n", "  <<: *b\n"),
        ),
        (
            &map("  k: 1\n  u: 1\n", "  k: 1\n  u: 1\n  z: 1\n"),
            &map("  k: 1\n", "  k: 1\n  u: 1\n  z: 1\n"),
            &map("  k: 1\n  u: 1\n", "  <<: *b\n  z: 1\n"),
        ),
        (
            &map("  k: 1\n", "  k: 1\n  z: 1\n"),
            &map("  k: 1\n  secret: 5\n", "  k: 1\n  z: 1\n"),
            &map("  k: 1\n", "  <<: *b\n  z: 1\n"),
        ),
        // a new name uncovers the same key behind the merge key, and the other side takes the merge key out
        (
            &map("  k: 1\n  m: 2\n", "  <<: *b\n  m: 2\n"),
            &map("  m: 2\n", "  m: 2\n"),
            &map("  k: 1\n  m: 2\n", "  <<: *b\n  mx: 2\n"),
        ),
        // another order of two merge keys
        (
            "a: &a\n  k: 1\nb: &b\n  k: 1\nweb:\n  <<: [*a, *b]\n",
            "a: &a\n  k: 1\nb: &b\n  k: 2\nweb:\n  <<: [*a, *b]\n",
            "a: &a\n  k: 1\nb: &b\n  k: 1\nweb:\n  <<: [*b, *a]\n",
        ),
    ] {
        has_conflict(base, ours, theirs);
    }
}

#[test]
fn what_an_alias_changes_besides_is_named_with_its_value() {
    for (base, ours, theirs, expected, words) in [
        (
            "a: &x 1\nz: 1\n",
            "a: &x 2\nz: 1\n",
            "a: &x 1\nz: 1\nc: *x\n",
            "a: &x 2\nz: 1\nc: *x\n",
            "c is 2",
        ),
        (
            "a: &x 1\nb: *x\n",
            "a: &x 2\nb: *x\n",
            "a: &x 1\nb: 1\n",
            "a: &x 2\nb: 1\n",
            "b is 1",
        ),
        (
            "base: &b\n  k: 1\nweb:\n  z: 1\n",
            "base: &b\n  k: 1\nweb:\n  <<: *b\n  z: 1\n",
            "base: &b\n  k: 1\nweb:\n  z: 1\n  k: 2\n",
            "base: &b\n  k: 1\nweb:\n  <<: *b\n  z: 1\n  k: 2\n",
            "web.k is 2",
        ),
        (
            "base: &b\n  k: 1\nweb:\n  <<: *b\n  z: 1\n",
            "base: &b\n  k: 1\nweb:\n  z: 1\n",
            "base: &b\n  k: 1\n  n: 2\nweb:\n  <<: *b\n  z: 1\n",
            "base: &b\n  k: 1\n  n: 2\nweb:\n  z: 1\n",
            "web.n is missing",
        ),
        (
            "base: &b\n  k: 1\n  m: 2\nweb:\n  <<: *b\nz: 1\n",
            "base: &b\n  k: 1\nweb:\n  <<: *b\nz: 1\n",
            "base: &b\n  k: 1\n  m: 2\nweb:\nz: 1\n",
            "base: &b\n  k: 1\nweb:\nz: 1\n",
            "web is null",
        ),
        (
            "base: &b\n  k: 1\n  m: 2\nz: 1\n",
            "base: &b\n  k: 1\n  mx: 2\nz: 1\n",
            "base: &b\n  k: 1\n  m: 2\nz: 1\ndb:\n  <<: *b\n",
            "base: &b\n  k: 1\n  mx: 2\nz: 1\ndb:\n  <<: *b\n",
            "db.m is missing",
        ),
    ] {
        is_clean(base, ours, theirs, expected, true);
        for merged in both_ways(base, ours, theirs) {
            let notes = notes(&merged);
            assert!(notes.iter().any(|note| note.contains(words)), "{notes:?}");
        }
    }
}

#[test]
fn an_alias_that_all_three_have_follows_without_a_word() {
    for (base, ours, theirs, expected) in [
        (
            "a: &x 1\nb: *x\nc: 1\n",
            "a: &x 2\nb: *x\nc: 1\n",
            "a: &x 1\nb: *x\nc: 2\n",
            "a: &x 2\nb: *x\nc: 2\n",
        ),
        (
            "a: &x\n  k: 1\nb:\n  <<: *x\n  z: 1\n",
            "a: &x\n  k: 2\nb:\n  <<: *x\n  z: 1\n",
            "a: &x\n  k: 1\n  n: 1\nb:\n  <<: *x\n  z: 2\n",
            "a: &x\n  k: 2\n  n: 1\nb:\n  <<: *x\n  z: 2\n",
        ),
        (
            "a: &x |\n  1\n  2\n  3\nl: [*x]\n",
            "a: &x |\n  0\n  2\n  3\nl: [*x]\n",
            "a: &x |\n  1\n  2\n  4\nl: [*x]\n",
            "a: &x |\n  0\n  2\n  4\nl: [*x]\n",
        ),
    ] {
        is_clean(base, ours, theirs, expected, false);
    }
}

// ---- entries that go on both sides

#[test]
fn an_entry_that_both_take_out_does_not_come_back_under_another_name() {
    for (base, ours, theirs) in [
        // both give another name
        ("a: 1\n", "b: 1\n", "c: 1\n"),
        ("a: 1 # x\nz: 1\n", "b: 1 # x\nz: 1\n", "c: 1 # x\nz: 1\n"),
        ("a:\n  k: 1\nz: 1\n", "b:\n  k: 1\nz: 1\n", "c:\n  k: 1\nz: 1\n"),
        ("a:\n  k: 1\nz: 1\n", "b:\n  l: 1\nz: 1\n", "c:\n  m: 1\nz: 1\n"),
        ("m: {a: 1, z: 1}\n", "m: {b: 1, z: 1}\n", "m: {c: 1, z: 1}\n"),
        ("- name: a\n  v: 1\n", "- name: b\n  v: 1\n", "- name: c\n  v: 1\n"),
        ("a: 1\nm: 1\n", "b: 7\nm: 1\n", "c: 9\nm: 1\n"),
        // one takes it out, the other one gives it a new name
        ("a: 1\nz: 1\n", "z: 1\n", "b: 1\nz: 1\n"),
        ("z: 1\na:\n  k: 1\n", "z: 1\n", "z: 1\nb:\n  k: 1\n"),
        ("a: 1\nb: 1\n", "b: 1\n", "n:\n  a: 1\nb: 1\n"),
        (
            "m:\n  x: 1\n  a: 1\n  z: 1\n",
            "m:\n  x: 1\n  z: 1\n",
            "m:\n  x: 1\n  b: 1\n  z: 1\n",
        ),
        // both took out two, and one put only one of them back
        ("a: 1\nb: 1\nz: 1\n", "n: 1\nz: 1\n", "n: 1\nm: 1\nz: 1\n"),
        // one takes it out, the other one puts it into a document of its own
        ("a: 1\nb: 1\nc: 1\n", "b: 5\nc: 1\n", "a: 2\n---\nb: 1\nc: 1\n"),
        ("a: 1\nb: 1\nc: 1\n", "b: 1\nc: 1\n", "a: 1\n---\nb: 1\nc: 1\n"),
    ] {
        has_conflict(base, ours, theirs);
    }
    assert_eq!(
        text(&merge("a: 1\nz: 1\n", "b: 1\nz: 1\n", "c: 1\nz: 1\n")),
        "<<<<<<< ours\nb: 1\n=======\nc: 1\n>>>>>>> theirs\nz: 1\n"
    );
    assert_eq!(
        text(&merge("x: 1\na: 1\nz: 1\n", "x: 1\nz: 1\n", "x: 2\nb: 1\nz: 1\n")),
        "x: 2\n<<<<<<< ours\n=======\nb: 1\n>>>>>>> theirs\nz: 1\n"
    );
}

#[test]
fn new_entries_at_other_places_or_with_the_same_name_stay_clean() {
    for (base, ours, theirs, expected) in [
        (
            "a: 1\nm: 1\nz: 1\n",
            "m: 1\nz: 1\nb: 7\n",
            "m: 1\nz: 1\n",
            "m: 1\nz: 1\nb: 7\n",
        ),
        (
            "a: 1\nm: 1\nz: 1\n",
            "m: 1\nz: 1\nb: 7\n",
            "m: 1\nc: 9\nz: 1\n",
            "m: 1\nc: 9\nz: 1\nb: 7\n",
        ),
        ("a: 1\nz: 1\n", "b: 1\nz: 1\n", "b: 1\nz: 2\n", "b: 1\nz: 2\n"),
        (
            "a: 1\nz: 1\n",
            "b: 1\nz: 1\n",
            "b: 1\nc: 1\nz: 1\n",
            "b: 1\nc: 1\nz: 1\n",
        ),
        ("a: 1\nm: 1\nz: 1\n", "m: 1\nz: 1\n", "m: 1\nz: 2\n", "m: 1\nz: 2\n"),
    ] {
        is_clean(base, ours, theirs, expected, false);
    }
}

/// The comment can stand above only one of the two new entries.
#[test]
fn both_can_add_an_entry_below_the_same_comment() {
    let base = "# top\na: 1\nb:\n  # in\n  c: 1\n";
    let with = |name: &str| {
        base.replace("a: 1", &format!("{name}: 1\na: 1"))
            .replace("  c: 1", &format!("  {name}: 1\n  c: 1"))
    };
    let merged = merge(base, &with("x"), &with("y"));
    assert!(!merged.has_conflicts(), "{}", text(&merged));
    assert_eq!(
        text(&merged),
        "# top\nx: 1\ny: 1\na: 1\nb:\n  # in\n  x: 1\n  y: 1\n  c: 1\n"
    );
}

#[test]
fn a_comment_stays_if_its_entry_goes() {
    is_clean(
        "a: 1\n# old text\n# b: 1\n# on c\nc: 1\n\nd: 1\n",
        "a: 1\n# old text\n# b: 1\n\nd: 1\n",
        "a: 1\n# new text\n# b: 1\n# on c\nc: 1\n\nd: 1\n",
        "a: 1\n# new text\n# b: 1\n\nd: 1\n",
        false,
    );
    // both add an entry below the same block of comments, where there was none before
    let base = "a:\n  b: 1\n  # about x\n  # x: 1\n\nz: 1\n";
    let with = |name: &str| base.replace("# x: 1\n", &format!("# x: 1\n  # on {name}\n  {name}: 1\n"));
    let merged = merge(base, &with("m"), &with("n"));
    assert!(!merged.has_conflicts(), "{}", text(&merged));
    assert_eq!(
        text(&merged),
        base.replace("# x: 1\n", "# x: 1\n  # on m\n  m: 1\n  # on n\n  n: 1\n")
    );
}

#[test]
fn a_moved_entry_with_a_new_name_goes_to_its_new_place() {
    is_clean("a: 1\nb: 2\n", "x: 1\nb: 2\n", "b: 2\na: 1\n", "b: 2\nx: 1\n", false);
    is_clean(
        "steps:\n  a: 1\nb: 2\n",
        "stages:\n  a: 1\nb: 2\n",
        "b: 2\nsteps:\n  a: 1\n",
        "b: 2\nstages:\n  a: 1\n",
        false,
    );
}

// ---- items of lists

/// Numbers that look random but are the same in every run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % limit
    }
}

fn rounds(usual: usize) -> usize {
    let rounds = std::env::var("MERGE_ROUNDS").ok();
    rounds.and_then(|rounds| rounds.parse().ok()).unwrap_or(usual)
}

fn is_there(text: &str, item: char) -> usize {
    text.lines().filter(|line| *line == format!("- {item}")).count()
}

/// Nobody can tell which one of two equal items was meant.
#[test]
fn equal_items_that_both_sides_took_away_are_a_conflict() {
    for (base, ours, theirs) in [
        ("- y: 1\n- y: 1\n", "- y: 1\n", "- z: 1\n- y: 1\n"),
        ("- a\n- a\n- b\n", "- a\n- b\n", "- a\n- c\n- b\n"),
        ("- a\n- b\n- a\n", "- a\n- c\n", "- b\n- a\n"),
    ] {
        has_conflict(base, ours, theirs);
    }
    is_clean("- a\n- a\n- b\n", "- a\n- b\n", "- a\n- a\n- c\n", "- a\n- c\n", false);
}

/// Whichever side is taken in the conflicts, the result is the complete version of this side with the clear changes of
/// the other one.
#[test]
fn no_decision_loses_an_item_that_both_files_have() {
    assert_eq!(
        text(&merge("- a\n- b\n", "- a\n- b\n- c\n", "- b\n- a\n")),
        "<<<<<<< ours\n- a\n=======\n>>>>>>> theirs\n- b\n<<<<<<< ours\n- c\n=======\n- a\n>>>>>>> theirs\n"
    );
    let mut numbers = Numbers(9);
    for _ in 0..rounds(3000) {
        let base: Vec<char> = "abcde".chars().take(2 + numbers.below(4)).collect();
        let mut new = "uvwxyz".chars();
        let mut side = || {
            let mut items = base.clone();
            for _ in 0..1 + numbers.below(3) / 2 {
                let at = numbers.below(items.len());
                match numbers.below(4) {
                    0 => items.insert(at, new.next().unwrap()),
                    1 if items.len() > 1 => {
                        let item = items.remove(at);
                        items.insert(numbers.below(items.len() + 1), item);
                    }
                    2 if items.len() > 1 => drop(items.remove(at)),
                    _ => items[at] = new.next().unwrap(),
                }
            }
            items.into_iter().map(|item| format!("- {item}\n")).collect::<String>()
        };
        let (ours, theirs) = (side(), side());
        let base: String = base.iter().map(|item| format!("- {item}\n")).collect();
        let merged = merge(&base, &ours, &theirs);
        for (side, own, other) in [(Side::Ours, &ours, &theirs), (Side::Theirs, &theirs, &ours)] {
            let found = merged.decided(side);
            for item in ('a'..='e').chain('u'..='z') {
                let [before, own, other, after] = [&base, own, other, &found].map(|text| is_there(text, item));
                let expected = if own == other || other == before {
                    own..=own
                } else {
                    own.min(other)..=own.max(other)
                };
                assert!(
                    expected.contains(&after),
                    "{item} in\n{base}--\n{ours}--\n{theirs}--\n{}",
                    text(&merged)
                );
            }
        }
    }
}

// ---- empty lines

#[test]
fn an_empty_line_beside_a_change_stays() {
    for (base, ours, theirs, expected) in [
        ("- x\n- y\n", "- x\n- z\n", "- x\n\n- y\n", "- x\n\n- z\n"),
        (
            "a:\n  - x\n  - y\n",
            "a:\n  - x\n  - z\n",
            "a:\n  - x\n\n  - y\n",
            "a:\n  - x\n\n  - z\n",
        ),
        ("a:\n  - x\n", "a:\n  - z\n", "a:\n\n  - x\n", "a:\n\n  - z\n"),
        ("- x\n\n- y\n", "- x\n\n- z\n", "- x\n- y\n", "- x\n- z\n"),
        (
            "a: 1\nb: 2\n",
            "a: 1\nn: 3\nb: 2\n",
            "a: 1\n\nb: 2\n",
            "a: 1\n\nn: 3\nb: 2\n",
        ),
        (
            "a: 1\nb: 2\n",
            "a: 1\n\nb: 2\n",
            "a: 1\n# c\nb: 2\n",
            "a: 1\n\n# c\nb: 2\n",
        ),
        ("- x\n", "- x\n- y\n", "- x\n\n", "- x\n- y\n\n"),
        ("b: 1\nc: 2\n", "b: 1\nc: 3\n", "b: 1\n\nc: 2\n", "b: 1\n\nc: 3\n"),
        (
            "t: |+\n  x\na: 1\n",
            "t: |+\n  x\n\na: 1\n",
            "t: |+\n  x\na: 2\n",
            "t: |+\n  x\n\na: 2\n",
        ),
    ] {
        is_clean(base, ours, theirs, expected, false);
    }
}

/// Each change of the empty lines is in the result, or there is a note.
#[test]
fn no_empty_line_goes_without_a_word() {
    let mut numbers = Numbers(21);
    let is_empty = |text: &str| text.lines().filter(|line| line.is_empty()).count();
    for _ in 0..rounds(3000) {
        let is_list = numbers.below(2) == 0;
        let line = |number: usize| {
            if is_list {
                format!("- v{number}\n")
            } else {
                format!("k{number}: 1\n")
            }
        };
        let mut base: Vec<String> = Vec::new();
        for number in 0..2 + numbers.below(3) {
            base.push(line(number));
            if numbers.below(4) == 0 {
                base.push("\n".into());
            }
        }
        let mut side = |start: usize| {
            let mut lines = base.clone();
            for number in 0..1 + numbers.below(2) {
                let at = numbers.below(lines.len());
                match numbers.below(5) {
                    0 | 1 => lines.insert(at, "\n".into()),
                    2 => lines.insert(at, line(start + number)),
                    3 if lines.len() > 1 => drop(lines.remove(at)),
                    _ if lines[at] != "\n" => lines[at] = line(start + number),
                    _ => {}
                }
            }
            lines.concat()
        };
        let (ours, theirs) = (side(10), side(20));
        let base = base.concat();
        let merged = merge(&base, &ours, &theirs);
        if merged.has_conflicts() || !merged.notes.is_empty() {
            continue;
        }
        let [before, one, two, after] = [&base, &ours, &theirs, &text(&merged)].map(|text| is_empty(text));
        let is_right = if one >= before && two >= before {
            (one.max(two)..=one + two - before).contains(&after)
        } else if one <= before && two <= before {
            (one + two).saturating_sub(before) <= after && after <= one.min(two)
        } else {
            after == one + two - before
        };
        assert!(is_right, "{base:?} {ours:?} {theirs:?} {:?}", text(&merged));
    }
}

// ---- new names

#[test]
fn a_new_name_on_one_side_takes_the_change_inside_of_the_other_one() {
    let body = "  x: 1\n  y: 1\n";
    let changed = "  x: 1\n  y: 2\n";
    let documents = |version: &str, replicas: usize| {
        format!(
            "apiVersion: {version}\nkind: Deployment\nmetadata:\n  name: web\nspec:\n  replicas: {replicas}\n---\nkind: \
             Service\nmetadata:\n  name: web\n"
        )
    };
    for (base, ours, theirs, expected) in [
        (
            format!("- name: a\n{body}"),
            format!("- name: b\n{body}"),
            format!("- name: a\n{changed}"),
            format!("- name: b\n{changed}"),
        ),
        (
            documents("v1beta1", 1),
            documents("v1", 1),
            documents("v1beta1", 3),
            documents("v1", 3),
        ),
        (
            format!("- uses: c\n{body}"),
            format!("- name: n\n  uses: c\n{body}"),
            format!("- uses: c\n{changed}"),
            format!("- name: n\n  uses: c\n{changed}"),
        ),
        (
            "a: 1\nb: 1\nc: 1\n---\nz: 1\n".into(),
            "a: 1\nb: 1\nc: 2\n---\nz: 1\n".into(),
            "name: x\na: 1\nb: 1\nc: 1\n---\nz: 1\n".into(),
            "name: x\na: 1\nb: 1\nc: 2\n---\nz: 1\n".into(),
        ),
        (
            format!("- os: l\n{body}- os: m\n"),
            format!("- os: l\n{body}  id: 1\n- os: m\n"),
            format!("# c\n- os: l\n{body}- os: m\n"),
            format!("# c\n- os: l\n{body}  id: 1\n- os: m\n"),
        ),
        (
            format!("web:\n{body}z: 1\n"),
            format!("front:\n{body}z: 1\n"),
            format!("web:\n{changed}z: 1\n"),
            format!("front:\n{changed}z: 1\n"),
        ),
    ] {
        is_clean(&base, &ours, &theirs, &expected, false);
    }
}

#[test]
fn the_same_new_name_on_both_sides_is_no_conflict() {
    for (base, ours, theirs) in [
        (
            "- name: a\n  v: 1\n",
            "- name: b\n  v: 1\n",
            "- name: b\n  v: 1\n  w: 1\n",
        ),
        ("- name: a\n", "- name: b\n", "- name: b\n  w: 1\n"),
        ("- os: a\n  v: 1\n", "- os: b\n  v: 1\n", "- os: b\n  v: 1\n  w: 1\n"),
        ("a:\n  v: 1\nz: 1\n", "b:\n  v: 1\nz: 1\n", "b:\n  v: 1\n  w: 1\nz: 1\n"),
        (
            "k: 1\nv: 1\n---\na: 1\n",
            "k: 2\nv: 1\n---\na: 1\n",
            "k: 2\nv: 1\nw: 1\n---\na: 1\n",
        ),
    ] {
        is_clean(base, ours, theirs, theirs, false);
    }
}

/// Two items that swapped their names, or a new item with little in common with the one that went, are no pair.
#[test]
fn a_name_is_only_followed_if_the_place_leaves_no_doubt() {
    for (base, ours, theirs) in [
        (
            "- name: a\n  v: 1\n- name: b\n  v: 2\n",
            "- name: b\n  v: 1\n- name: a\n  v: 2\n",
            "- name: a\n  v: 3\n- name: b\n  v: 2\n",
        ),
        (
            "- name: a\n  v: 1\n  w: 1\n  x: 1\n",
            "- name: b\n  v: 2\n  w: 2\n  x: 1\n",
            "- name: a\n  v: 1\n  w: 1\n  x: 5\n",
        ),
        (
            "- name: a\n  v: 1\n  w: 1\n- name: b\n  v: 1\n  w: 1\n",
            "- name: x\n  v: 1\n  w: 1\n- name: y\n  v: 1\n  w: 1\n",
            "- name: a\n  v: 1\n  w: 1\n- name: b\n  v: 1\n  w: 2\n",
        ),
        (
            "web:\n  a: 1\n  b: 1\n  c: 1\nz: 1\n",
            "front:\n  a: 2\n  b: 2\n  d: 1\nz: 1\n",
            "web:\n  a: 1\n  b: 1\n  c: 5\nz: 1\n",
        ),
        ("a: 1\nz: 1\n", "b: 2\nz: 1\n", "a: 3\nz: 1\n"),
        // the same values, but one level deeper
        (
            "jobs:\n  - job: a\n    run: 1\n  - job: b\n    run: 2\nz: 1\n",
            "stages:\n  - jobs:\n      - job: a\n        run: 1\n      - job: b\n        run: 2\nz: 1\n",
            "jobs:\n  - job: a\n    run: 1\n  - job: b\n    run: 3\nz: 1\n",
        ),
    ] {
        has_conflict(base, ours, theirs);
    }
}

/// A block that one side moved under another key is a conflict only there, and not in the whole file.
#[test]
fn a_moved_block_is_a_conflict_only_where_it_was() {
    let base = "pages:\n  - a: 1\n  - b: 1\n  - c: 1\nx: 1\nend:\n  - e: 1\n";
    let ours = "end:\n  - e: 1\nx: 1\nnav:\n  - a: 2\n  - b: 1\n  - c: 1\n";
    let theirs = base
        .replace("  - c: 1\n", "  - c: 1\n  - d: 1\n")
        .replace("x: 1", "x: 2");
    let merged = merge(base, ours, &theirs);
    assert!(merged.has_conflicts());
    assert!(merged.decided(Side::Ours).contains("x: 2\n"), "{}", text(&merged));
    assert!(
        !notes(&merged).iter().any(|note| note.contains("every difference")),
        "{:?}",
        merged.notes
    );
}

// ---- both directions

#[test]
fn it_does_not_matter_which_file_is_called_ours() {
    for (base, ours, theirs, expected) in [
        (
            "v:\n  d: 1\n",
            "w:\n  d: 1\n",
            "n: x\nv:\n  d: 1\n",
            "n: x\nw:\n  d: 1\n",
        ),
        ("v: 1\n", "w: 2\n", "n: x\nv: 1\n", "n: x\nw: 2\n"),
        ("v: 1\n", "w: 2\n", "v: 1\nn: x\n", "w: 2\nn: x\n"),
        (
            "- a: 1\n  k: 1\n",
            "- k: 1\n",
            "- b: 1\n  a: 1\n  k: 1\n",
            "- b: 1\n  k: 1\n",
        ),
    ] {
        is_clean(base, ours, theirs, expected, false);
    }
    // both added the same key, one before and one behind its neighbour
    for (ours, theirs) in [("q: 5\nf: 1\n", "f: 1\nq: 5\n"), ("f: 1\nq: 5\n", "q: 5\nf: 1\n")] {
        let merged = merge("f: 1\n", ours, theirs);
        assert!(!merged.has_conflicts(), "{}", text(&merged));
        assert_eq!(text(&merged), ours);
    }
    // theirs sorted the file, and both changed the same item
    is_clean(
        "on: 1\nl:\n  - name: a\n    x: 1\n    y: 1\n",
        "on: 1\nl:\n  - name: a\n    x: 2\n    y: 1\n",
        "l:\n  - name: a\n    x: 1\n    y: 2\non: 1\n",
        "l:\n  - name: a\n    x: 2\n    y: 2\non: 1\n",
        false,
    );
    let mut numbers = Numbers(33);
    for _ in 0..rounds(3000) {
        let form = numbers.below(3);
        let names: Vec<char> = "abcde".chars().take(1 + numbers.below(3)).collect();
        let mut new = "uvwxyz".chars();
        let mut side = || {
            let mut keys = names.clone();
            for _ in 0..1 + numbers.below(3) / 2 {
                let at = numbers.below(keys.len());
                match numbers.below(3) {
                    0 => keys.insert(at, new.next().unwrap()),
                    1 if keys.len() > 1 => drop(keys.remove(at)),
                    _ => keys[at] = new.next().unwrap(),
                }
            }
            (keys, numbers.below(3) == 0)
        };
        let write = |(keys, has_more): (Vec<char>, bool)| -> String {
            let lines = keys.iter().enumerate().map(|(place, key)| match form {
                0 if place == 0 => format!("- {key}: 1\n"),
                0 => format!("  {key}: 1\n"),
                1 => format!("m{key}: 1\n"),
                _ if has_more => format!("{key}:\n  - more\n  - d\n"),
                _ => format!("{key}:\n  - d\n"),
            });
            lines
                .chain([if form == 0 { "- z\n".into() } else { "v: 1\n".into() }])
                .collect()
        };
        let (ours, theirs) = (write(side()), write(side()));
        let base = write((names, false));
        let [one, two] = both_ways(&base, &ours, &theirs);
        assert_eq!(
            one.has_conflicts(),
            two.has_conflicts(),
            "{base}--\n{ours}--\n{theirs}== {:?}\n{}== {:?}\n{}",
            one.notes,
            text(&one),
            two.notes,
            text(&two)
        );
    }
}

// ---- the ends of lines and files

#[test]
fn a_text_without_a_line_break_takes_the_line_ends_of_the_others() {
    for (base, ours, theirs, expected) in [
        ("a: 1\r\n", "a: 1\r\n---\r\nb: 2\r\n", "a: 1", "a: 1\r\n---\r\nb: 2"),
        ("a: 1\r\n", "a: 1\r\nb: 2\r\n", "a: 1", "a: 1\r\nb: 2"),
        ("a: 1", "a: 5", "a: 1\r\nb: 1\r\n", "a: 5\r\nb: 1\r\n"),
        ("a: 1\r\n", "a: 2", "a: 1\r\nb: 1\r\n", "a: 2\r\nb: 1"),
    ] {
        is_clean(base, ours, theirs, expected, false);
    }
}

#[test]
fn a_line_break_at_the_end_that_belongs_to_a_text_is_named() {
    let block = "a: 1\nt: |\n  x\n";
    is_clean("a: 1\n", "a: 1", block, block, true);
    let block = "a: 1\nt: |\n  x";
    is_clean("a: 1", "a: 1\n", block, block, true);
    is_clean("a: 1\n", "a: 1", "a: 1\nt: x\n", "a: 1\nt: x", false);
}

// ---- the list

#[test]
fn the_list_is_made_from_the_result() {
    for (base, ours, theirs, expected) in [
        (
            "a: &x 1\nb: *x\n",
            "a: &x 2\nb: *x\n",
            "a: &x 1\nb: 1\n",
            vec!["theirs b: 2 -> 1", "ours a: 1 -> 2"],
        ),
        (
            "base: &b\n  k: 1\nweb:\n  z: 1\n",
            "base: &b\n  k: 1\nweb:\n  <<: *b\n  z: 1\n",
            "base: &b\n  k: 1\nweb:\n  z: 1\n  k: 2\n",
            vec!["theirs web.k: 1 -> 2"],
        ),
        (
            "a: &x 1\nz: 1\n",
            "a: &x 2\nz: 1\n",
            "a: &x 1\nz: 1\nc: *x\n",
            vec!["theirs c: 2", "ours a: 1 -> 2", "ours c: 1 -> 2"],
        ),
        (
            "a: 1\nb: 1\nc: 1\n",
            "a: 2\nb: 2\nc: 1\n",
            "a: 1\nb: 2\n",
            vec!["theirs c: removed", "ours a: 1 -> 2", "both b: 1 -> 2"],
        ),
        (
            "l: [x, y]\nm:\n  - x\n  - y\n  - z\n",
            "l: [x, y]\nm:\n  - x\n  - n\n  - y\n  - z\n",
            "l: [x, y]\nm:\n  - x\n  - y\n  - m\n  - z\n",
            vec!["theirs m[3]: m", "ours m[1]: n"],
        ),
    ] {
        assert_eq!(list(&merge(base, ours, theirs)), expected);
    }
}

#[test]
fn an_undecided_place_shows_what_each_side_has() {
    for (base, ours, theirs, expected) in [
        (
            "a: {}\n",
            "a:\n  x: 1\n",
            "a:\n  y: 1\n",
            vec!["undecided a.x: removed", "undecided a.y: 1"],
        ),
        ("a: 1\n", "a: 2\n", "a: 3\n", vec!["undecided a: 2 -> 3"]),
        ("a: 1\nb: 1\n", "a: 2\nb: 1\n", "b: 1\n", vec!["undecided a: removed"]),
        (
            "a:\n  b: 1\n  c: 1\n",
            "z: 1\n",
            "a:\n  b: 2\n  c: 1\n",
            vec!["undecided z: removed", "undecided a: {b: 2, c: 1}"],
        ),
    ] {
        assert_eq!(list(&merge(base, ours, theirs)), expected);
    }
}

#[test]
fn the_reason_of_a_conflict_names_the_value_behind_the_alias() {
    let merged = merge(
        "base: &b\n  k: 1\nweb:\n  k: 1\nz: 1\n",
        "base: &b\n  k: 2\nweb:\n  k: 1\nz: 1\n",
        "base: &b\n  k: 1\nweb: *b\nz: 1\n",
    );
    let reason = "because of an alias, web.k would be 2, but it is 1 in all three files";
    assert!(
        notes(&merged).iter().any(|note| note.contains(reason)),
        "{:?}",
        merged.notes
    );
}

#[test]
fn an_indentation_that_is_not_taken_is_named() {
    let with = |spaces: usize, value: &str| {
        let space = " ".repeat(spaces);
        format!("a:\n{space}b:\n{space}{space}c: {value}\nd: 1\n")
    };
    for (ours, theirs) in [(with(4, "1"), with(3, "2")), (with(3, "2"), with(4, "1"))] {
        let merged = merge(&with(2, "1"), &ours, &theirs);
        assert_eq!(text(&merged), ours.replace("c: 1", "c: 2"));
        let notes = notes(&merged);
        assert!(
            notes.len() == 1 && notes[0].starts_with("theirs changed the indentation here"),
            "{notes:?}"
        );
    }
    let text =
        |spaces: usize, line: &str| format!("t: |\n{}{line}\n{}x\nd: 1\n", " ".repeat(spaces), " ".repeat(spaces));
    let merged = merge(&text(2, "1"), &text(4, "1"), &text(3, "2"));
    assert_eq!(merged.decided(Side::Ours), text(4, "2"));
    assert!(
        notes(&merged).iter().any(|note| note.contains("indentation")),
        "{:?}",
        merged.notes
    );
    // one side changed it, and nothing is lost
    is_clean(&with(2, "1"), &with(4, "1"), &with(2, "2"), &with(4, "2"), false);
}

/// Between the marks, a person sees it anyway.
#[test]
fn an_alias_in_a_conflict_needs_no_note() {
    let base = "l:\n  - os: mac\n    arch: arm\nz: 1\n";
    let ours = "l:\n  - os: []\n    arch: arm\nz: 1\n";
    let theirs = "l:\n  - os: &x mac\n    id: *x\n    arch: arm\nz: 1\n";
    for merged in both_ways(base, ours, theirs) {
        assert!(merged.has_conflicts());
        assert!(
            !notes(&merged).iter().any(|note| note.contains("alias")),
            "{:?}",
            merged.notes
        );
    }
    let merged = merge("a: &x {k: 1}\n", "a: &x {k: 1}\nb: *x\n", "a: &x {k: null}\n");
    let expected = "because of an alias, b.k is null here, while it is 1 in ours and missing in theirs";
    assert_eq!(notes(&merged), [expected]);
}
