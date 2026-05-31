//! Every input that once broke a promise. The folders are named after the fuzz targets.

#![allow(clippy::panic, clippy::unwrap_used, reason = "a test may stop at once")]

mod held;
#[cfg(feature = "second-opinion")]
#[path = "held/merging.rs"]
mod merging;

use held::Judge;
use std::path::Path;

const JUDGES: &[Judge] = &[held::OURSELVES, held::SECOND_PARSER];

fn each(name: &str, check: impl Fn(&[u8])) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/found").join(name);
    let mut files: Vec<_> = std::fs::read_dir(&folder)
        .unwrap_or_else(|error| panic!("{}: {error}", folder.display()))
        .map(|file| file.unwrap().path())
        .collect();
    files.sort();
    assert!(!files.is_empty());
    for file in files {
        println!("{}", file.display());
        check(&std::fs::read(&file).unwrap());
    }
}

#[test]
fn data_is_never_lost() {
    each("data", |input| held::data::data(JUDGES, input));
}

#[test]
fn the_circle_closes() {
    each("circle", |input| held::circle::circle(JUDGES, input));
}

#[test]
fn a_new_value_changes_nothing_else() {
    each("set", |input| held::changes::set(JUDGES, input));
}

#[test]
fn a_change_of_an_everyday_file_changes_nothing_else() {
    held::random_files(4000, |input| {
        held::changes::set(JUDGES, input);
        // the second number and the value are only for set
        let text = input
            .windows(held::DIVIDER.len())
            .position(|part| part == held::DIVIDER.as_bytes());
        let text = &input[text.unwrap() + held::DIVIDER.len()..];
        held::changes::delete(JUDGES, &[&input[..1], text].concat());
    });
}

#[test]
fn a_changed_word_changes_only_its_line() {
    held::random_inputs(3000, |input| held::long_texts::long_texts(JUDGES, input));
}

#[test]
fn every_entry_and_any_depth_lead_to_the_right_places() {
    held::random_inputs(5000, held::several::several);
}

#[test]
fn a_deleted_entry_changes_nothing_else() {
    each("delete", |input| held::changes::delete(JUDGES, input));
}

#[cfg(feature = "second-opinion")]
#[test]
fn a_merge_has_the_changes_of_both_sides() {
    each("merge", |input| {
        merging::merging(JUDGES, input);
        merging::known_changes(JUDGES, input);
    });
}

#[test]
fn the_code_of_a_template_stays() {
    each("templates", held::templates::templates);
}

#[test]
fn a_lost_line_of_actions_is_noticed() {
    let text = "a: {b {{/* one */\n  {{ x }}\n  , c: 1}\n{{ x }}\n";
    let tree = ymlio_core::parse(text);
    let path = |target: &held::Target| target.path.to_string().starts_with("a.\"b");
    let value = held::targets(&tree).into_iter().find(path).unwrap().node;
    let is_kept =
        |after: &str| std::panic::catch_unwind(|| held::templates::lines_stay(&tree, value, after, "")).is_ok();
    let right = "a: {? b {{/* one */\n  {{ x }} : 2\n  , c: 1}\n{{ x }}\n";
    assert!(is_kept(text) && is_kept(right));
    for (old, new) in [
        ("\n{{ x }}\n", "\n"),
        ("\n{{ x }}\n", "\n{{ x }} : 2\n"),
        ("  {{ x }} : 2", "  : 2"),
        ("  {{ x }} : 2", "{{ x }} : 2"),
        ("? b ", "b "),
    ] {
        let wrong = right.replacen(old, new, 1);
        assert!(wrong != right && !is_kept(&wrong), "{wrong:?}");
    }
}

#[test]
fn a_repair_makes_the_text_readable_and_nothing_else() {
    each("repairs", held::repairs::repairs);
}
