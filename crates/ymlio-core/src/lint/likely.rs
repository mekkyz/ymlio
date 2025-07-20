//! Finds what is probably a mistake in a template, although it has not run.

use super::{Finding, Rule, check, sentence};
use crate::double_keys::DoubleKey;
use crate::lines::{is_first_on_line, line_end, lines, next_line, slice};
use crate::parser::template::{Others, branches, definitions, find_actions, has_block, one_way_to};
use crate::parser::{Options, Templates, parse_with};
use crate::problem::Problem;
use crate::template::is_silent;
use crate::text::{Lines, Place, Span, line_start};
use crate::tree::{TokenKind, Tree};
use std::collections::HashMap;

/// The first mistake if it is there on every way through the template. In doubt there is none.
pub(super) fn mistake(template: &Tree) -> Option<Finding> {
    let text = template.text();
    let problem = template.problems().first()?;
    let place = problem.place?;
    let (message, fix) = in_words(problem)?;
    if is_for_another_language(text) || is_joined(text, place.offset) || can_fit(template, problem, place) {
        return None;
    }
    let is_there =
        |others| one_way_to(text, place.offset, others).is_some_and(|way| first_line(&way) == Some(place.line));
    let ways = [Others::First, Others::Else, Others::Same];
    ways.into_iter().all(is_there).then(|| Finding {
        rule: Rule::Syntax,
        place,
        end: place,
        message: message.into(),
        fix: sentence(fix),
        line_hash: String::new(),
    })
}

/// Values that programs read differently, if the template can be read and no action can change them.
pub(super) fn values(template: &Tree) -> Vec<Finding> {
    let text = template.text();
    if !template.problems().is_empty() || is_for_another_language(text) {
        return Vec::new();
    }
    let mut around = Around::new(text);
    // the jobs of a workflow can come from an action
    let is_workflow = |place: Place| place.column == 1 && slice(text, place.offset, text.len()).starts_with("on:");
    let mut values = check(template);
    values.retain(|value| {
        is_about_a_value(value.rule) && !is_workflow(value.place) && !around.can_change(value.place.offset)
    });
    for value in &mut values {
        // the usual message shows the value, which could be a password
        value.message = value.rule.summary().into();
        value.fix = value.rule.explanation().into();
    }
    values.append(&mut double_keys(template, &mut around));
    values.sort_by_key(|value| value.place.offset);
    values
}

/// What is known about the lines of a template. Each line is looked at only once, because it can be very long.
struct Around<'text> {
    text: &'text str,
    lines: Lines,
    known: HashMap<usize, Line>,
    definitions: Vec<Span>,
}

#[derive(Clone, Copy, Debug)]
struct Line {
    start: usize,
    is_joined: bool,
    /// conda takes a line only where its comment is true, such as `# [linux]`.
    is_chosen: bool,
}

impl<'text> Around<'text> {
    fn new(text: &'text str) -> Around<'text> {
        Around {
            text,
            lines: Lines::new(text),
            known: HashMap::new(),
            definitions: definitions(text),
        }
    }

    fn line(&mut self, at: usize) -> Line {
        let number = self.lines.line(at);
        *self.known.entry(number).or_insert_with(|| Line {
            start: line_start(self.text, at),
            is_joined: is_joined(self.text, at),
            is_chosen: line_at(self.text, at).contains("# ["),
        })
    }

    /// True if an action joins the line to another one, or if the place is in a definition.
    fn can_change(&mut self, at: usize) -> bool {
        let next = self
            .definitions
            .partition_point(|definition| definition.start as usize <= at);
        let last = next.checked_sub(1).and_then(|last| self.definitions.get(last));
        last.is_some_and(|last| at < last.end as usize) || self.line(at).is_joined
    }
}

/// Two equal keys in one map if one of them is always there together with the other.
fn double_keys(template: &Tree, around: &mut Around) -> Vec<Finding> {
    let text = template.text();
    let double_keys = template.double_keys();
    if double_keys.is_empty() {
        return Vec::new();
    }
    let branches = branches(text);
    let branch_around = |at: usize| {
        let next = branches.partition_point(|(start, _)| *start <= at);
        next.checked_sub(1).and_then(|last| branches.get(last)?.1)
    };
    let is_always_with = |one: usize, other: usize| {
        branch_around(one).is_none_or(|branch| (branch.start as usize..branch.end as usize).contains(&other))
    };
    let breakers = breakers(template);
    let mut place = around.lines.place(text, 0);
    let mut found = Vec::new();
    for DoubleKey { first, second } in double_keys {
        let span = template.node(second).span;
        let (one, other) = (template.node(first).span.start as usize, span.start as usize);
        let line = around.line(one);
        if !(is_always_with(one, other) || is_always_with(other, one))
            || around.can_change(one)
            || around.can_change(other)
            || line.is_chosen
            || around.line(other).is_chosen
            || can_start_another_map(&breakers, one, other, one - line.start)
        {
            continue;
        }
        place = around.lines.place_behind(text, place, other);
        found.push(Finding {
            rule: Rule::DuplicateKey,
            place,
            end: around.lines.place_behind(text, place, span.end as usize),
            message: format!("The same key is already on line {} in this map", around.lines.line(one)),
            fix: Rule::DuplicateKey.explanation().into(),
            line_hash: String::new(),
        });
    }
    found
}

/// The actions that can end a map: they write lines or leave a loop. With the spaces in front of the lines that they
/// write, `None` if these are not known.
fn breakers(template: &Tree) -> Vec<(usize, Option<usize>)> {
    let text = template.text();
    let actions = find_actions(text.as_bytes()).into_iter();
    let breakers = actions.filter_map(|action| {
        let start = action.start as usize;
        let content = template.raw(action);
        if is_silent(content) {
            let word = content.trim_start_matches(['{', '%', '-', '+', ' ']);
            let leaves = ["break", "continue"].iter().any(|leave| word.starts_with(leave));
            return leaves.then_some((start, None));
        }
        let spaces = content.rsplit_once("indent").and_then(|(_, rest)| {
            let digits = rest.trim_start_matches(['(', ' ']);
            let end = digits
                .find(|letter: char| !letter.is_ascii_digit())
                .unwrap_or(digits.len());
            digits.get(..end).filter(|_| !rest.contains("trim"))?.parse().ok()
        });
        (is_first_on_line(text, start) || content.contains("indent")).then_some((start, spaces))
    });
    breakers.collect()
}

/// True if an action between two keys can end their map, such as one that writes the start of the next item.
fn can_start_another_map(breakers: &[(usize, Option<usize>)], from: usize, to: usize, column: usize) -> bool {
    const MOST: usize = 1000;
    let first = breakers.partition_point(|(start, _)| *start < from);
    let mut between = breakers.iter().skip(first).take_while(|(start, _)| *start < to);
    let is_further_left = |(_, spaces): &(usize, Option<usize>)| spaces.is_none_or(|spaces| spaces < column);
    between.by_ref().take(MOST).any(is_further_left) || between.next().is_some()
}

/// An alias and `{{ }}` can be right in a template, and the same key twice needs a closer look.
fn is_about_a_value(rule: Rule) -> bool {
    !matches!(
        rule,
        Rule::DuplicateKey | Rule::UnknownAlias | Rule::TemplateBraces | Rule::Syntax
    )
}

/// The line of the first mistake.
fn first_line(text: &str) -> Option<usize> {
    let options = Options {
        templates: Templates::Always,
        most_problems: 1,
        ..Options::default()
    };
    let tree = parse_with(text, options);
    Some(tree.problems().first()?.place?.line)
}

/// The message without any text of the file, because it could be a password. `None` for what a template easily causes.
fn in_words(problem: &Problem) -> Option<(&str, &str)> {
    let words = match problem.code {
        "missing-colon" | "key-over-lines" => ("a colon is missing", "write a colon and a space after the key"),
        "no-space-after-colon" => ("a space is missing after the colon", "add it"),
        "no-space-after-dash" => ("a space is missing after the dash", "add it"),
        "equals-sign" => ("there is an equals sign and no colon", "write a colon and a space"),
        "second-colon" => (
            "there is a second colon with a space on this line",
            "put the value in quotes, or start a new line",
        ),
        "quote-in-quotes" | "text-after-value" => (
            "there is more text after the end of the value",
            "check the quotes and brackets on this line",
        ),
        "unclosed-quote" => ("the quote that starts here is not closed", "add the missing quote"),
        "unclosed-bracket" => ("the bracket that starts here is not closed", "add the missing bracket"),
        "missing-comma" => ("a comma is missing on this line", "add it, or put the text in quotes"),
        "missing-dash" | "unexpected-dash" | "wrong-indentation" | "tab" | "extra-bracket" => {
            (problem.message.as_str(), problem.hint.as_str())
        }
        _ => return None,
    };
    Some(words)
}

/// Handlebars, Mustache and Hugo have blocks that are not known here. Some blocks of Jinja change their text or put it
/// somewhere else.
fn is_for_another_language(text: &str) -> bool {
    const MOVING: [&str; 7] = ["raw", "filter", "call", "extends", "endset", "include", "load"];
    find_actions(text.as_bytes()).into_iter().any(|span| {
        let action = slice(text, span.start as usize, span.end as usize);
        let inside = action.get(2..).unwrap_or_default();
        let word = inside.trim_start_matches(['-', '+']).trim_start();
        let is_comment = action.starts_with("{#") || word.starts_with("/*");
        let first = word.split(|letter: char| !letter.is_ascii_alphabetic()).next();
        !is_comment
            && (inside.starts_with(['/', '<', '>', '%'])
                || action.starts_with("{%") && first.is_some_and(|word| MOVING.contains(&word)))
    })
}

/// True if an `if` or the like is on the line, or if an action joins it to another line.
fn is_joined(text: &str, at: usize) -> bool {
    let start = line_start(text, at);
    let line = line_at(text, at);
    let before = slice(text, 0, start).trim_end();
    let below = slice(text, next_line(text, at), text.len()).trim_start();
    let is_joining = |end| before.ends_with(end) || line.contains(end);
    ["-}}", "-%}"].into_iter().any(is_joining)
        || has_block(line)
        || line.starts_with("{{-")
        || is_joining_below(line_at(below, 0))
}

/// An `if` alone on its line leaves the line break behind it.
fn is_joining_below(line: &str) -> bool {
    ["{{-", "{%-"].iter().any(|start| line.starts_with(start))
        && !(is_silent(line)
            && find_actions(line.as_bytes())
                .first()
                .is_some_and(|action| action.end as usize == line.len()))
        && !can_write_lines(line)
}

/// Without the blanks around it.
fn line_at(text: &str, at: usize) -> &str {
    slice(text, line_start(text, at), line_end(text, at)).trim()
}

/// True if the line can be right because of what an action writes, or because a text goes on after an `if`.
fn can_fit(template: &Tree, problem: &Problem, place: Place) -> bool {
    let line = line_at(template.text(), place.offset);
    let starts_with_action = line.starts_with("{{");
    if starts_with_action && can_write_lines(line) || is_placeholder(line) {
        return true;
    }
    let is_moved = problem.code == "wrong-indentation";
    match problem.code {
        "wrong-indentation" | "missing-dash" | "unexpected-dash" => {}
        "tab" | "unclosed-quote" => return false,
        // a value of a chart hardly ever starts with a line break, a variable or a text can
        "no-space-after-colon" => {
            let mut actions = line.split(":{{").skip(1).map(str::trim_start);
            return line.contains(":{%") || actions.any(|action| !is_simple_value(action) || can_write_lines(action));
        }
        "missing-colon" | "key-over-lines" => return starts_with_action,
        _ => return line.contains("{{"),
    }
    if is_moved && !(line.starts_with("- ") || line.contains(": ") || line.ends_with(':')) {
        return true;
    }
    let text = template.text();
    // the message about the first line of a map comes from the lines below it
    let is_about_below = problem.message.contains("the lines below it have");
    let before = slice(text, 0, line_start(text, place.offset));
    if is_unclear(if is_about_below { text } else { before })
        || is_start_cut(slice(text, 0, line_end(text, place.offset)))
    {
        return true;
    }
    let tokens = template.tokens();
    let end = tokens.partition_point(|token| (token.span.start as usize) < place.offset);
    for token in tokens.get(..end).unwrap_or_default().iter().rev() {
        let written = template.raw(token.span);
        match token.kind {
            TokenKind::Space | TokenKind::Break | TokenKind::Comment => {}
            TokenKind::Template if is_silent(written) => {}
            TokenKind::Template => return true,
            _ => {
                let is_from_action = written.starts_with("{{") && can_write_lines(written);
                return can_be_empty(written)
                    || is_moved && (is_from_action || has_block(line_at(text, token.span.start as usize)));
            }
        }
    }
    false
}

fn is_simple_value(action: &str) -> bool {
    [".Values.", ".Release.", ".Chart."]
        .iter()
        .any(|start| action.starts_with(start))
}

/// True if the columns of the lines above are not the ones of the result, or if an action writes keys or items there.
fn is_unclear(before: &str) -> bool {
    let mut is_moved = false;
    before.lines().any(|line| {
        let content = line.trim();
        let is_action = content.starts_with("{{") || content.starts_with("{%");
        let is_moved_here = is_moved && line.starts_with(' ') && !is_action;
        if !content.is_empty() {
            is_moved = content.ends_with("-}}") || content.ends_with("-%}");
        }
        let is_writing = content.starts_with("{{")
            && content.ends_with("}}")
            && !is_silent(content)
            && !content.contains("indent")
            && find_actions(content.as_bytes()).len() == 1;
        is_moved_here || is_writing || is_behind_block(content)
    })
}

/// True for a text such as `{{ end }}  a: 1`, which is further left in the result.
fn is_behind_block(content: &str) -> bool {
    let mut rest = content;
    for action in find_actions(content.as_bytes()) {
        let action = slice(content, action.start as usize, action.end as usize);
        match rest.trim_start().strip_prefix(action) {
            Some(behind) if is_silent(action) => rest = behind,
            _ => break,
        }
    }
    let rest = rest.trim_start();
    rest.len() < content.len() && !(rest.is_empty() || rest.starts_with(['#', '{']))
}

/// Helm removes the spaces at the start of each document, so the first line can be further right than the others.
fn is_start_cut(text: &str) -> bool {
    let is_content = |line: &str| {
        let content = line.trim();
        !(content.is_empty() || ["#", "{{", "{%"].iter().any(|mark| content.starts_with(mark)))
    };
    let mut first = None;
    for line in lines(text) {
        if line.starts_with("---") {
            first = None;
        } else if first.is_none() && is_content(line) {
            first = Some(line);
        }
    }
    first.is_some_and(|line| line.starts_with(' '))
}

/// Such as `{{ ternary nil "[]" .x }}`, where a list can follow below.
fn can_be_empty(action: &str) -> bool {
    action.starts_with("{{") && ["ternary", "nil", "\"\""].iter().any(|word| action.contains(word))
}

/// Such as `<volumes>` or `VOLUMES_PLACEHOLDER`, which another program replaces.
fn is_placeholder(line: &str) -> bool {
    line.starts_with(['<', '@', '$', '%']) || line.chars().all(|letter| letter.is_uppercase() || letter == '_')
}

fn can_write_lines(action: &str) -> bool {
    let words = ["indent", "toYaml", "to_yaml", "to_nice_yaml", "tpl"];
    words.iter().any(|word| action.contains(word))
}
