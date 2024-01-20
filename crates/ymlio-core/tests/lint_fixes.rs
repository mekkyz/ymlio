//! The small edits that get rid of a finding.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a test may panic")]

use ymlio_core::lint::{Rule, exception, fixes, lint};
use ymlio_core::{apply, parse};

fn first_with(text: &str, rule: Rule) -> ymlio_core::lint::Finding {
    let mut findings = lint(text.as_bytes(), &[]).unwrap().findings;
    findings.retain(|finding| finding.rule == rule);
    assert!(!findings.is_empty(), "{text:?} has no {rule}");
    findings.swap_remove(0)
}

/// The titles, each with the text after it.
fn repaired(text: &str, rule: Rule) -> Vec<(String, String)> {
    let fixes = fixes(&parse(text), &first_with(text, rule));
    let after = |fix: ymlio_core::lint::Fix| (fix.title, apply(text, &fix.edits).unwrap());
    fixes.into_iter().map(after).collect()
}

fn expect(rule: Rule, text: &str, expected: &[(&str, &str)]) {
    let found = repaired(text, rule);
    let found: Vec<_> = found
        .iter()
        .map(|(title, text)| (title.as_str(), text.as_str()))
        .collect();
    assert_eq!(found, expected, "{text:?}");
}

#[test]
fn words_and_numbers_are_put_in_quotes_or_written_clearly() {
    expect(
        Rule::BooleanWord,
        "a: no # ü\nb: yes\n",
        &[
            ("Write \"no\" in quotes", "a: \"no\" # ü\nb: yes\n"),
            ("Write false", "a: false # ü\nb: yes\n"),
        ],
    );
    expect(
        Rule::BooleanWord,
        "- ON\r\n",
        &[("Write \"ON\" in quotes", "- \"ON\"\r\n"), ("Write true", "- true\r\n")],
    );
    expect(
        Rule::BooleanWord,
        "{no: 1}\n",
        &[("Write \"no\" in quotes", "{\"no\": 1}\n")],
    );
    expect(
        Rule::LostZero,
        "version: 3.10\n",
        &[("Write \"3.10\" in quotes", "version: \"3.10\"\n")],
    );
    expect(
        Rule::LeadingZero,
        "zip: -01234\n",
        &[
            ("Write \"-01234\" in quotes", "zip: \"-01234\"\n"),
            ("Write -1234", "zip: -1234\n"),
        ],
    );
    expect(
        Rule::LeadingZero,
        "- 00\n",
        &[("Write \"00\" in quotes", "- \"00\"\n"), ("Write 0", "- 0\n")],
    );
    expect(
        Rule::LeadingZero,
        "a: 00.5\n",
        &[("Write \"00.5\" in quotes", "a: \"00.5\"\n"), ("Write 0.5", "a: 0.5\n")],
    );
    expect(
        Rule::Base60,
        "ports: [22:22]\n",
        &[("Write \"22:22\" in quotes", "ports: [\"22:22\"]\n")],
    );
    expect(
        Rule::NumberOrText,
        "a: 1e3\n",
        &[
            ("Write \"1e3\" in quotes", "a: \"1e3\"\n"),
            ("Write 1.0e+3", "a: 1.0e+3\n"),
        ],
    );
    expect(
        Rule::RoundedNumber,
        "id: &a 12345678901234567890\nb: *a\n",
        &[(
            "Write \"12345678901234567890\" in quotes",
            "id: &a \"12345678901234567890\"\nb: *a\n",
        )],
    );
}

#[test]
fn colors_aliases_and_braces_are_put_in_quotes() {
    expect(
        Rule::LostColor,
        "color:   #ff8800  \nb: 1\n",
        &[("Write \"#ff8800\" in quotes", "color:   \"#ff8800\"  \nb: 1\n")],
    );
    expect(Rule::LostColor, "- #fff", &[("Write \"#fff\" in quotes", "- \"#fff\"")]);
    expect(
        Rule::UnknownAlias,
        "files: *.js\n",
        &[("Write \"*.js\" in quotes", "files: \"*.js\"\n")],
    );
    expect(
        Rule::TemplateBraces,
        "- name: {{ item }}\n  b: 1\n",
        &[("Write \"{{ item }}\" in quotes", "- name: \"{{ item }}\"\n  b: 1\n")],
    );
    expect(
        Rule::TemplateBraces,
        "a: {{ \"b\" }}\n",
        &[("Write \"{{ \"b\" }}\" in quotes", "a: '{{ \"b\" }}'\n")],
    );
}

#[test]
fn every_place_of_an_invisible_character_is_repaired() {
    expect(
        Rule::InvisibleCharacter,
        "a: x\u{200b}y\u{200b}z\nb: \u{200b}c\n",
        &[("Delete 2 invisible characters", "a: xyz\nb: \u{200b}c\n")],
    );
    expect(
        Rule::InvisibleCharacter,
        "name\u{a0}x: 1\n",
        &[("Write a normal space", "name x: 1\n")],
    );
    expect(
        Rule::InvisibleCharacter,
        "a:\n\u{a0}\u{a0}b: 1\n",
        &[("Write 2 normal spaces", "a:\n  b: 1\n")],
    );
    expect(
        Rule::InvisibleCharacter,
        "a: 1\u{7}\n",
        &[("Delete the invisible character", "a: 1\n")],
    );
}

#[test]
fn what_only_a_person_can_know_is_not_offered() {
    expect(Rule::DuplicateKey, "a: 1\na: 2\n", &[]);
    expect(Rule::Syntax, "a: [1\n", &[]);
}

fn allowed(text: &str, rule: Rule) -> Option<String> {
    let edit = exception(&parse(text), &first_with(text, rule))?;
    Some(apply(text, &[edit]).unwrap())
}

#[test]
fn a_comment_allows_a_finding() {
    let cases = [
        (Rule::BooleanWord, "a: no\n", "a: no # ymlio: ignore boolean-word\n"),
        (
            Rule::BooleanWord,
            "a: no  \r\nb: 1\r\n",
            "a: no # ymlio: ignore boolean-word  \r\nb: 1\r\n",
        ),
        (Rule::BooleanWord, "a: no # x", "a: no # x # ymlio: ignore boolean-word"),
        (
            Rule::LostZero,
            "versions: [no, 3.10] # ymlio: ignore boolean-word\n",
            "versions: [no, 3.10] # ymlio: ignore boolean-word, lost-zero\n",
        ),
        (
            Rule::LostZero,
            "version: 3.10 # ymlio: ignore file boolean-word\n",
            "version: 3.10 # ymlio: ignore file boolean-word # ymlio: ignore lost-zero\n",
        ),
        (Rule::LostColor, "a: #fff\n", "a: #fff # ymlio: ignore lost-color\n"),
        (
            Rule::DuplicateKey,
            "a: 1\na: 2\n",
            "a: 1\na: 2 # ymlio: ignore duplicate-key\n",
        ),
        (
            Rule::DuplicateKey,
            "b:\n  a: 1\n  a: |\n    x\n",
            "b:\n  a: 1\n  a: | # ymlio: ignore duplicate-key\n    x\n",
        ),
        (
            Rule::DuplicateKey,
            "b:\r\n  a: 1\r\n  a: \"x\r\n    y\"\r\n",
            "b:\r\n  a: 1\r\n  # ymlio: ignore duplicate-key\r\n  a: \"x\r\n    y\"\r\n",
        ),
    ];
    for (rule, text, expected) in cases {
        assert_eq!(allowed(text, rule).as_deref(), Some(expected));
    }
}

#[test]
fn a_comment_is_not_offered_where_it_does_not_help() {
    assert_eq!(allowed("a: |\n  x\u{200b}y\n  z\n", Rule::InvisibleCharacter), None);
    assert_eq!(allowed("a: *b\n", Rule::UnknownAlias), None);
    assert_eq!(allowed("a: [1\n", Rule::Syntax), None);
}
