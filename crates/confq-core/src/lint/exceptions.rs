//! Comments that disable a rule, such as `# confq: ignore boolean-word`.

use super::{AnyRule, Finding, rule_named};
use crate::problem::Problem;
use crate::tree::{Comment, TokenKind, Tree};
use crate::{lint, schema};
use std::collections::HashMap;
use std::str::FromStr;

/// The second one is the name before version 1.4.
const MARKS: [&str; 2] = ["confq:", "ymlio:"];

#[derive(Debug)]
pub(super) struct Exceptions<Rule> {
    file: Vec<Rule>,
    lines: HashMap<usize, Vec<Rule>>,
    /// The first wrong name of each comment.
    pub wrong_names: Vec<Problem>,
}

impl<Rule: AnyRule> Exceptions<Rule> {
    pub(super) fn allows(&self, tree: &Tree, finding: &Finding<Rule>) -> bool {
        let is_allowed_there = |rules: &Vec<Rule>| rules.contains(&finding.rule);
        let is_allowed_on = |line| self.lines.get(&line).is_some_and(is_allowed_there);
        let is_allowed_on_line = || (first_line(tree, finding)..=finding.place.line).any(is_allowed_on);
        is_allowed_there(&self.file) || !self.lines.is_empty() && is_allowed_on_line()
    }

    /// The rules in a comment with a wrong name only count if the text has no mistake that they could hide.
    pub(super) fn read(tree: &Tree) -> Exceptions<Rule> {
        let mut exceptions = Exceptions {
            file: Vec::new(),
            lines: HashMap::new(),
            wrong_names: Vec::new(),
        };
        if !MARKS.iter().any(|mark| tree.text().contains(mark)) {
            return exceptions;
        }
        let marks: &[char] = if tree.is_json() {
            &['/', '*', '#', '\n', '\r']
        } else {
            &['#']
        };
        let mut beside = entries_behind(tree);
        let comments: Vec<_> = tree
            .comments()
            .map(|comment| Lines {
                first: tree.line(comment.span.start),
                last: tree.line(comment.span.end),
                is_beside: beside.pop().unwrap_or(false),
                comment,
            })
            .collect();
        let lines_below = lines_below(&comments);
        for (Lines { comment, .. }, line_below) in comments.iter().zip(lines_below) {
            for mut names in tree.raw(comment.span).split(marks).filter_map(names_after_mark) {
                let is_for_file = names.first() == Some(&"file");
                if is_for_file {
                    names.remove(0);
                }
                let (rules, wrong_name) = read_rules(&names);
                if let Some(problem) = wrong_name {
                    let place = tree.place(comment.span.start);
                    exceptions.wrong_names.push(problem.at(place));
                    if !tree.problems().is_empty() {
                        continue;
                    }
                }
                let known = if is_for_file {
                    &mut exceptions.file
                } else {
                    exceptions.lines.entry(line_below).or_default()
                };
                for rule in rules {
                    if !known.contains(&rule) {
                        known.push(rule);
                    }
                }
            }
        }
        exceptions
    }
}

/// A comment and the lines it goes over.
struct Lines {
    first: usize,
    last: usize,
    /// An entry follows on its last line.
    is_beside: bool,
    comment: Comment,
}

/// For each comment, the last one first: does an entry follow on its line? Only JSON has such comments.
fn entries_behind(tree: &Tree) -> Vec<bool> {
    let mut has_entry = false;
    let mut found = Vec::new();
    for token in tree.tokens().iter().rev().filter(|_| tree.is_json()) {
        match token.kind {
            TokenKind::Comment => found.push(has_entry),
            TokenKind::Space => {}
            kind => has_entry = kind != TokenKind::Break,
        }
    }
    found
}

/// No comment can be in a text over several lines, so there it counts from the first line on, and for an item from its dash on.
fn first_line<Rule: AnyRule>(tree: &Tree, finding: &Finding<Rule>) -> usize {
    let line = finding.place.line;
    let tokens = tree.tokens();
    let behind = tokens.partition_point(|token| token.span.start as usize <= finding.place.offset);
    let mut before = tokens.get(..behind).unwrap_or_default().iter().rev();
    let first = match before.clone().next().map(|token| token.kind) {
        _ if finding.rule.is_in_a_text() => before.find(|token| token.kind == TokenKind::Dash),
        Some(TokenKind::Plain | TokenKind::Single | TokenKind::Double) => before.next(),
        Some(TokenKind::BlockText) => before.find(|token| token.kind == TokenKind::BlockHeader),
        _ => None,
    };
    first.map_or(line, |first| tree.line(first.span.start))
}

/// What follows the name in a comment such as `# confq: ignore`. `None` for any other comment.
pub fn behind_mark(comment: &str) -> Option<&str> {
    let comment = comment.trim_start();
    MARKS.iter().find_map(|mark| comment.strip_prefix(mark))
}

/// `None` for any other comment.
fn names_after_mark(comment: &str) -> Option<Vec<&str>> {
    let rest = behind_mark(comment)?;
    let rest = rest.trim_start().strip_prefix("ignore")?;
    let is_between = |letter: char| letter.is_whitespace() || letter == ',';
    (rest.is_empty() || rest.starts_with(is_between))
        .then(|| rest.split(is_between).filter(|name| !name.is_empty()).collect())
}

/// The rules that exist, and the first name that is none.
fn read_rules<Rule: AnyRule>(names: &[&str]) -> (Vec<Rule>, Option<Problem>) {
    if names.is_empty() {
        let rules: Vec<_> = Rule::RULES.iter().map(ToString::to_string).collect();
        let message = format!(
            "the name of a rule is missing after ignore, the rules are {}",
            rules.join(", ")
        );
        let problem = Problem::new("no-such-rule", message, "write the rule after ignore");
        return (Vec::new(), Some(problem));
    }
    // a comment can be for lint or for validate
    let is_of_others = |name: &str| lint::Rule::from_str(name).is_ok() || schema::Rule::from_str(name).is_ok();
    let (mut rules, mut wrong) = (Vec::new(), None);
    for name in names {
        match rule_named(name) {
            Ok(rule) => rules.push(rule),
            Err(_) if is_of_others(name) => {}
            Err(problem) => wrong = wrong.or(Some(problem)),
        }
    }
    (rules, wrong)
}

/// The line that each comment is about: its own, or the one below a block of comments.
fn lines_below(comments: &[Lines]) -> Vec<usize> {
    let mut lines = Vec::with_capacity(comments.len());
    // line and result of the comment after this one
    let mut next = None;
    for comment in comments.iter().rev() {
        let below = match next {
            _ if !comment.comment.has_own_line => comment.first,
            _ if comment.is_beside => comment.last,
            Some((next_line, below)) if next_line == comment.last + 1 => below,
            _ => comment.last + 1,
        };
        next = (comment.comment.has_own_line && !comment.is_beside).then_some((comment.first, below));
        lines.push(below);
    }
    lines.reverse();
    lines
}
