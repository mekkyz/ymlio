//! Every input with which a random text broke a promise. The folders have the names of the fuzz targets.

#![allow(clippy::panic, clippy::unwrap_used, reason = "a test may stop at once")]

mod held;

use held::Judge;
use std::path::Path;

const JUDGES: &[Judge] = &[held::OURSELVES];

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
fn a_deleted_entry_changes_nothing_else() {
    each("delete", |input| held::changes::delete(JUDGES, input));
}

#[test]
fn a_merge_has_both_changes_or_a_conflict() {
    each("merge", |input| held::merging::merging(JUDGES, input));
}

#[test]
fn the_code_of_a_template_stays() {
    each("templates", held::templates::templates);
}

#[test]
fn a_repair_makes_the_text_readable_and_nothing_else() {
    each("repairs", held::repairs::repairs);
}
