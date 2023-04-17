//! Checks every message word for word. `WRITE_MISTAKES=yes cargo test --test mistakes` updates `mistakes.txt`.
#![allow(clippy::unwrap_used, clippy::string_slice, reason = "a test may panic")]

mod examples_file;

use std::fmt::Write;
use ymlio_core::{Problem, Tree, parse};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mistakes.txt");

fn said(tree: &Tree) -> String {
    let mut said = String::new();
    let mut add = |kind: &str, problems: &[Problem]| {
        for problem in problems {
            let place = problem.place.unwrap();
            writeln!(
                said,
                "-> {kind}{}:{} {}: {}",
                place.line, place.column, problem.code, problem.message
            )
            .unwrap();
            writeln!(said, "   {}", problem.hint).unwrap();
        }
    };
    add("", tree.problems());
    add("", &tree.unknown_aliases());
    add("", &tree.endless_aliases());
    add("", &tree.double_key_problems());
    add("remark ", tree.remarks());
    if said.is_empty() { "-> nothing\n".into() } else { said }
}

#[test]
fn typical_mistakes_are_explained() {
    examples_file::check(FILE, "WRITE_MISTAKES", |text| {
        let tree = parse(text);
        assert!(tree.is_covered(), "{text}");
        said(&tree)
    });
}

#[test]
fn every_message_is_one_sentence_with_a_hint() {
    let texts = examples_file::texts(FILE);
    assert!(texts.len() >= 60);
    for text in texts {
        for problem in parse(&text).problems() {
            assert!(!problem.hint.is_empty(), "no hint: {problem}");
            assert!(
                !problem.message.ends_with('.') && !problem.hint.ends_with('.'),
                "{problem}"
            );
            assert!(
                !problem.message.contains("1 spaces") && !problem.message.contains("1 lines"),
                "{problem}"
            );
        }
    }
}
