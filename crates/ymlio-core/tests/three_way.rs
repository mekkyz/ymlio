//! The merge of two changed texts: what is taken, what is a conflict, and what is never done without a word.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a test may stop")]

use ymlio_core::three_way::{Labels, Merged, Side, Way, merge};

fn text(merged: &Merged) -> String {
    merged.text(&Labels::default())
}

/// The result of a merge that needs nobody.
fn clean(base: &str, ours: &str, theirs: &str) -> String {
    let merged = merge(base, ours, theirs);
    assert!(!merged.has_conflicts(), "a conflict:\n{}", text(&merged));
    assert!(
        merged.proof.is_some() || matches!(merged.way, Way::OneSide(_)),
        "no proof"
    );
    let other = merge(base, theirs, ours);
    assert!(
        !other.has_conflicts(),
        "a conflict the other way round:\n{}",
        text(&other)
    );
    text(&merged)
}

/// The result of a merge with a conflict. Deciding for one side has to give all that this side has there.
fn conflict(base: &str, ours: &str, theirs: &str) -> String {
    let merged = merge(base, ours, theirs);
    assert!(merged.has_conflicts(), "no conflict:\n{}", text(&merged));
    assert!(
        merge(base, theirs, ours).has_conflicts(),
        "no conflict the other way round"
    );
    text(&merged)
}

#[test]
fn changes_beside_each_other_are_both_taken() {
    let base = "# main\nweb:\n  image: \"nginx:1.27\"   # pinned\n  restart: always\n  ports: [80]\n";
    let ours = base.replace("1.27", "1.29");
    let theirs = base.replace("always", "'no'");
    assert_eq!(clean(base, &ours, &theirs), ours.replace("always", "'no'"));
}

#[test]
fn one_changed_side_is_taken_byte_for_byte() {
    for (base, side) in [
        ("a: 1\n", "a:   [2\n"),
        ("", "a: 1"),
        ("a: 1\r\n", "\u{feff}a: 2\n\n\n"),
    ] {
        assert_eq!(clean(base, side, base), side);
        assert_eq!(clean(base, side, side), side);
    }
}

#[test]
fn new_entries_of_both_sides_are_taken() {
    let base = "# top\n\na: 1\nb:\n  c: 1\n";
    for (ours, theirs, expected) in [
        ("x: 1\na: 1\n", "y: 2\na: 1\n", "x: 1\ny: 2\na: 1\n"),
        (
            "# on x\nx: 1\na: 1\n",
            "y:\n  z: 1\na: 1\n",
            "# on x\nx: 1\ny:\n  z: 1\na: 1\n",
        ),
        ("\nx: 1\n\na: 1\n", "a: 1\ny: 2\n", "\nx: 1\n\na: 1\ny: 2\n"),
    ] {
        let [ours, theirs, expected] = [ours, theirs, expected].map(|new| base.replace("a: 1\n", new));
        assert_eq!(clean(base, &ours, &theirs), expected);
    }
    assert_eq!(
        clean(base, &format!("{base}  x: 1\n"), &format!("{base}y: 2\n")),
        format!("{base}  x: 1\ny: 2\n")
    );
    assert_eq!(
        clean(base, &format!("{base}\nx: 1\n"), &format!("{base}\ny: 2\n")),
        format!("{base}\nx: 1\n\ny: 2\n")
    );
}

#[test]
fn the_same_new_key_is_never_there_twice() {
    let base = "a: 1\nb: 2\nc: 3\n";
    assert_eq!(
        conflict(base, &format!("debug: true\n{base}"), &format!("{base}debug: false\n")),
        format!("<<<<<<< ours\ndebug: true\n=======\ndebug: false\n>>>>>>> theirs\n{base}")
    );
    assert_eq!(
        clean(base, &format!("debug: true\n{base}"), &format!("{base}debug: true\n")),
        format!("debug: true\n{base}")
    );
    assert_eq!(
        clean(base, &format!("{base}d: 4\n"), &format!("{base}d: 4\ne: 5\n")),
        format!("{base}d: 4\ne: 5\n")
    );
}

#[test]
fn a_sorted_or_indented_file_takes_the_changes_of_the_other_side() {
    let base = "web:\n  image: a\n  ports:\n  - 80\ndb:\n  image: b\n";
    let sorted = "db:\n  image: b\nweb:\n  image: a\n  ports:\n  - 80\n";
    let wide = "web:\n    image: a\n    ports:\n        - 80\ndb:\n    image: b\n";
    let changed = base
        .replace("image: b", "image: c\n  new: 1")
        .replace("- 80", "- 80\n  - 81");
    assert_eq!(
        clean(base, sorted, &changed),
        "db:\n  image: c\n  new: 1\nweb:\n  image: a\n  ports:\n  - 80\n  - 81\n"
    );
    assert_eq!(
        clean(base, &changed, wide),
        "web:\n    image: a\n    ports:\n        - 80\n        - 81\ndb:\n    image: c\n    new: 1\n"
    );
}

#[test]
fn quotes_give_way_to_a_new_value_with_a_note() {
    let merged = merge("a: 'x'\nb: 'y'\n", "a: \"x\"\nb: \"y\"\n", "a: 'z'\nb: 'y'\n");
    assert_eq!(text(&merged), "a: 'z'\nb: \"y\"\n");
    assert_eq!(
        merged.notes.iter().map(ToString::to_string).collect::<Vec<_>>(),
        ["line 1, column 1: ours changed only quotes or spaces here, so it is written as in theirs"]
    );
}

#[test]
fn what_both_changed_is_a_conflict_only_there() {
    let base = "a: 1\nweb:\n  image: x\n  port: 1\nz: 1\n";
    let ours = "a: 2\nweb:\n  image: y\n  port: 1\nz: 1\n";
    let theirs = "a: 1\nweb:\n  image: w\n  port: 1\nz: 3\n";
    let found = conflict(base, ours, theirs);
    assert_eq!(
        found,
        "a: 2\nweb:\n<<<<<<< ours\n  image: y\n=======\n  image: w\n>>>>>>> theirs\n  port: 1\nz: 3\n"
    );
    let merged = merge(base, ours, theirs);
    assert_eq!(merged.conflicts(), 1);
    assert_eq!(merged.decided(Side::Ours), "a: 2\nweb:\n  image: y\n  port: 1\nz: 3\n");
    assert_eq!(
        merged.decided(Side::Theirs),
        "a: 2\nweb:\n  image: w\n  port: 1\nz: 3\n"
    );
}

/// Each of these was done without a word by some other program.
#[test]
fn nothing_is_lost_without_a_word() {
    let step = "- name: one\n  run: x\n  env: 1\n- name: two\n  run: y\n";
    let items = "- a\n- b\n- c\n- d\n";
    for (base, ours, theirs) in [
        // both add a line at the end of the same text
        (
            "run: |\n  a\nb: 1\n",
            "run: |\n  a\n  ours\nb: 1\n",
            "run: |\n  a\n  theirs\nb: 1\n",
        ),
        // one changes the name of an entry and most of what is in it, the other one something in it
        (
            step,
            &step.replace("name: one\n  run: x", "name: new\n  run: w"),
            &step.replace("env: 1", "env: 2"),
        ),
        // one removes what the other one changes
        ("a: 1\nb: 2\n", "b: 2\n", "a: 3\nb: 2\n"),
        ("a:\n  b: 1\n  c: 1\nd: 1\n", "d: 1\n", "a:\n  b: 1\n  c: 2\nd: 1\n"),
        // one renames a key, the other one changes its value
        ("a: 1\nb: 2\n", "c: 1\nb: 2\n", "a: 3\nb: 2\n"),
        // one moves what the other one removes, or both move it
        (items, "- b\n- c\n- a\n- d\n", "- b\n- c\n- d\n"),
        (items, "- b\n- a\n- c\n- d\n", "- b\n- c\n- a\n- d\n"),
        // both add an item at the same place, or the same item at two places
        (items, "- a\n- b\n- c\n- d\n- x\n", "- a\n- b\n- c\n- d\n- y\n"),
        (items, "- x\n- a\n- b\n- c\n- d\n", "- a\n- b\n- c\n- d\n- x\n"),
        // a comment beside a value says something about this value
        ("a: 1 # one\nb: 1\n", "a: 2 # one\nb: 1\n", "a: 1 # ONE\nb: 1\n"),
        ("# one\na: 1\n", "# two\na: 1\n", "# three\na: 1\n"),
        ("a: 1\n", "a: [1]\n", "a: {b: 1}\n"),
        (
            "a: &x 1\nb: 1\nc: 1\n",
            "a: &x 1\nb: &x 1\nc: 1\n",
            "a: &x 1\nb: 1\nc: *x\n",
        ),
        ("a: 1\nb: 1\n", "a: &x 1\nb: 1\n", "a: 1\nb: &x 1\n"),
    ] {
        conflict(base, ours, theirs);
    }
}

#[test]
fn a_block_of_text_is_merged_by_line() {
    let base = "run: |\n  one\n  two\n  three\n  four\nb: 1\n";
    let (ours, theirs) = (base.replace("one", "ONE"), base.replace("four", "four\n  five"));
    assert_eq!(clean(base, &ours, &theirs), ours.replace("four", "four\n  five"));
    let theirs = base.replace("one", "Eins").replace("four", "vier");
    assert_eq!(
        conflict(base, &ours, &theirs),
        "run: |\n<<<<<<< ours\n  ONE\n=======\n  Eins\n>>>>>>> theirs\n  two\n  three\n  vier\nb: 1\n"
    );
}

#[test]
fn lists_take_changes_at_different_places() {
    let base = "- a\n- b\n- c\n- d\n";
    for (ours, theirs, expected) in [
        ("- A\n- b\n- c\n- d\n", "- a\n- B\n- c\n- d\n", "- A\n- B\n- c\n- d\n"),
        ("- x\n- a\n- b\n- c\n- d\n", "- a\n- b\n- d\n", "- x\n- a\n- b\n- d\n"),
        ("- a\n- b\n- d\n", "- a\n- b\n- d\n- e\n", "- a\n- b\n- d\n- e\n"),
    ] {
        assert_eq!(clean(base, ours, theirs), expected);
    }
    let named = "env:\n- name: A\n  value: 1\n- name: B\n  value: 2\n";
    assert_eq!(
        clean(
            named,
            &named.replace("value: 1", "value: 10"),
            &named.replace("value: 2", "value: 20")
        ),
        "env:\n- name: A\n  value: 10\n- name: B\n  value: 20\n"
    );
}

#[test]
fn values_in_the_same_brackets_are_taken_from_both() {
    let base = "a: {b: 1, c: [1, 2]} # note\n";
    assert_eq!(
        clean(base, "a: {b: 2, c: [1, 2]} # note\n", "a: {b: 1, c: [1, 3]} # note\n"),
        "a: {b: 2, c: [1, 3]} # note\n"
    );
    conflict("a: [1, 2]\n", "a: [1, 2, 3]\n", "a: [1, 2, 4]\n");
}

/// A key that is there twice already must not mix the changes of both sides, and must not become more.
#[test]
fn a_key_that_was_there_twice_before_is_followed_one_by_one() {
    let base = "a: {x: 1}\nb: 1\na: {x: 2}\nc: 1\n";
    let (ours, theirs) = (base.replace("x: 1", "x: 10"), base.replace("x: 2", "x: 20"));
    assert_eq!(clean(base, &ours, &theirs), "a: {x: 10}\nb: 1\na: {x: 20}\nc: 1\n");
    conflict(base, "b: 1\na: {x: 2}\nc: 1\n", &theirs);
}

#[test]
fn line_breaks_and_the_ends_of_files_are_changes_too() {
    let base = "a: 1\nb: 2\nc: 3\n";
    let windows = base.replace('\n', "\r\n");
    let changed = base.replace("b: 2", "b: 5");
    assert_eq!(clean(base, &windows, &changed), changed.replace('\n', "\r\n"));
    assert_eq!(
        clean(base, &format!("\u{feff}{base}"), &changed),
        format!("\u{feff}{changed}")
    );
    assert_eq!(clean(base, "a: 1\nb: 2\nc: 3", &changed), "a: 1\nb: 5\nc: 3");
    assert_eq!(
        clean("a: 1\nc: 3", "a: 2\nc: 3", "a: 1\nc: 3\nd: 4"),
        "a: 2\nc: 3\nd: 4"
    );
    let text = "b: 1\na: |\n  x";
    assert_eq!(
        clean(text, "b: 2\na: |\n  x", "b: 1\nc: 1\na: |\n  x"),
        "b: 2\nc: 1\na: |\n  x"
    );
}

#[test]
fn documents_are_merged_one_by_one() {
    let base = "kind: A\nv: 1\n---\nkind: B\nv: 1\n---\nkind: C\nv: 1\n";
    let ours = base.replace("kind: A\nv: 1", "kind: A\nv: 2");
    let theirs = base.replace("kind: B\nv: 1", "kind: B\nv: 3");
    assert_eq!(
        clean(base, &ours, &theirs),
        ours.replace("kind: B\nv: 1", "kind: B\nv: 3")
    );
    let theirs = format!("{base}---\nkind: D\n");
    assert_eq!(clean(base, &ours, &theirs), format!("{ours}---\nkind: D\n"));
}

#[test]
fn templates_and_broken_files_are_merged_by_line_with_a_note() {
    let base = "{{- if .x }}\na: 1\n{{- end }}\nb: 1\nc: 1\nd: 1\n";
    let merged = merge(base, &base.replace("a: 1", "a: 2"), &base.replace("d: 1", "d: 2"));
    assert_eq!((merged.way, merged.conflicts()), (Way::LinesOnly, 0));
    assert_eq!(text(&merged), base.replace("a: 1", "a: 2").replace("d: 1", "d: 2"));
    assert!(merged.notes[0].message.contains("template"), "{:?}", merged.notes);
    let twice = merge(base, &base.replace("b: 1\n", "n: 1\nb: 1\n"), &format!("{base}n: 2\n"));
    assert!(twice.has_conflicts(), "{}", text(&twice));

    let base = "a: [1\nb: 1\nc: 1\nd: 1\n";
    let merged = merge(base, &base.replace("b: 1", "b: 2"), &base.replace("d: 1", "d: 2"));
    assert_eq!(merged.way, Way::LinesOnly);
    assert!(merged.notes[0].message.contains("no valid YAML"), "{:?}", merged.notes);
}

#[test]
fn files_without_a_common_base_show_every_difference() {
    let merged = merge("", "a: 1\nb: 1\nc: 1\nd: 1\n", "a: 1\nb: 2\nc: 1\nd: 1\n");
    assert_eq!(
        text(&merged),
        "a: 1\n<<<<<<< ours\nb: 1\n=======\nb: 2\n>>>>>>> theirs\nc: 1\nd: 1\n"
    );
}

#[test]
fn a_very_deep_file_does_not_break_anything() {
    let deep = |last: &str| {
        let maps: String = (0..700).map(|depth| format!("{}a:\n", " ".repeat(depth))).collect();
        format!("{maps}{}b: {last}\n{}c: 1\n", " ".repeat(700), " ".repeat(700))
    };
    let (base, ours) = (deep("1"), deep("2"));
    let theirs = base.replace("c: 1", "c: 2");
    let merged = merge(&base, &ours, &theirs);
    assert!(merged.has_conflicts() || merged.proof.is_some());
}

#[test]
fn the_marks_of_a_conflict_have_names_and_a_length() {
    let labels = Labels {
        ours: "HEAD".into(),
        theirs: "topic".into(),
        size: 9,
    };
    assert_eq!(
        merge("a: 1\n", "a: 2\n", "a: 3\n").text(&labels),
        "<<<<<<<<< HEAD\na: 2\n=========\na: 3\n>>>>>>>>> topic\n"
    );
}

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

/// Texts of any kind, most of them no valid YAML. The variable MERGE_ROUNDS gives another number of them.
#[test]
fn no_text_stops_the_merge_and_no_new_line_is_lost() {
    const PARTS: [&str; 30] = [
        "a: 1\n",
        "b: 2\n",
        "c:\n",
        "  d: 3\n",
        "  e: |\n",
        "    text\n",
        "    more\n",
        "- x\n",
        "- y: 1\n",
        "  z: 2\n",
        "\n",
        "# one\n",
        "  # two\n",
        "a: [1, 2]\n",
        "f: {g: 1}\n",
        "---\n",
        "...\n",
        "a: &q 1\n",
        "b: *q\n",
        "\r\n",
        "\t",
        "'",
        "? k\n: v\n",
        "{{ if }}\n",
        "- - 1\n",
        "<<: *q\n",
        "!!str ",
        "ä: ö\n",
        "%TAG\n",
        "\u{feff}",
    ];
    let rounds = std::env::var("MERGE_ROUNDS")
        .ok()
        .and_then(|rounds| rounds.parse().ok());
    let mut numbers = Numbers(5);
    for round in 0..rounds.unwrap_or(4000) {
        let is_plain = round % 2 == 0;
        let kinds = if is_plain { 15 } else { PARTS.len() };
        let base: Vec<&str> = (0..numbers.below(12)).map(|_| PARTS[numbers.below(kinds)]).collect();
        let mut change = || {
            let mut parts = base.clone();
            for _ in 0..1 + numbers.below(3) {
                let at = numbers.below(parts.len() + 1);
                match numbers.below(3) {
                    0 => parts.insert(at, PARTS[numbers.below(kinds)]),
                    1 if at < parts.len() => drop(parts.remove(at)),
                    _ if at < parts.len() => parts[at] = PARTS[numbers.below(kinds)],
                    _ => {}
                }
            }
            parts.concat()
        };
        let (ours, theirs) = (change(), change());
        let base = base.concat();
        let merged = merge(&base, &ours, &theirs);
        if merged.way == Way::Nothing {
            let [one, two] = [Side::Ours, Side::Theirs].map(|side| merged.decided(side).replace('\r', ""));
            let is_whole = |found: &str, whole: &str| found.trim() == whole.replace(['\r', '\u{feff}'], "").trim();
            let found = [&one, &two].map(|text| text.replace('\u{feff}', ""));
            assert!(
                is_whole(&found[0], &ours) && is_whole(&found[1], &theirs),
                "{base:?} {ours:?} {theirs:?}"
            );
        }
        let has_note = merged
            .notes
            .iter()
            .any(|note| note.message.contains("only quotes or spaces"));
        for (side, whole) in [(Side::Ours, &ours), (Side::Theirs, &theirs)] {
            let found = merged.decided(side);
            // the mark at the start of a file is no part of its first line
            let new = whole.lines().map(|line| line.trim_start_matches('\u{feff}').trim());
            for line in new.filter(|line| !base.contains(line) && !line.contains(['[', '{'])) {
                assert!(
                    found.contains(line) || has_note,
                    "{line:?} is lost: {base:?} {ours:?} {theirs:?}\n{found}"
                );
            }
        }
    }
}
