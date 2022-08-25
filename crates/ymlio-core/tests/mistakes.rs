//! Typical mistakes of people with the exact words that they get to see. After a wanted change of the words,
//! `WRITE_MISTAKES=yes cargo test --test mistakes` writes the new ones into `mistakes.txt`, to be read again.
#![allow(clippy::unwrap_used, clippy::string_slice, reason = "a test may panic")]

use std::fmt::Write;
use ymlio_core::{Problem, Tree, parse};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mistakes.txt");

/// Characters that nobody can see are written as `<TAB>` and `<U+00A0>` in the file.
fn text_of(written: &str) -> String {
    let mut text = written.replace("<TAB>", "\t").replace("<NBSP>", "<U+00A0>");
    while let Some(start) = text.find("<U+") {
        let end = start + text[start..].find('>').unwrap();
        let character = u32::from_str_radix(&text[start + 3..end], 16).unwrap();
        text.replace_range(start..=end, &char::from_u32(character).unwrap().to_string());
    }
    text
}

/// The parts of the file, each starts with a line such as `=== title`.
fn cases(file: &str) -> impl Iterator<Item = &str> {
    file.trim_start_matches("=== ").split("\n=== ")
}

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
    let file = std::fs::read_to_string(FILE).unwrap();
    let mut written = String::new();
    let mut count = 0;
    for case in cases(&file) {
        let (title, rest) = case.split_once('\n').unwrap();
        let text = rest.split("\n-> ").next().unwrap().trim_end_matches('\n').to_string() + "\n";
        let yaml = text_of(&text);
        let tree = parse(&yaml);
        assert!(tree.is_covered(), "{title}");
        write!(written, "=== {title}\n{text}{}", said(&tree)).unwrap();
        count += 1;
    }
    assert!(count >= 60);
    if std::env::var_os("WRITE_MISTAKES").is_some() {
        std::fs::write(FILE, &written).unwrap();
    }
    for (found, expected) in cases(&written).zip(cases(&file)) {
        assert_eq!(found, expected);
    }
}

#[test]
fn every_message_is_one_sentence_with_a_hint() {
    let file = std::fs::read_to_string(FILE).unwrap();
    for case in cases(&file) {
        let yaml = text_of(case.split("\n-> ").next().unwrap().split_once('\n').unwrap().1);
        for problem in parse(&yaml).problems() {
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
