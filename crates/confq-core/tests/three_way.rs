//! Merging two changed versions of a file, and the proof of the result.
#![cfg(feature = "second-opinion")]
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test may panic"
)]

#[expect(dead_code, reason = "the other half is for texts with one answer")]
mod examples_file;
mod held;
#[path = "examples_file/merges.rs"]
mod merges;
#[path = "held/merging.rs"]
mod merging;

use confq_core::Json;
use confq_core::three_way::{Finding, Side, judge, judge_as, merge, merge_as, merge_with, open_places, prove};
use merges::Answer;
use merging::{Known, known_changes};

/// Why a result is not proved, empty if it is.
fn doubt(base: &str, ours: &str, theirs: &str, result: &str) -> String {
    prove(base, ours, theirs, result).map_or_else(|problem| problem.message, |_| String::new())
}

#[track_caller]
fn merged(base: &str, ours: &str, theirs: &str) -> String {
    merge(base, ours, theirs).unwrap().text
}

#[test]
fn changes_of_neighbours_are_both_taken() {
    for (base, ours, theirs, result) in [
        ("a: 1\nb: 1\n", "a: 2\nb: 1\n", "a: 1\nb: 2\n", "a: 2\nb: 2\n"),
        ("a: 1\n", "a: 1\nb: 1\n", "a: 1\nc: 1\n", "a: 1\nb: 1\nc: 1\n"),
        ("a: 1\r\nb: 1\r\n", "a: 1\r\n", "a: 2\r\nb: 1\r\n", "a: 2\r\n"),
        (
            "\u{FEFF}a: 1\nb: 1",
            "\u{FEFF}n: 1\na: 1\nb: 1",
            "\u{FEFF}a: 1\nb: 2",
            "\u{FEFF}n: 1\na: 1\nb: 2",
        ),
        (
            "jobs:\n- name: a\n  run: x\n- name: b\n  run: y\n",
            "jobs:\n- name: a\n  run: z\n- name: b\n  run: y\n",
            "jobs:\n- name: a\n  run: x\n  if: q\n- name: b\n  run: y\n- name: c\n",
            "jobs:\n- name: a\n  run: z\n  if: q\n- name: b\n  run: y\n- name: c\n",
        ),
        (
            "a: 1\n---\nkind: A\nmetadata: {name: x}\n",
            "a: 2\n---\nkind: A\nmetadata: {name: x}\n",
            "a: 1\nb: 1\n---\nkind: A\nmetadata: {name: x}\n",
            "",
        ),
    ] {
        let found = merge(base, ours, theirs).map_or_else(|_| String::new(), |merged| merged.text);
        assert_eq!(found, result);
    }
}

#[test]
fn the_changes_have_a_place_and_a_side() {
    let base = "a: 1\nold: {x: 1}\nlist:\n  - name: one\n    v: 1\nsame: 1\n";
    let ours = "a: 2\nlist:\n  - name: one\n    v: 1\nsame: 2\n";
    let theirs =
        "a: 1\nold: {x: 1}\nlist:\n  - name: one\n    v: 2\n  - name: two\n    v: 1\nnew key:\n  deep: 1\nsame: 2\n";
    let changes = merge(base, ours, theirs).unwrap().changes;
    let shown: Vec<_> = changes
        .iter()
        .map(|change| (change.place.as_str(), change.by))
        .collect();
    assert_eq!(
        shown,
        [
            ("a", Side::Ours),
            ("list[name=one].v", Side::Theirs),
            ("list[name=two]", Side::Theirs),
            ("\"new key\"", Side::Theirs),
            ("same", Side::Both),
            ("old", Side::Ours),
        ]
    );
}

#[test]
fn a_change_of_a_comment_is_told_too() {
    let base = "v: 1\nw: 1\nx: 1\n\nport: 1\n";
    let ours = "v: 2\nw: 1\nx: 1\n\n# mine\n\nport: 1\n";
    let theirs = base.replace("w: 1", "w: 2");
    let changes = merge(base, ours, &theirs).unwrap().changes;
    let shown: Vec<_> = changes
        .iter()
        .map(|change| (change.place.as_str(), change.by))
        .collect();
    assert_eq!(
        shown,
        [
            ("v", Side::Ours),
            ("w", Side::Theirs),
            ("a comment above port", Side::Ours)
        ]
    );
}

#[test]
fn each_law_lets_a_right_result_pass_and_stops_a_wrong_one() {
    let two_documents = "a: 1\n---\nb: 1\n";
    for (base, ours, theirs, result, reason) in [
        // a value
        ("a: 1\nb: 1\n", "a: 2\nb: 1\n", "a: 1\nb: 2\n", "a: 2\nb: 2\n", ""),
        (
            "a: 1\nb: 1\n",
            "a: 2\nb: 1\n",
            "a: 1\nb: 2\n",
            "a: 2\nb: 1\n",
            "b would not be as either side wrote it",
        ),
        ("a: 1\n", "a: 2\n", "a: 3\n", "a: 2\n", "both sides changed a"),
        (
            "a: &x 1\nb: 1\n",
            "a: &x 2\nb: 1\n",
            "a: &x 1\nb: *x\n",
            "a: &x 2\nb: *x\n",
            "b would not be",
        ),
        (
            "a: &x 1\nb: *x\nc: 1\n",
            "a: &x 2\nb: *x\nc: 1\n",
            "a: &x 1\nb: *x\nc: 2\n",
            "a: &x 2\nb: *x\nc: 2\n",
            "",
        ),
        (
            "- name: a\n  v: 1\n",
            "- name: a\n",
            "a:\n- name: a\n",
            "a:\n- name: a\n",
            "both sides changed the file",
        ),
        // a line
        (
            "a: 1\nb: 1\n",
            "a: 1 # x\nb: 1\n",
            "a: 1\nb: 2\n",
            "a: 1 # x\nb: 2\n",
            "",
        ),
        (
            "a: 1\nb: 1\n",
            "a: 1 # x\nb: 1\n",
            "a: 1\nb: 2\n",
            "a: 1\nb: 2\n",
            "a would not be",
        ),
        // an empty line
        ("a: 1\nb: 1\n", "a: 1\n\nb: 1\n", "a: 2\nb: 1\n", "a: 2\n\nb: 1\n", ""),
        (
            "a: 1\nb: 1\n",
            "a: 1\n\nb: 1\n",
            "a: 2\nb: 1\n",
            "a: 2\nb: 1\n",
            "b would not be",
        ),
        // the order
        (
            "a: 1\nb: 1\n",
            "n: 1\na: 1\nb: 1\n",
            "a: 1\nb: 2\n",
            "n: 1\na: 1\nb: 2\n",
            "",
        ),
        (
            "a: 1\nb: 1\n",
            "n: 1\na: 1\nb: 1\n",
            "a: 1\nb: 2\n",
            "a: 1\nn: 1\nb: 2\n",
            "another order",
        ),
        (
            "- name: a\n  v: 1\n- name: b\n",
            "- name: b\n- name: a\n  v: 1\n",
            "- name: a\n  v: 2\n- name: b\n",
            "- name: b\n- name: a\n  v: 2\n",
            "another order",
        ),
        // a comment that belongs to both neighbours
        (
            "a: 1\nb: 1\nc: 1\n",
            "a: 1\n# x\n\nb: 1\nc: 1\n",
            "a: 1\nb: 1\nc: 2\n",
            "a: 1\n# x\n\nb: 1\nc: 2\n",
            "",
        ),
        (
            "a: 1\nb: 1\nc: 1\n",
            "a: 1\n# x\n\nb: 1\nc: 1\n",
            "a: 2\nb: 1\nc: 1\n",
            "a: 2\n# x\n\nb: 1\nc: 1\n",
            "both sides changed a",
        ),
        // nothing new above the comment of another entry
        (
            "a: 1\nb: 1\n",
            "a: 1\nn: 1\nb: 1\n",
            "a: 1\n# x\nb: 1\n",
            "a: 1\nn: 1\n# x\nb: 1\n",
            "above the comment of b",
        ),
        (
            "a: 1\nb: 1\n",
            "n: 1\na: 1\nb: 1\n",
            "a: 1\n# x\nb: 1\n",
            "n: 1\na: 1\n# x\nb: 1\n",
            "",
        ),
        // a new entry stays in its part of a block, below the same heading
        (
            "# x\na: 1\n",
            "# x\na: 1\n\n# y\nb: 1\n",
            "# x\na: 1\n\nn: 1\n",
            "# x\na: 1\n\nn: 1\n\n# y\nb: 1\n",
            "",
        ),
        (
            "# x\na: 1\n",
            "# x\na: 1\n\n# y\nb: 1\n",
            "# x\na: 1\n\nn: 1\n",
            "# x\na: 1\n\n# y\nb: 1\n\nn: 1\n",
            "n would be in another part",
        ),
        ("a: 1\n", "a: 1\n\nb: 1\n", "a: 1\nn: 1\n", "a: 1\nn: 1\n\nb: 1\n", ""),
        (
            "a: 1\n",
            "a: 1\n\nb: 1\n",
            "a: 1\nn: 1\n",
            "a: 1\n\nb: 1\nn: 1\n",
            "n would be in another part",
        ),
        (
            "# x\na: 1\n",
            "# y\na: 1\n",
            "# x\na: 1\nn: 1\n",
            "# y\na: 1\nn: 1\n",
            "n would be in another part",
        ),
        (
            "z: 1\n\n# x\n\na: 1\n",
            "z: 1\n\n# y\n\na: 1\n",
            "z: 1\n\n# x\n\na: 1\nn: 1\n",
            "z: 1\n\n# y\n\na: 1\nn: 1\n",
            "n would be in another part",
        ),
        // directly below z, it is no heading
        (
            "z: 1\n# x\n\na: 1\n",
            "z: 1\n# y\n\na: 1\n",
            "z: 1\n# x\n\na: 1\nn: 1\n",
            "z: 1\n# y\n\na: 1\nn: 1\n",
            "",
        ),
        // and beside the entry that it was written to
        (
            "a: 1\nz: 1\n",
            "b: 1\nz: 1\n",
            "a: 1\nz: 1\nn: 1\n",
            "b: 1\nz: 1\nn: 1\n",
            "",
        ),
        (
            "a: 1\nz: 1\n",
            "a: 1\ny: 1\n",
            "a: 1\nz: 1\nn: 1\n",
            "a: 1\ny: 1\nn: 1\n",
            "the entry beside n is replaced",
        ),
        (
            "a: 1\nz: 1\n",
            "a: 1\ny: 1\n",
            "a: 1\nz: 1\n\nn: 1\n",
            "a: 1\ny: 1\n\nn: 1\n",
            "the entry beside n is replaced",
        ),
        (
            "a: 1\nz: 1\n",
            "a: 1\ny: 1\n",
            "a: 1\nz: 1\n# x\nn: 1\n",
            "a: 1\ny: 1\n# x\nn: 1\n",
            "",
        ),
        // a new name
        ("a: 1\nz: 1\n", "b: 1\nz: 1\n", "a: 1\nz: 2\n", "b: 1\nz: 2\n", ""),
        (
            "a: 1\nz: 1\n",
            "b: 1\nz: 1\n",
            "z: 1\n",
            "b: 1\nz: 1\n",
            "both sides took a out",
        ),
        // a new place
        (
            "a:\n  x: 1\nb:\n  y: 1\nc: 1\n",
            "a:\n  y: 1\n  x: 1\nc: 1\n",
            "a:\n  x: 1\nb:\n  y: 1\nc: 1\nn: 1\n",
            "a:\n  y: 1\n  x: 1\nc: 1\nn: 1\n",
            "",
        ),
        (
            "a:\n  x: 1\nb: 1\nc: 1\n",
            "a:\n  x: 1\n  b: 1\nc: 1\n",
            "a:\n  x: 1\nb: 1\nc: 1\nn: 1\n",
            "a:\n  x: 1\n  b: 1\nc: 1\nn: 1\n",
            "one side moved b to a.b",
        ),
        // documents
        ("a: 1\n", "a: 1\n---\nb: 1\n", "a: 2\n", "a: 2\n---\nb: 1\n", ""),
        (
            two_documents,
            "a: 2\n---\nb: 1\n",
            "a: 1\n---\nb: 2\n",
            "a: 2\n---\nb: 2\n",
            "several documents",
        ),
        // what is refused before
        (
            "on: 1\n",
            "on: 1\ntrue: 1\n",
            "on: 2\n",
            "on: 2\ntrue: 1\n",
            "the key true is there twice (lines 1 and 2)",
        ),
        (
            "16: 1\n",
            "16: 1\n0x10: 1\n",
            "16: 2\n",
            "16: 2\n0x10: 1\n",
            "the key 0x10 is there twice",
        ),
        (
            "n: 1\n",
            "n: 1\n\"n\": 1\n",
            "n: 2\n",
            "n: 2\n\"n\": 1\n",
            "the key n is there twice",
        ),
        (
            "a: &x 1\n",
            "a: &x 1\nb: &x 1\n",
            "a: &x 2\n",
            "a: &x 2\nb: &x 1\n",
            "the anchor x is there twice",
        ),
        (
            "? [a]\n: 1\nb: 1\n",
            "? [a]\n: 1\nb: 2\n",
            "? [a]\n: 2\nb: 1\n",
            "? [a]\n: 2\nb: 2\n",
            "is no plain word",
        ),
        ("a: 1\n", "a: 1\r\n", "a: 2\n", "a: 2\n", "the line breaks"),
        ("a: [\n", "a: 1\n", "a: 2\n", "a: 1\n", "cannot be read"),
    ] {
        let found = doubt(base, ours, theirs, result);
        assert!(
            found.contains(reason) && found.is_empty() == reason.is_empty(),
            "{result:?}: {found:?} is not {reason:?}"
        );
        assert_eq!(
            doubt(base, theirs, ours, result).is_empty(),
            reason.is_empty(),
            "{result:?} with the sides swapped"
        );
    }
}

/// Each kind of mistake that a merge can make. The proof has to find it without knowing how the text was made.
#[test]
fn a_broken_merge_is_never_proved() {
    let base = "# head\nimage:\n  tag: 1 # why\n  pull: x\n\n# how many\nreplicas: 1\n\nold: 1\nenv:\n  - name: A\n    value: 1\n  - name: B\n    value: 1\nend: 1\n";
    let ours = "# head\nimage:\n  tag: 2 # why\n  pull: x\n\n# how many\nreplicas: 1\n\nlimit: 5\nenv:\n  - name: A\n    value: 1\n  - name: B\n    value: 1\nend: 1\n";
    let theirs = "# head\nimage:\n  tag: 1 # why\n  pull: x\n\n# how many, at least\nreplicas: 3\n\nold: 1\nenv:\n  - name: A\n    value: 7\n  - name: B\n    value: 1\n  - name: C\n    value: 1\nend: 1\n";
    let right = "# head\nimage:\n  tag: 2 # why\n  pull: x\n\n# how many, at least\nreplicas: 3\n\nlimit: 5\nenv:\n  - name: A\n    value: 7\n  - name: B\n    value: 1\n  - name: C\n    value: 1\nend: 1\n";
    assert_eq!(merged(base, ours, theirs), right);
    assert_eq!(merged(base, theirs, ours), right);
    for (mistake, from, to) in [
        ("a change of ours is lost", "tag: 2", "tag: 1"),
        ("a change of theirs is lost", "value: 7", "value: 1"),
        ("a new entry is lost", "limit: 5\n", ""),
        ("a new item is lost", "  - name: C\n    value: 1\n", ""),
        ("an entry is there twice", "limit: 5\n", "limit: 5\nlimit: 5\n"),
        (
            "an item is there twice",
            "  - name: C\n    value: 1\n",
            "  - name: C\n    value: 1\n  - name: C\n    value: 1\n",
        ),
        ("a removed entry is back", "limit: 5\n", "limit: 5\nold: 1\n"),
        ("a new entry is in another block", "limit: 5\n", "  limit: 5\n"),
        ("a new entry is at another place", "limit: 5\nenv:", "env:"),
        (
            "two entries changed places",
            "  tag: 2 # why\n  pull: x\n",
            "  pull: x\n  tag: 2 # why\n",
        ),
        (
            "two values changed places",
            "value: 7\n  - name: B\n    value: 1",
            "value: 1\n  - name: B\n    value: 7",
        ),
        (
            "two items changed places",
            "  - name: B\n    value: 1\n  - name: C\n",
            "  - name: C\n    value: 1\n  - name: B\n",
        ),
        ("a changed comment is lost", "# how many, at least", "# how many"),
        ("a comment is lost", " # why", ""),
        ("the comment above is lost", "# head\n", ""),
        (
            "a comment is there twice",
            "# how many, at least\n",
            "# how many\n# how many, at least\n",
        ),
        (
            "a comment is at another entry",
            "\n# how many, at least\nreplicas: 3\n",
            "\nreplicas: 3\n# how many, at least\n",
        ),
        ("an empty line is lost", "\n\n", "\n"),
        ("an empty line is new", "end: 1\n", "\nend: 1\n"),
        ("a value nobody wrote", "replicas: 3", "replicas: 4"),
        ("other quotes", "replicas: 3", "replicas: '3'"),
        ("a blank at the end of a line", "replicas: 3", "replicas: 3 "),
        ("the last line break is lost", "end: 1\n", "end: 1"),
    ] {
        let wrong = right.replacen(from, to, 1);
        assert!(wrong != right, "{mistake}");
        assert!(!doubt(base, ours, theirs, &wrong).is_empty(), "{mistake} is proved");
        assert!(
            !doubt(base, theirs, ours, &wrong).is_empty(),
            "{mistake} is proved with the sides swapped"
        );
    }
    for (what, text) in [("the base", base), ("ours", ours), ("theirs", theirs)] {
        assert!(
            !doubt(base, ours, theirs, text).is_empty(),
            "{what} is proved as the result"
        );
    }
}

#[test]
fn a_joined_text_that_neither_side_wrote_is_found() {
    for (base, ours, theirs, joined, found) in [
        ("a: 1\n", "a: 2\n", "a: 1\n", "a: 2\n", ""),
        (
            "a: 1\nb: 1\n",
            "n: 1\na: 1\nb: 1\n",
            "a: 1\nb: 1\nn: 2\n",
            "n: 1\na: 1\nb: 1\nn: 2\n",
            "the key n is there twice (lines 1 and 4)",
        ),
        (
            "a: 1\nb: 1\n",
            "a: &x 1\nb: 1\n",
            "a: 1\nb: &x 1\n",
            "a: &x 1\nb: &x 1\n",
            "the anchor x is there twice (lines 1 and 2)",
        ),
        (
            "a: &x 1\nb: 1\n",
            "a: &x 2\nb: 1\n",
            "a: &x 1\nb: *x\n",
            "a: &x 2\nb: *x\n",
            "b uses an anchor that the other side changed",
        ),
        (
            "- name: a\n  v: 1\n",
            "- name: n\n  v: 1\n- name: a\n  v: 1\n",
            "- name: a\n  v: 1\n- name: n\n  v: 2\n",
            "- name: n\n  v: 1\n- name: a\n  v: 1\n- name: n\n  v: 2\n",
            "[0] and [2] have the same name, which neither side wrote",
        ),
        (
            "- job:\n    name: a\n    v: 1\n    w: 1\n- job:\n    name: b\n",
            "- job:\n    name: n\n- job:\n    name: a\n    v: 2\n    w: 1\n- job:\n    name: b\n",
            "- job:\n    name: a\n    v: 2\n    w: 2\n- job:\n    name: b\n",
            "- job:\n    name: n\n- job:\n    name: a\n    v: 2\n    w: 2\n- job:\n    name: b\n",
            "",
        ),
        (
            "- job:\n    name: a\n",
            "- job:\n    name: n\n- job:\n    name: a\n",
            "- job:\n    name: a\n- job:\n    name: n\n",
            "- job:\n    name: n\n- job:\n    name: a\n- job:\n    name: n\n",
            "[0] and [2] have the same name, which neither side wrote",
        ),
        (
            "a: 1\nb: 1\n",
            "a: 1\nb: 1\n",
            "a: 1\nb: 1\n",
            "a: 1\n b: 1\n",
            "the result cannot be used",
        ),
        (
            "- x\n- y\n",
            "- x\n- y\n- z\n",
            "- w\n- x\n- y\n",
            "- w\n- x\n- y\n- z\n",
            "",
        ),
        (
            "- name: a\n- name: b\n- name: c\n",
            "- name: c\n- name: a\n- name: b\n",
            "- name: c\n- name: a\n- name: b\n",
            "- name: a\n- name: c\n- name: b\n",
            "the file has another order than the two sides wrote",
        ),
        (
            "p: [1, 2]\n",
            "p: [1, 2]\n",
            "p:\n- x\n- z\n",
            "p:\n- z\n- x\n",
            "p has another order than the two sides wrote",
        ),
        (
            "v: &v 1\nl:\n- a\n- b\n",
            "v: &v 2\nl:\n- a\n- b\n",
            "v: &v 1\nl:\n- a\n- *v\n- b\n",
            "v: &v 2\nl:\n- *v\n- a\n- b\n",
            "l has other items than the two sides wrote",
        ),
        (
            "a: |\n  x one\n  y two\n",
            "a: |\n  x 1\n  y two\n",
            "a: |\n  x one\n  y 2\n",
            "a: |\n  x 1\n  y 2\n",
            "",
        ),
        (
            "a: |\n  x one\n  y two\n",
            "a: |\n  x 1\n  y two\n",
            "a: |\n  x one\n  y 2\n",
            "a: |\n  x 1\n  y two\n",
            "both sides changed a",
        ),
        (
            "- x\n- job:\n    name: a\n    v: 1\n    w: 1\n",
            "- x\n- job:\n    name: b\n    v: 2\n    w: 1\n",
            "- x\n- job:\n    name: a\n    v: 1\n    w: 2\n",
            "- x\n- job:\n    name: b\n    v: 2\n    w: 2\n",
            "[1] got another name on one side, and the other side changed something in it",
        ),
    ] {
        let mistake = match judge(base, ours, theirs, joined).unwrap() {
            Some(Finding::Mistake(mistake)) => mistake,
            other => other.map(|look| format!("{look:?}")).unwrap_or_default(),
        };
        assert!(
            mistake.contains(found) && mistake.is_empty() == found.is_empty(),
            "{joined:?}: {mistake}"
        );
    }
    // what is in such a map is unclear
    assert_eq!(
        judge("a: 1\na: 1\n", "a: 1\na: 2\n", "a: 1\na: 1\n", "a: 1\na: 2\n").unwrap(),
        Some(Finding::NotAll(
            "in the base, the key a is there twice (lines 1 and 2)".into()
        ))
    );
    assert!(
        judge(
            "a: {{ x }}\n",
            "a: {{ x }}\nb: 1\n",
            "a: {{ x }}\n",
            "a: {{ x }}\nb: 1\n"
        )
        .is_err()
    );
}

const PACKAGE: &str = r#"{
  "name": "shop",
  "scripts": {
    "build": "tsc"
  },
  "dependencies": {
    "react": "18.0.0",
    "zod": "3.1.0"
  }
}
"#;

/// The text with each of these changes.
fn with(text: &str, changes: &[(&str, &str)]) -> String {
    changes.iter().fold(text.to_string(), |text, (old, new)| {
        assert_eq!(text.matches(old).count(), 1, "{old}");
        text.replace(old, new)
    })
}

#[test]
fn json_gets_the_changes_of_both_sides_and_its_commas() {
    let settings = "// for all\n{\n  \"a\": 1, // one\n  \"b\": [\n    \"x\" /* last */\n  ]\n}\n";
    let mixed = "{\n  \"paths\": {\n    \"a\": 1,\n  },\n  \"types\": [\n    \"x\"\n  ]\n}\n";
    let with_commas = "[\n  {\n    \"name\": \"a\",\n    \"v\": 1,\n  },\n]\n";
    for (base, ours, theirs, result) in [
        (
            PACKAGE,
            &[("\"3.1.0\"", "\"3.1.0\",\n    \"zoo\": \"1.0.0\"")][..],
            &[("\"3.1.0\"", "\"3.2.0\"")][..],
            &[("\"3.1.0\"", "\"3.2.0\",\n    \"zoo\": \"1.0.0\"")][..],
        ),
        (
            PACKAGE,
            &[(",\n    \"zod\": \"3.1.0\"", "")],
            &[("18.0.0", "19.0.0")],
            &[(",\n    \"zod\": \"3.1.0\"", ""), ("18.0.0", "19.0.0")],
        ),
        (
            PACKAGE,
            &[
                ("\"tsc\"", "\"tsc\",\n    \"test\": \"jest\""),
                ("\"3.1.0\"\n  }", "\"3.1.0\"\n  },\n  \"files\": [\n    \"a\"\n  ]"),
            ],
            &[("\"tsc\"\n  }", "\"tsc -b\"\n  },\n  \"type\": \"module\"")],
            &[
                (
                    "\"tsc\"\n  }",
                    "\"tsc -b\",\n    \"test\": \"jest\"\n  },\n  \"type\": \"module\"",
                ),
                ("\"3.1.0\"\n  }", "\"3.1.0\"\n  },\n  \"files\": [\n    \"a\"\n  ]"),
            ],
        ),
        (
            settings,
            &[("1, // one", "2, // two")],
            &[(
                "\"x\" /* last */\n  ]",
                "\"x\" /* last */\n  ],\n  /* new */\n  \"c\": {} // none",
            )],
            &[
                ("1, // one", "2, // two"),
                (
                    "\"x\" /* last */\n  ]",
                    "\"x\" /* last */\n  ],\n  /* new */\n  \"c\": {} // none",
                ),
            ],
        ),
        // a comma behind the last entry in only one of the maps, and a side that adds more of them
        (
            mixed,
            &[("\"a\": 1,", "\"a\": 1,\n    \"b\": 1,"), ("  ]\n}", "  ],\n}")],
            &[("\"a\": 1,", "\"a\": 2,"), ("\"x\"", "\"x\",\n    \"y\"")],
            &[
                ("\"a\": 1,", "\"a\": 2,\n    \"b\": 1,"),
                ("\"x\"\n  ]", "\"x\",\n    \"y\"\n  ],"),
            ],
        ),
        (
            with_commas,
            &[("\"v\": 1,", "\"v\": 2,")],
            &[(
                "\"v\": 1,\n  },",
                "\"v\": 1,\n    \"w\": 1,\n  },\n  {\n    \"name\": \"b\",\n  },",
            )],
            &[(
                "\"v\": 1,\n  },",
                "\"v\": 2,\n    \"w\": 1,\n  },\n  {\n    \"name\": \"b\",\n  },",
            )],
        ),
    ] {
        for (old, new) in [("\n", "\n"), ("\n", "\r\n"), ("  ", "\t"), ("  ", "    ")] {
            let text = |changes| with(base, changes).replace(old, new);
            let (ours, theirs, result) = (text(ours), text(theirs), text(result));
            for (one, other) in [(&ours, &theirs), (&theirs, &ours)] {
                let merged = merge_as(&text(&[]), one, other, Json::WithComments).unwrap();
                assert_eq!(merged.text, result);
            }
        }
    }
}

#[test]
fn a_new_key_in_json_can_have_another_neighbour() {
    let ours = with(PACKAGE, &[("\"3.1.0\"", "\"3.1.0\",\n    \"zoo\": \"1\"")]);
    let theirs = with(PACKAGE, &[("\"zod\": \"3.1.0\"", "\"yup\": \"1\"")]);
    let result = with(
        PACKAGE,
        &[("\"zod\": \"3.1.0\"", "\"yup\": \"1\",\n    \"zoo\": \"1\"")],
    );
    assert_eq!(merge_as(PACKAGE, &ours, &theirs, Json::Plain).unwrap().text, result);
    // a comment can belong to several entries
    let line = ("    \"react\"", "    // for the page\n    \"react\"");
    let [base, ours, theirs] = [PACKAGE, &ours, &theirs].map(|text| with(text, &[line]));
    let problem = merge_as(&base, &ours, &theirs, Json::WithComments).unwrap_err();
    assert_eq!(problem.message, "the entry beside dependencies.zoo is replaced");
}

/// The sorted text, or the reason, and what is said about the order.
fn sorted(base: &str, ours: &str, theirs: &str) -> (String, Vec<String>) {
    let merged = match merge(base, ours, theirs) {
        Ok(merged) => merged,
        Err(problem) => return (problem.message, Vec::new()),
    };
    let orders = merged.changes.iter().filter(|change| change.place.contains("order"));
    let orders = orders.map(|change| format!("{} {:?}", change.place, change.by));
    (merged.text, orders.collect())
}

#[test]
fn another_order_of_keys_is_taken_from_the_side_that_changed_it() {
    let base = "c: 1\na: 1\nb: 1\n";
    for (base, ours, theirs, result, note) in [
        (
            base,
            "a: 1\nb: 1\nc: 1\n",
            "c: 2\na: 1\nb: 1\n",
            "a: 1\nb: 1\nc: 2\n",
            "the order in the file Ours",
        ),
        (
            base,
            "a: 1\nb: 1\nc: 1\n",
            "a: 1\nb: 2\nc: 1\n",
            "a: 1\nb: 2\nc: 1\n",
            "the order in the file Both",
        ),
        // a new entry stays below its neighbour, and an old one goes
        (
            base,
            "a: 1\nb: 1\nc: 1\n",
            "c: 1\nn: 1\nb: 1\n",
            "b: 1\nc: 1\nn: 1\n",
            "the order in the file Ours",
        ),
        (
            "p:\n  b: 1\n  a: 1\nq:\n  d: 1 # d\n  c: 1\n",
            "p:\n  a: 1\n  b: 1\nq:\n  d: 1 # d\n  c: 1\n",
            "p:\n  b: 2\n  a: 1\nq:\n  c: 1\n  d: 1 # d\n",
            "p:\n  a: 1\n  b: 2\nq:\n  c: 1\n  d: 1 # d\n",
            "the order in p Ours, the order in q Theirs",
        ),
        (
            "- name: x\n  b: 1\n  a: 1\n- name: y\n  b: 1\n",
            "- name: x\n  a: 1\n  b: 1\n- name: y\n  b: 1\n",
            "- name: x\n  b: 2\n  a: 1\n- name: y\n  b: 2\n",
            "- name: x\n  a: 1\n  b: 2\n- name: y\n  b: 2\n",
            "the order in [name=x] Ours",
        ),
        (
            "a: 1\nb: 1\n---\nc: 1\nd: 1\n",
            "b: 1\na: 1\n---\nc: 1\nd: 1\n",
            "a: 2\nb: 1\n---\nc: 1\nd: 1\n",
            "it has several documents without a kind and a name of their own",
            "",
        ),
        // both sides chose another order
        (
            base,
            "a: 1\nb: 1\nc: 1\n",
            "b: 1\na: 1\nc: 2\n",
            "one side has another order",
            "",
        ),
        // the message has the line of the file
        (
            base,
            "a: 1\nb: 3\nc: 1\n",
            "c: 1\na: 1\nb: 2\n",
            "both sides changed b (line 3 of the base)",
            "",
        ),
        // the entry with the new place has a new name on the other side
        (
            "a: 1\nb: 1\nc: 1\n",
            "x: 1\nb: 1\nc: 1\n",
            "b: 1\nc: 1\na: 1\n",
            "one side has another order",
            "",
        ),
        // in a list, the order means something
        (
            "- name: a\n  v: 1\n- name: b\n  v: 1\n",
            "- name: b\n  v: 1\n- name: a\n  v: 1\n",
            "- name: a\n  v: 2\n- name: b\n  v: 1\n",
            "one side has another order",
            "",
        ),
        // the first key stands behind the dash
        (
            "- name: x\n  b: 1\n",
            "- b: 1\n  name: x\n",
            "- name: x\n  b: 2\n",
            "one side has another order",
            "",
        ),
        // the comment is about both entries below it
        (
            "# pair\nb: 1\na: 1\n\nz: 1\n",
            "# pair\na: 1\nb: 1\n\nz: 1\n",
            "# pair\nb: 1\nn: 1\na: 1\n\nz: 1\n",
            "n would be in another part of its block",
            "",
        ),
        // an alias has to stay below its anchor
        (
            "a: &x 1\nb: 1\nc: 1\n",
            "b: 1\nc: 1\na: &x 1\n",
            "a: &x 1\nb: *x\nc: 1\n",
            "the changes of both sides do not fit together",
            "",
        ),
    ] {
        for (one, other) in [(ours, theirs), (theirs, ours)] {
            let (text, orders) = sorted(base, one, other);
            assert_eq!(text, result);
            let note = if one == ours {
                note.to_string()
            } else {
                note.replace("Ours", "_")
                    .replace("Theirs", "Ours")
                    .replace('_', "Theirs")
            };
            assert_eq!(orders.join(", "), note);
        }
    }
}

#[test]
fn sorted_json_gets_the_other_change_and_its_commas() {
    let sorted = with(
        PACKAGE,
        &[(
            "    \"react\": \"18.0.0\",\n    \"zod\": \"3.1.0\"\n",
            "    \"zod\": \"3.1.0\",\n    \"react\": \"18.0.0\"\n",
        )],
    );
    let theirs = with(
        PACKAGE,
        &[("18.0.0", "19.0.0"), ("\"3.1.0\"", "\"3.1.0\",\n    \"zoo\": \"1\"")],
    );
    let result = with(
        &sorted,
        &[("18.0.0", "19.0.0"), ("\"3.1.0\",", "\"3.1.0\",\n    \"zoo\": \"1\",")],
    );
    // one side also lost the last line break
    for (sorted, result) in [
        (sorted.as_str(), result.as_str()),
        (sorted.trim_end(), result.trim_end()),
    ] {
        let merged = merge_as(PACKAGE, sorted, &theirs, Json::Plain).unwrap();
        assert_eq!(merged.text, result);
        assert_eq!(merged.changes[0].place, "the order in dependencies");
    }
}

#[test]
fn another_key_can_come_first() {
    let base = "{\n  \"r\": 1,\n  \"i\": 2\n}\n";
    let sorted = "{\n  \"i\": 2,\n  \"r\": 1\n}\n";
    for start in ["", "// head\n"] {
        let [base, sorted] = [base, sorted].map(|text| format!("{start}{text}"));
        let theirs = with(&base, &[("1,", "3,")]);
        let merged = merge_as(&base, &sorted, &theirs, Json::Expected).unwrap();
        assert_eq!(merged.text, with(&sorted, &[("1", "3")]));
        let places: Vec<_> = merged.changes.iter().map(|change| &*change.place).collect();
        assert_eq!(places, ["the order in the file", "r"]);
    }
    for start in ["---\n", "%YAML 1.2\n--- # all\n", "# head\n\n---\n# all\n\n"] {
        let [base, sorted, theirs, result] = [
            "r: 1 # r\ni: 2\n",
            "i: 2\nr: 1 # r\n",
            "r: 3 # r\ni: 2\n",
            "i: 2\nr: 3 # r\n",
        ]
        .map(|text| format!("{start}{text}"));
        assert_eq!(merged(&base, &sorted, &theirs), result);
        assert_eq!(merged(&base, &theirs, &sorted), result);
    }
    // the start and the first entry are two places
    assert_eq!(
        merged("---\na: 1\n", "--- # c\na: 1\n", "---\na: 2\n"),
        "--- # c\na: 2\n"
    );
    let found = merge("---\na: 1\n", "--- # c\na: 1\n", "---\na: 1\nb: 1\n").unwrap();
    assert_eq!(found.changes[0].place, "the start of the file");
}

#[test]
fn line_breaks_and_the_byte_order_mark_come_from_the_side_that_changed_them() {
    let base = "a: 1\nb: 1\n";
    let theirs = "a: 1\nb: 2\n";
    for (ours, result) in [
        ("a: 2\r\nb: 1\r\n", "a: 2\r\nb: 2\r\n"),
        ("a: 2\nb: 1", "a: 2\nb: 2"),
        ("\u{FEFF}a: 2\nb: 1\n", "\u{FEFF}a: 2\nb: 2\n"),
    ] {
        assert_eq!(merged(base, ours, theirs), result);
        assert_eq!(merged(base, theirs, ours), result);
    }
}

#[test]
fn json_that_does_not_fit_is_refused_with_its_lines() {
    let one = "{\n  \"a\": 1\n}\n";
    for (base, ours, theirs, reason) in [
        (
            PACKAGE,
            with(PACKAGE, &[("18.0.0", "s3cret")]),
            with(PACKAGE, &[("18.0.0", "18.2.0")]),
            "both sides changed dependencies.react (line 7 of the base)",
        ),
        (
            one,
            "{\"a\": 1, \"s3cret\": 1}\n".into(),
            one.replace('1', "2"),
            "ours does not have a line of its own for each entry",
        ),
        (
            one,
            "{\n  /* one */ \"a\": 1\n}\n".into(),
            one.replace('1', "2"),
            "line 2 of ours has a comment, a blank or a line break at an unusual place",
        ),
        (
            one,
            "{\n  \"a\": 1,\n  \"b\": {\n  }\n}\n".into(),
            one.replace('1', "2"),
            "line 4 of ours has a comment, a blank or a line break at an unusual place",
        ),
        (one, "{}\n".into(), one.replace('1', "2"), "ours has no entries"),
        (
            one,
            one.replace("  ", "    "),
            one.replace('1', "2"),
            "one side changed the indentation",
        ),
        (
            one,
            "{\n  \"a\": 1\n  \"b\": \"s3cret\"\n}\n".into(),
            one.replace('1', "2"),
            "ours has a mistake in line 3",
        ),
        (
            one,
            "{\n  \"a\": 1,\n  \"b\": 1\n}\n".into(),
            "{\n  \"b\": 2,\n  \"a\": 1\n}\n".into(),
            "both sides added the key b, so it would be there twice",
        ),
    ] {
        let problem = merge_as(base, &ours, &theirs, Json::Expected).unwrap_err();
        assert_eq!(problem.message, reason);
    }
}

#[test]
fn json_that_git_joined_is_looked_at() {
    // with a comment, nothing of it can be read as YAML
    let package = with(PACKAGE, &[("\"tsc\"", "\"tsc\" // for the page")]);
    let found =
        |ours: &str, theirs: &str, joined: &str| match judge_as(&package, ours, theirs, joined, Json::WithComments) {
            Ok(None) => "fine".to_string(),
            Ok(Some(Finding::Mistake(mistake))) => mistake,
            other => panic!("{other:?}"),
        };
    let ours = with(&package, &[("  \"name\"", "  \"type\": \"module\",\n  \"name\"")]);
    let theirs = with(
        &package,
        &[("\"3.1.0\"\n  }", "\"3.1.0\"\n  },\n  \"type\": \"commonjs\"")],
    );
    let joined = with(
        &ours,
        &[("\"3.1.0\"\n  }", "\"3.1.0\"\n  },\n  \"type\": \"commonjs\"")],
    );
    assert_eq!(
        found(&ours, &theirs, &joined),
        "the key type is there twice (lines 2 and 11)"
    );
    let theirs = with(&package, &[("tsc", "tsc -b")]);
    let joined = with(&ours, &[("tsc", "tsc -b")]);
    assert_eq!(found(&ours, &theirs, &joined), "fine");
    for (old, new, mistake) in [
        (
            "18.0.0\",",
            "18.0.0\"",
            "the result cannot be used: line 9 cannot be read",
        ),
        (
            "3.1.0\"",
            "3.1.0\",",
            "in line 9 there is a comma behind the last entry",
        ),
    ] {
        assert_eq!(found(&ours, &theirs, &with(&joined, &[(old, new)])), mistake);
    }
}

#[test]
fn json_with_a_mistake_from_before_is_left_to_git() {
    let read = |id: &str, a: u8, b: u8| format!("{{\n  \"id\": {id},\n  \"a\": {a},\n  \"x\": 0,\n  \"b\": {b}\n}}\n");
    let found = |base: &str, ours: &str, theirs: &str| {
        let texts = [read(base, 1, 1), read(ours, 2, 1), read(theirs, 1, 2)];
        let [base_text, ours_text, theirs_text] = texts.each_ref().map(String::as_str);
        let joined = read(if ours == base { theirs } else { ours }, 2, 2);
        match judge_as(base_text, ours_text, theirs_text, &joined, Json::Expected) {
            Err(problem) => problem.message,
            other => panic!("{other:?}"),
        }
    };
    let (good, bad) = ("1", "@integer@");
    assert_eq!(found(bad, bad, bad), "in ours, line 2 cannot be read");
    assert_eq!(found(good, bad, good), "in ours, line 2 cannot be read");
    assert_eq!(found(good, good, bad), "in theirs, line 2 cannot be read");
}

#[test]
fn a_comment_behind_a_bracket_stays_there() {
    let base = "{
  \"a\": {
    \"x\": 1,
    \"y\": 1
  }, // end of a
  \"b\": [
    1
  ] /* end of b */
} // end
";
    for (ours, theirs, result) in [
        // each one gets a new last entry
        (
            with(base, &[("\"y\": 1", "\"y\": 1,\n    \"z\": 1")]),
            with(base, &[("] /* end of b */", "], /* end of b */\n  \"c\": 1")]),
            with(
                base,
                &[
                    ("\"y\": 1", "\"y\": 1,\n    \"z\": 1"),
                    ("] /* end of b */", "], /* end of b */\n  \"c\": 1"),
                ],
            ),
        ),
        (
            with(base, &[("end of a", "a ends")]),
            with(base, &[("} // end\n", "} // the end\n"), ("\"x\": 1", "\"x\": 2")]),
            with(base, &[("end of a", "a ends"), ("} // end\n", "} // the end\n"), ("\"x\": 1", "\"x\": 2")]),
        ),
        // it moves and goes with its entry
        (
            "{\n  \"b\": [\n    1\n  ], /* end of b */\n  \"a\": {\n    \"x\": 1,\n    \"y\": 1\n  } // end of a\n} // end\n".into(),
            with(base, &[("    \"x\": 1,\n", "")]),
            "{\n  \"b\": [\n    1\n  ], /* end of b */\n  \"a\": {\n    \"y\": 1\n  } // end of a\n} // end\n".into(),
        ),
        (
            with(base, &[("  \"a\": {\n    \"x\": 1,\n    \"y\": 1\n  }, // end of a\n", "")]),
            with(base, &[("    1\n", "    1, // l\n")]),
            "{\n  \"b\": [\n    1, // l\n  ] /* end of b */\n} // end\n".into(),
        ),
    ] {
        for (ours, theirs) in [(&ours, &theirs), (&theirs, &ours)] {
            let merged = merge_as(base, ours, theirs, Json::WithComments).unwrap();
            assert_eq!(merged.text, result);
            let found = judge_as(base, ours, theirs, &result, Json::WithComments);
            assert_eq!(found, Ok(None));
        }
    }
}

#[test]
fn json_in_another_form_is_judged_by_its_data() {
    // the comment above the first key of `b` would belong to it in YAML
    let base = "{
  \"a\": 1, /* one */ \"b\": {
    \"c\": 1, \"d\": 1
  },
  \"e\": 1
}
";
    let ours = with(base, &[("\"c\": 1, ", "")]);
    let theirs = with(base, &[("\"e\": 1", "\"e\": 2")]);
    let judged = |joined: &str| judge_as(base, &ours, &theirs, joined, Json::WithComments).unwrap();
    let joined = with(&ours, &[("\"e\": 1", "\"e\": 2")]);
    let reason = "the base does not have a line of its own for each entry";
    assert_eq!(judged(&joined), Some(Finding::NotAll(reason.into())));
    let joined = with(base, &[("\"e\": 1", "\"e\": 2")]);
    let Some(Finding::Mistake(mistake)) = judged(&joined) else {
        panic!("an entry that ours took out is there again");
    };
    assert_eq!(mistake, "b.c is there again");
}

#[test]
fn a_json_file_with_yaml_in_it_is_merged_as_yaml() {
    let merged = merge_as("a: 1\nb: 1\n", "a: 2\nb: 1\n", "a: 1\nb: 2\n", Json::Expected);
    assert_eq!(merged.unwrap().text, "a: 2\nb: 2\n");
}

/// The open places, and the text with each side for all of them.
fn chosen(base: &str, ours: &str, theirs: &str, json: Json) -> (Vec<String>, [String; 2]) {
    let places = open_places(base, ours, theirs, json).unwrap();
    let shown =
        |open: &confq_core::three_way::OpenPlace| format!("{}{}", if open.is_comment { "# " } else { "" }, open.place);
    let merged = [Side::Ours, Side::Theirs].map(|side| {
        let merged = merge_with(base, ours, theirs, json, |_| side);
        merged.map_or_else(|problem| problem.message, |merged| merged.text)
    });
    (places.iter().map(shown).collect(), merged)
}

#[test]
fn a_side_for_each_open_place_keeps_all_other_changes() {
    for (base, ours, theirs, places, with_ours, with_theirs) in [
        (
            "a: 1\nb: 1\nc: 1\n",
            "a: 2\nb: 2\nc: 1\n",
            "a: 3\nb: 1\nc: 3\nd: 1\n",
            &["a"][..],
            "a: 2\nb: 2\nc: 3\nd: 1\n",
            "a: 3\nb: 2\nc: 3\nd: 1\n",
        ),
        // one side took it out
        (
            "a: 1\nb: 1\nc: 1\n",
            "a: 1\nc: 1\n",
            "a: 1\nb: 2\nc: 1\nd: 1\n",
            &["b"],
            "a: 1\nc: 1\nd: 1\n",
            "a: 1\nb: 2\nc: 1\nd: 1\n",
        ),
        // both added it
        (
            "a: 1\nb: 1\n",
            "n: 1\na: 1\nb: 1\n",
            "a: 1\nb: 2\nn: 2\n",
            &["n"],
            "n: 1\na: 1\nb: 2\n",
            "a: 1\nb: 2\nn: 2\n",
        ),
        (
            "s:\n  - name: x\n    v: 1\n    w: 1\n  - name: y\n    v: 1\nl: [1]\n",
            "s:\n  - name: x\n    v: 2\n    w: 2\n  - name: y\n    v: 1\nl: [1, 2]\n",
            "s:\n  - name: x\n    v: 3\n    w: 1\n  - name: y\n    v: 3\nl: [1, 3]\n",
            &["s[name=x].v", "l"],
            "s:\n  - name: x\n    v: 2\n    w: 2\n  - name: y\n    v: 3\nl: [1, 2]\n",
            "s:\n  - name: x\n    v: 3\n    w: 2\n  - name: y\n    v: 3\nl: [1, 3]\n",
        ),
        // only the comments are open, and the value of one side is taken in any case
        (
            "# one\na: 1\nb: # x\n  c: 1\n",
            "# two\na: 1\nb: # y\n  c: 1\n",
            "# three\na: 1\nb: # z\n  c: 2\n",
            &["# a", "# b"],
            "# two\na: 1\nb: # y\n  c: 2\n",
            "# three\na: 1\nb: # z\n  c: 2\n",
        ),
        // with a comment and the value, the place is there once
        (
            "# one\na: 1\n",
            "# two\na: 2\n",
            "# three\na: 3\n",
            &["a"],
            "# two\na: 2\n",
            "# three\na: 3\n",
        ),
        // the first key behind a dash stays together with its item
        (
            "- v: 1\n  name: x\n",
            "- name: x\n",
            "- v: 2\n  name: x\n",
            &["[name=x].v"],
            "- name: x\n",
            "the first key of an item cannot be taken from one side",
        ),
    ] {
        for (old, new) in [("\n", "\n"), ("\n", "\r\n")] {
            let [base, ours, theirs, with_ours, with_theirs] =
                [base, ours, theirs, with_ours, with_theirs].map(|text| text.replace(old, new));
            let (found, merged) = chosen(&base, &ours, &theirs, Json::Never);
            assert_eq!(
                (found, merged),
                (
                    places.iter().map(ToString::to_string).collect(),
                    [with_ours, with_theirs]
                )
            );
        }
    }
}

#[test]
fn a_side_can_be_chosen_in_json_with_comments() {
    let ours = with(
        PACKAGE,
        &[
            ("\"tsc\"", "\"tsc -b\" // fast"),
            ("18.0.0", "18.2.0"),
            ("shop", "store"),
        ],
    );
    let theirs = with(
        PACKAGE,
        &[
            ("\"tsc\"", "\"vite\",\n    \"test\": \"jest\""),
            (",\n    \"zod\": \"3.1.0\"", ""),
            ("18.0.0", "19.0.0"),
        ],
    );
    let (places, [with_ours, with_theirs]) = chosen(PACKAGE, &ours, &theirs, Json::WithComments);
    assert_eq!(places, ["scripts.build", "dependencies.react"]);
    let both = &[(",\n    \"zod\": \"3.1.0\"", ""), ("shop", "store")];
    let base = with(PACKAGE, both);
    let new = "\"tsc -b\", // fast\n    \"test\": \"jest\"";
    assert_eq!(with_ours, with(&base, &[("\"tsc\"", new), ("18.0.0", "18.2.0")]));
    assert_eq!(
        with_theirs,
        with(
            &base,
            &[("\"tsc\"", "\"vite\",\n    \"test\": \"jest\""), ("18.0.0", "19.0.0")]
        )
    );
}

#[test]
fn a_place_that_is_not_clear_is_not_open() {
    for (base, ours, theirs) in [
        ("a: 1\n---\nb: 1\n", "a: 2\n---\nb: 1\n", "a: 3\n---\nb: 1\n"),
        ("[1]\n", "[2]\n", "[3]\n"),
        ("- 1\n", "- 2\n", "- 3\n"),
        ("a: 1\n", "- name: a\n", "a: 3\n"),
    ] {
        let problem = open_places(base, ours, theirs, Json::Never).unwrap_err();
        assert_eq!(
            problem.message,
            "a side can only be chosen in a file with one map, or with one list of named items"
        );
    }
    // the reason has no line, because nobody has seen the texts that the choice makes
    let texts = [
        "a: 1\nb:\n  k: 1\nc: 1\n",
        "a: 1\nx:\n  k: 1\nc: 2\n",
        "a: 1\ny:\n  k: 1\nc: 3\n",
    ];
    let (places, merged) = chosen(texts[0], texts[1], texts[2], Json::Never);
    assert_eq!(
        (places, merged),
        (vec!["c".into()], ["both sides changed b"; 2].map(String::from))
    );
}

#[test]
fn large_and_deep_files_are_left_to_git() {
    let deep = |last: &str| {
        (0..120)
            .map(|depth| format!("{}a:\n", " ".repeat(depth)))
            .collect::<String>()
            + last
    };
    assert!(merge(&deep("b: 1\n"), &deep("b: 2\n"), &deep("b: 1\nc: 1\n")).is_err());
    let long = |last: &str| format!("a: {}\n{last}", "x".repeat(5_000_000));
    assert!(merge(&long("b: 1\nc: 1\n"), &long("b: 2\nc: 1\n"), &long("b: 1\nc: 2\n")).is_err());
    let mut laughs = String::from("a0: &a0 [x, x]\n");
    for number in 1..40 {
        laughs += &format!("a{number}: &a{number} [*a{0}, *a{0}]\n", number - 1);
    }
    let with = |last: &str| format!("{laughs}{last}");
    assert!(merge(&with("b: 1\nc: 1\n"), &with("b: 2\nc: 1\n"), &with("b: 1\nc: 2\n")).is_err());
    // each alias stands for a whole text
    let text = format!("t: &t {}\nl:\n{}", "x".repeat(100_000), "  - *t\n".repeat(10_000));
    let with = |last: &str| format!("{text}{last}");
    let refused = merge(&with("b: 1\nc: 1\n"), &with("b: 2\nc: 1\n"), &with("b: 1\nc: 2\n"));
    assert_eq!(
        refused.unwrap_err().message,
        "the base has too much text behind its aliases"
    );
}

/// Each list was compared again for every list around it, so 25 of them were too many.
#[test]
fn lists_in_lists_are_compared_once() {
    const LEVELS: usize = 25;
    let nested = |first: u8, last: u8| {
        let outer: String = (0..LEVELS).map(|level| "    ".repeat(level) + "- l:\n").collect();
        let pad = "    ".repeat(LEVELS);
        format!("{outer}{pad}- name: a\n{pad}  first: {first}\n{pad}  b: 1\n{pad}  c: 1\n{pad}  last: {last}\n")
    };
    let look = |joined: &str| judge(&nested(1, 1), &nested(2, 1), &nested(1, 2), joined).unwrap();
    assert_eq!(look(&nested(2, 2)), None);
    assert!(look(&nested(2, 3)).is_some());
}

/// Both sides changed each item, and both added `zoe` to the users at different places.
fn rules(count: usize, hosts: usize) -> [String; 4] {
    let rules = |first: &str, last: &str| -> String {
        let hosts = |number: usize| -> String {
            let name = |host: usize| match host {
                0 => first.to_string(),
                _ if host + 1 == hosts => last.to_string(),
                _ => format!("h{host}"),
            };
            (0..hosts)
                .map(|host| format!("      - host {} of {number}\n", name(host)))
                .collect()
        };
        let rule = |number: usize| format!("  - kind: rule\n    hosts:\n{}    port: {number}\n", hosts(number));
        (0..count).map(rule).collect()
    };
    let users = |users: &str| format!("users: # for all\n{users}rules:\n");
    let more = "  - kind: rule\n    port: none\n";
    [
        users("  - ann\n  - bob\n  - eva\n") + &rules("a", "z"),
        users("  - zoe\n  - ann\n  - bob\n  - eva\n") + &rules("new", "z") + more,
        users("  - ann\n  - bob\n  - eva\n  - zoe\n") + &rules("a", "old"),
        users("  - zoe\n  - ann\n  - bob\n  - eva\n  - zoe\n") + &rules("new", "old") + more,
    ]
}

#[test]
fn a_long_list_does_not_hide_a_mistake_in_another_one() {
    let mistake = Finding::Mistake("users[0] and users[4] are the same, which neither side wrote".into());
    for (count, hosts) in [(3, 20), (20, 8), (2000, 3)] {
        let [base, ours, theirs, joined] = rules(count, hosts);
        let found = judge(&base, &ours, &theirs, &joined).unwrap();
        assert_eq!(found, Some(mistake.clone()), "{count}");
        let without = |text: &str| text.replace("  - zoe\n", "");
        let [base, ours, theirs, joined] = [base, ours, theirs, joined].map(|text| without(&text));
        let found = judge(&base, &ours, &theirs, &joined).unwrap();
        let too_long = Finding::NotAll("rules has too many changed items to compare".into());
        assert_eq!(found, (count == 2000).then_some(too_long), "{count}");
    }
}

#[test]
fn a_large_file_is_checked_in_a_moment() {
    let start = std::time::Instant::now();
    let lines = |count: usize, line: &dyn Fn(usize) -> String| -> String { (0..count).map(line).collect() };
    let changed = |text: &str, side: usize| text.replace(&format!("n{side}00 "), &format!("n{side}00x "));
    let judged = |base: &str, [ours, theirs, joined]: [&str; 3]| judge(base, ours, theirs, joined).unwrap();
    let with_comments = format!("l:\n{}", lines(20_000, &|line| format!("  - n{line} # why\n")));
    let text = format!("t: |\n{}", lines(20_000, &|line| format!("  # n{line} \n")));
    let entries = format!("m:\n{}", lines(8_000, &|line| format!("  n{line} :\n    a: {line}\n")));
    for base in [&with_comments, &text, &entries] {
        let (ours, theirs) = (changed(base, 1), changed(base, 2));
        assert_eq!(judged(base, [&ours, &theirs, &changed(&ours, 2)]), None);
    }
    // both sides take one half of the entries out, and one side writes a new text
    let half = format!("m:\n{}", lines(4_000, &|line| format!("  n{line} :\n    a: {line}\n")));
    let (ours, theirs) = (format!("{half}x: 1\n"), changed(&half, 2));
    assert_eq!(judged(&entries, [&ours, &theirs, &changed(&ours, 2)]), None);
    let ours = format!("a: 1\n{text}");
    assert_eq!(judged("a: 1\n", [&ours, "a: 2\n", &ours.replace("a: 1", "a: 2")]), None);
    // one entry becomes many
    let block = "old:\n  a: 1\n  b: 1\n  c: 1\n  d: 1\n";
    let more = lines(50_000, &|line| format!("n{line}: 1\n"));
    let ours = block.replace("old", "new") + &more;
    let (theirs, joined) = (block.replace("d: 1", "d: 2"), ours.replacen("d: 1", "d: 2", 1));
    assert!(matches!(
        judged(block, [&ours, &theirs, &joined]),
        Some(Finding::Look(_))
    ));
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}

/// It belongs to the first entry in one version and to the file in another, but it is at the same place in all of them.
#[test]
fn a_comment_at_the_top_is_not_moved_if_another_key_comes_first() {
    let base = "# c1\n# c2\na: {}\n\n# c3\nf: x\ne: y\n";
    let ours = "# c1\n# c2\na: {}\n\n# c3\ne: y\nf: x\nn: x\n";
    let theirs = base.replace("a: {}\n", "");
    let joined = ours.replace("a: {}\n", "");
    let in_json = |text: &str| {
        let comments = text.replace("# ", "  // ").replace("a: {}", "  \"a\": {},");
        let entries = comments
            .replace("f: x", "  \"f\": \"x\",")
            .replace("e: y", "  \"e\": \"y\",");
        let entries = entries.replace("n: x\n", "  \"n\": \"x\",\n");
        format!("{{\n{}\n}}\n", entries.trim_end().trim_end_matches(','))
    };
    let whole = |text: &str| format!("---\n{text}");
    let as_it_is = |text: &str| text.to_string();
    for (form, json) in [
        (&as_it_is as &dyn Fn(&str) -> String, Json::Never),
        (&whole, Json::Never),
        (&in_json, Json::WithComments),
    ] {
        let [base, ours, theirs, joined] = [base, ours, &theirs, &joined].map(form);
        let judged = |joined: &str| judge_as(&base, &ours, &theirs, joined, json).unwrap();
        assert_eq!(judged(&joined), None, "{joined}");
        // somewhere else, it is still found
        let moved = joined.replacen("c1", "c0", 1).replacen("c3", "c1", 1);
        assert!(matches!(judged(&moved), Some(Finding::Mistake(_))), "{moved}");
    }
}

/// The log of a build server is often public.
#[test]
fn no_message_shows_a_value() {
    let list = |items: &[&str]| -> String { items.iter().map(|item| format!("- {item}\n")).collect() };
    let same = "  a: 1\n  b: 1\n  c: 1\n";
    let other = "  a: 1\n  b: 1\n  c: 2\n";
    let block = "web:\n  a: 1\n  b: 1\nold:\n  a: 1\n  b: 1\n";
    for (base, ours, theirs, joined, told) in [
        // the name of an item is a secret
        (
            format!("- key: hunter1\n{same}"),
            format!("- key: hunter2\n{same}"),
            format!("- key: hunter1\n{other}"),
            format!("- key: hunter2\n{other}"),
            "[0] got another key on one side, and the other side changed something in it",
        ),
        (
            format!("- run: |\n    login hunter1\n    make\n{same}"),
            format!("- x: 1\n- run: |\n    login hunter2\n    make\n{same}"),
            format!("- run: |\n    login hunter1\n    make\n{other}"),
            format!("- x: 1\n- run: |\n    login hunter2\n    make\n{other}"),
            "[1] got another first entry on one side, and the other side changed something in it",
        ),
        (
            format!("- x: 1\n- key: hunter1\n{same}"),
            "- x: 1\n".into(),
            format!("- x: 1\n- key: hunter1\n{other}"),
            "- x: 1\n".into(),
            "one side took [1] of the base out, the other one changed it",
        ),
        // both sides added it
        (
            list(&["A=1", "B=1"]),
            list(&["P=hunter2", "A=1", "B=1"]),
            list(&["A=1", "B=1", "P=hunter2"]),
            list(&["P=hunter2", "A=1", "B=1", "P=hunter2"]),
            "[0] and [3] are the same, which neither side wrote",
        ),
        (
            list(&["key: a", "key: b"]),
            list(&["key: hunter2", "key: a", "key: b"]),
            list(&["key: a", "key: b", "key: hunter2"]),
            list(&["key: hunter2", "key: a", "key: b", "key: hunter2"]),
            "[0] and [3] have the same key, which neither side wrote",
        ),
        // a comment or its line
        (
            block.into(),
            block.replace("web:\n  a: 1", "web:\n  a: 1 # hunter2"),
            block.into(),
            block.replace("old:\n  a: 1", "old:\n  a: 1 # hunter2"),
            "a change at web.a is at another place, see line 5",
        ),
        (
            "a: 1\nb: 1\n".into(),
            "a: 1\n# p: hunter2\nb: 1\n".into(),
            "a: 1\nn: 1\n# p: hunter2\nb: 1\n".into(),
            "a: 1\n# p: hunter2\nn: 1\n# p: hunter2\nb: 1\n".into(),
            "a change at b is at another place, see lines 2 and 4",
        ),
    ] {
        let found = match judge(&base, &ours, &theirs, &joined).unwrap() {
            Some(Finding::Mistake(found) | Finding::Look(found) | Finding::NotAll(found)) => found,
            None => String::new(),
        };
        assert!(!found.contains("hunter") && !found.contains('\n'), "{found}");
        assert_eq!(found, told, "{joined:?}");
    }
    let refused = merge("a: 1\n", "a: hunter1\n", "a: hunter2\n").unwrap_err();
    assert!(!refused.message.contains("hunter"));
    for line in ["password=hunter2", "password: \"abc\" hunter2"] {
        let ours = format!("a: 1\n{line}\n");
        let refused = merge("a: 1\npassword: abc\n", &ours, "a: 2\npassword: abc\n").unwrap_err();
        assert_eq!(refused.message, "ours has a mistake in line 2");
    }
}

#[test]
fn known_changes_come_out_as_they_are_or_not_at_all() {
    // enough for all decisions of one merge
    const DECISIONS: usize = 250;
    let mut state = 1_u64;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        state.to_be_bytes()[0]
    };
    let mut merged = 0;
    for _ in 0..400 {
        let input: Vec<u8> = (0..DECISIONS).map(|_| next()).collect();
        merged += usize::from(known_changes(&[held::OURSELVES], &input) == Known::Merged);
    }
    assert!(merged > 50, "only {merged} of these merges were proved");
}

#[test]
fn a_refusal_names_the_version_and_its_reason() {
    for (base, ours, theirs, reason) in [
        (
            "a: 1\nb: 1\n",
            "a: 2\nb: 1\n",
            "a: 1\nb: 2\nc:\n\td: 1\n",
            "theirs has a mistake in line 4",
        ),
        (
            "<<<<<<< x\na: 1\n",
            "a: 2\n",
            "a: 3\n",
            "the base has a mistake in line 1",
        ),
        ("", "a: 1\nb: 1\n", "a: 1\nc: 1\n", "the base has no data"),
        (
            "a: 1\nb: 1\n",
            "a: 2\nb: 1\nb: 1\n",
            "a: 1\nb: 2\n",
            "in ours, the key b is there twice (lines 2 and 3)",
        ),
        (
            "a: 1\nb: 1\n",
            "a: 2\nb: 1\n",
            "a: 1\nb: {{ .b }}\n",
            "in theirs, line 2 has {{ }} without quotes",
        ),
        (
            "a: 1\nb: 1\n",
            "{{ if x }}\na: 1\n{{ end }}\n",
            "a: 1\nb: 2\n",
            "ours is a template",
        ),
        (
            "{a: 1, b: 1}\n",
            "{a: 2, b: 1}\n",
            "{a: 1, b: 2}\n",
            "everything in the base is in brackets, which counts as one value",
        ),
        (
            "a: 1\n",
            "- name: a\n",
            "a: 2\n",
            "ours made a map out of a list or a list out of a map",
        ),
        (
            "e:\n  - a\n",
            "e:\n  - a\n  - b\n",
            "e:\n  - a\n  - c\n",
            "both sides changed e (line 1 of the base)",
        ),
        (
            "l:\n  - name: web\n    x: 1\n",
            "l:\n  - name: web\n    x: 2\n",
            "l:\n  - name: web\n    x: 3\n",
            "both sides changed l[name=web].x (line 3 of the base)",
        ),
        (
            "a: 1\n",
            "a: 1\nb: 2\n",
            "a: 1\nb: 3\n",
            "both sides added the key b, so it would be there twice",
        ),
    ] {
        assert_eq!(merge(base, ours, theirs).unwrap_err().message, reason, "{base:?}");
    }
}

#[test]
fn every_case_has_its_answer_from_both_sides() {
    let cases = merges::read(include_str!("merges.txt"));
    assert!(cases.len() > 200);
    for case in cases {
        for is_swapped in [false, true] {
            let (ours, theirs) = if is_swapped {
                (&case.theirs, &case.ours)
            } else {
                (&case.ours, &case.theirs)
            };
            // the other way round the reason can name the other one of two places
            let shown = |said: &str| {
                if is_swapped {
                    said.split(':').next().unwrap().to_string()
                } else {
                    said.into()
                }
            };
            let refused = |problem: confq_core::Problem| shown(&format!("like git: {}", problem.message));
            let (found, expected) = match &case.answer {
                Answer::Merged(one, two) => (
                    merge(&case.base, ours, theirs),
                    if is_swapped { two } else { one }.clone(),
                ),
                Answer::LikeGit(reason) => (merge(&case.base, ours, theirs), shown(&format!("like git: {reason}"))),
                Answer::Joined(text, said) => {
                    let found = match judge(&case.base, ours, theirs, text) {
                        Ok(None) => "fine".into(),
                        Ok(Some(Finding::Look(place))) => format!("look: {place}"),
                        Ok(Some(Finding::Mistake(mistake))) => format!("stop: {mistake}"),
                        Ok(Some(Finding::NotAll(reason))) => format!("not all checked: {reason}"),
                        Err(problem) => format!("nobody can say: {}", problem.message),
                    };
                    assert_eq!(shown(&found), shown(said), "{}", case.title);
                    continue;
                }
            };
            let found = found.map_or_else(refused, |merged| merged.text);
            assert_eq!(found, expected, "{} (swapped: {is_swapped})", case.title);
        }
    }
}

/// The proof would believe a mistake of the merge if both used the same code.
#[test]
fn the_proof_shares_nothing_with_the_merge() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/src/witness");
    let mut count = 0;
    for file in std::fs::read_dir(folder).unwrap() {
        let file = file.unwrap().path();
        let code = std::fs::read_to_string(&file).unwrap();
        let names = code.split("crate::").skip(1);
        for name in names.filter(|name| !name.starts_with("three_way)")) {
            count += 1;
            let is_known = ["address::Address", "path::", "reader::", "text::excerpt"]
                .iter()
                .any(|known| name.starts_with(known));
            assert!(
                is_known,
                "{} uses crate::{}",
                file.display(),
                name.lines().next().unwrap()
            );
        }
    }
    assert!(count > 3);
}
