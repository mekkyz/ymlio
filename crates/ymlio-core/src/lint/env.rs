//! Findings in a `.env` file. A message names the key and never shows a line.

use super::{Finding, Rule};
use crate::text::{Lines, Span};
use crate::tree::Tree;

pub(super) fn check(tree: &Tree) -> Vec<Finding> {
    let lines = Lines::new(tree.text());
    let mut findings = Vec::new();
    let mut add = |rule, span: Span, message: String, fix: &str| {
        let place = |at: u32| lines.place(tree.text(), at as usize);
        findings.push(Finding {
            rule,
            place: place(span.start),
            end: place(span.end),
            message,
            fix: fix.into(),
            line_hash: String::new(),
        });
    };
    if let Some(problem) = tree.problems().first() {
        let at = problem.place.map_or(0, |place| place.offset);
        let message = "The quote at the start of this value is never closed, so no program reads what is meant.";
        add(
            Rule::Syntax,
            Span::new(at, at + 1),
            message.into(),
            "Add the missing quote.",
        );
    }
    for span in tree.useless_lines() {
        let line = tree.raw(span);
        let is_conflict = ["<<<<<<<", "=======", ">>>>>>>"]
            .iter()
            .any(|mark| line.starts_with(mark));
        let (message, fix) = if is_conflict {
            (
                "This line is left from a merge conflict.",
                "Keep one of the two sides and delete the marks.",
            )
        } else {
            (
                "No program finds a name and a value in this line.",
                "Write NAME=value, or put a # in front of it.",
            )
        };
        add(Rule::Syntax, span, message.into(), fix);
    }
    for double in tree.double_keys() {
        let (first, second) = (tree.node(double.first).span, tree.node(double.second).span);
        let line = lines.place(tree.text(), first.start as usize).line;
        let name = tree.value(double.second);
        let message = format!("{name} is there already on line {line}, and programs take the last one.");
        add(Rule::DuplicateKey, second, message, "Delete the one that is wrong.");
    }
    findings.sort_by_key(|finding| finding.place.offset);
    findings
}

/// The text with the same lines, but only with the names in them.
pub(super) fn only_names(tree: &Tree) -> String {
    let keys = tree
        .roots()
        .flat_map(|root| tree.entries(root))
        .map(|(key, _)| tree.node(key).span);
    let mut names = String::new();
    let mut at = 0;
    let breaks = |start: usize, end: usize| {
        let text = tree.text().get(start..end).unwrap_or_default();
        text.chars()
            .filter(|letter| matches!(letter, '\n' | '\r'))
            .collect::<String>()
    };
    for key in keys {
        names += &breaks(at, key.start as usize);
        names += tree.raw(key);
        at = key.end as usize;
    }
    names + &breaks(at, tree.text().len())
}
