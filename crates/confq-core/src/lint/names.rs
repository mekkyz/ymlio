//! Findings in `.env` and INI files. A message names the key and never shows a line.

use super::{Finding, Rule};
use crate::settings::Settings;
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
            cure: None,
            line_hash: String::new(),
            line_key: 0,
        });
    };
    if let Some(problem) = tree.problems().first() {
        let at = problem.place.map_or(0, |place| place.offset);
        let (message, fix) = if tree.settings().is_some_and(Settings::is_env) {
            let message = "The quote at the start of this value is never closed, so no program reads what is meant.";
            (message.to_string(), "Add the missing quote.")
        } else {
            (
                format!("The file cannot be read as INI: {}.", problem.message),
                "Repair this line.",
            )
        };
        add(Rule::Syntax, Span::new(at, at + 1), message, fix);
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
    for (span, line) in tree.open_quotes() {
        let message = format!("The quote that opens here is closed on line {line}, where another value starts.");
        add(Rule::Syntax, span, message, "Add the missing quote.");
    }
    for (span, message) in tree.repeated_names() {
        add(Rule::DuplicateKey, span, message, "Delete the one that is wrong.");
    }
    findings.sort_by_key(|finding| finding.place.offset);
    findings
}

/// The text with the same lines, but only with the names in them.
pub(super) fn only_names(tree: &Tree) -> String {
    let below = tree.roots().flat_map(|root| tree.below(root));
    let maps = below.filter(|id| tree.node(*id).is_collection());
    let mut keys: Vec<Span> = maps
        .flat_map(|map| tree.entries(map))
        .map(|(key, _)| tree.node(key).span)
        .collect();
    keys.sort_by_key(|key| key.start);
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
