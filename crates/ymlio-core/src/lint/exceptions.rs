//! Comments that disable a rule, such as `# ymlio: ignore boolean-word`.

use super::{Finding, Rule};
use crate::problem::{Problem, Result};
use crate::tree::{Comment, TokenKind, Tree};
use std::collections::HashMap;

#[derive(Debug, Default)]
pub(super) struct Exceptions {
    file: Vec<Rule>,
    lines: HashMap<usize, Vec<Rule>>,
}

impl Exceptions {
    pub(super) fn allows(&self, tree: &Tree, finding: &Finding) -> bool {
        let is_allowed_there = |rules: &Vec<Rule>| rules.contains(&finding.rule);
        let is_allowed_on = |line| self.lines.get(&line).is_some_and(is_allowed_there);
        is_allowed_there(&self.file) || (first_line(tree, finding)..=finding.place.line).any(is_allowed_on)
    }

    /// A wrong rule name is ignored if the text has a mistake, which is reported first.
    pub(super) fn read(tree: &Tree) -> Result<Exceptions> {
        let mut exceptions = Exceptions::default();
        if !tree.text().contains("ymlio:") {
            return Ok(exceptions);
        }
        let line = |comment: &Comment| tree.place(comment.span.start).line;
        let comments: Vec<_> = tree.comments().map(|comment| (line(&comment), comment)).collect();
        let lines_below = lines_below(&comments);
        for ((_, comment), line_below) in comments.iter().zip(lines_below) {
            for mut names in tree.raw(comment.span).split('#').filter_map(names_after_mark) {
                let is_for_file = names.first() == Some(&"file");
                if is_for_file {
                    names.remove(0);
                }
                let rules = match read_rules(&names) {
                    Ok(rules) => rules,
                    Err(_) if !tree.problems().is_empty() => continue,
                    Err(problem) => return Err(problem.at(tree.place(comment.span.start))),
                };
                if is_for_file {
                    exceptions.file.extend(rules);
                } else {
                    exceptions.lines.entry(line_below).or_default().extend(rules);
                }
            }
        }
        Ok(exceptions)
    }
}

/// No comment can be in the text of an item, so for this rule it counts from the dash of the item on.
fn first_line(tree: &Tree, finding: &Finding) -> usize {
    let line = finding.place.line;
    if finding.rule != Rule::ListInText {
        return line;
    }
    let tokens = tree.tokens();
    let behind = tokens.partition_point(|token| token.span.start as usize <= finding.place.offset);
    let mut before = tokens.get(..behind).unwrap_or_default().iter().rev();
    let dash = before.find(|token| token.kind == TokenKind::Dash);
    dash.map_or(line, |dash| tree.line(dash.span.start))
}

/// `None` for any other comment.
fn names_after_mark(comment: &str) -> Option<Vec<&str>> {
    let rest = comment.trim_start().strip_prefix("ymlio:")?;
    let rest = rest.trim_start().strip_prefix("ignore")?;
    let is_between = |letter: char| letter.is_whitespace() || letter == ',';
    (rest.is_empty() || rest.starts_with(is_between))
        .then(|| rest.split(is_between).filter(|name| !name.is_empty()).collect())
}

fn read_rules(names: &[&str]) -> Result<Vec<Rule>> {
    if names.is_empty() {
        let rules = Rule::ALL.map(Rule::name).join(", ");
        let message = format!("the name of a rule is missing after ignore, the rules are {rules}");
        return Err(Problem::new("no-such-rule", message, "write the rule after ignore"));
    }
    names.iter().map(|name| name.parse()).collect()
}

/// The line that each comment is about: its own, or the one below a block of comments.
fn lines_below(comments: &[(usize, Comment)]) -> Vec<usize> {
    let mut lines = Vec::with_capacity(comments.len());
    // line and result of the comment after this one
    let mut next = None;
    for (line, comment) in comments.iter().rev() {
        let below = match next {
            _ if !comment.has_own_line => *line,
            Some((next_line, below)) if next_line == line + 1 => below,
            _ => line + 1,
        };
        next = comment.has_own_line.then_some((*line, below));
        lines.push(below);
    }
    lines.reverse();
    lines
}
