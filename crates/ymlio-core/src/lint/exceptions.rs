//! Comments that disable a rule, such as `# ymlio: ignore boolean-word`.

use super::{AnyRule, Finding, rule_named};
use crate::problem::{Problem, Result};
use crate::tree::{Comment, Tree};
use crate::{lint, schema};
use std::collections::HashMap;
use std::str::FromStr;

#[derive(Debug)]
pub(super) struct Exceptions<Rule> {
    file: Vec<Rule>,
    lines: HashMap<usize, Vec<Rule>>,
}

impl<Rule: AnyRule> Exceptions<Rule> {
    pub(super) fn allows(&self, finding: &Finding<Rule>) -> bool {
        let is_allowed_there = |rules: &Vec<Rule>| rules.contains(&finding.rule);
        is_allowed_there(&self.file) || self.lines.get(&finding.place.line).is_some_and(is_allowed_there)
    }

    /// A wrong rule name is ignored if the text has a mistake, which is reported first.
    pub(super) fn read(tree: &Tree) -> Result<Exceptions<Rule>> {
        let mut exceptions = Exceptions {
            file: Vec::new(),
            lines: HashMap::new(),
        };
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
                let rules = match read_rules::<Rule>(&names) {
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

/// `None` for any other comment.
fn names_after_mark(comment: &str) -> Option<Vec<&str>> {
    let rest = comment.trim_start().strip_prefix("ymlio:")?;
    let rest = rest.trim_start().strip_prefix("ignore")?;
    let is_between = |letter: char| letter.is_whitespace() || letter == ',';
    (rest.is_empty() || rest.starts_with(is_between))
        .then(|| rest.split(is_between).filter(|name| !name.is_empty()).collect())
}

fn read_rules<Rule: AnyRule>(names: &[&str]) -> Result<Vec<Rule>> {
    if names.is_empty() {
        let rules: Vec<_> = Rule::RULES.iter().map(ToString::to_string).collect();
        let message = format!(
            "the name of a rule is missing after ignore, the rules are {}",
            rules.join(", ")
        );
        return Err(Problem::new("no-such-rule", message, "write the rule after ignore"));
    }
    // a comment can be for lint or for validate
    let is_of_others = |name: &&&str| lint::Rule::from_str(name).is_ok() || schema::Rule::from_str(name).is_ok();
    let rule = |name: &&str| {
        rule_named(name).map(Some).or_else(|problem| match is_of_others(&name) {
            true => Ok(None),
            false => Err(problem),
        })
    };
    names.iter().filter_map(|name| rule(name).transpose()).collect()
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
