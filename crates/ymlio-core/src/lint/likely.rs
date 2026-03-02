//! Finds what is probably a mistake in a template, although it has not run.

use super::layout::{Layout, can_write_lines, without_comment};
use super::{Finding, Rule, sentence};
use crate::lines::{line_end, skip_blanks, slice};
use crate::parser::template::find_actions;
use crate::parser::ways::{Written, ways_to};
use crate::parser::{Options, Templates, parse_with};
use crate::problem::Problem;
use crate::template::first_ruby_action;
use crate::text::{line_start, offset};
use crate::tree::Tree;

/// The first mistake if it is there on every way through the template. In doubt there is none.
pub(super) fn mistake(template: &Tree) -> Option<Finding> {
    let text = template.text();
    let problem = template.problems().first()?;
    let mut place = problem.place?;
    let (mut message, mut fix) = in_words(problem)?;
    if is_for_another_language(text) || is_stopping(line_at(text, place.offset)) {
        return None;
    }
    let ways = ways_to(text, place.offset)?;
    if let Some(dash) = glued_dash(text, problem.code, place.offset) {
        if !is_key(line_at(text, dash)) {
            return None;
        }
        place = template.place(offset(dash));
        (message, fix) = ("a space is missing after the dash", "add it");
    }
    ways.iter().all(is_wrong).then(|| Finding {
        rule: Rule::Syntax,
        place,
        end: place,
        message: message.into(),
        fix: sentence(fix),
        meant: None,
        needs_quotes: false,
        line_hash: String::new(),
        line_key: 0,
    })
}

/// The place behind the dash of `-name: A` on this line or the one above, if the mistake is there and not in the spaces.
fn glued_dash(text: &str, code: &str, at: usize) -> Option<usize> {
    let most = match code {
        "wrong-indentation" | "missing-dash" | "unexpected-dash" => 2,
        "missing-colon" | "key-over-lines" => 1,
        _ => return None,
    };
    let starts = std::iter::successors(Some(line_start(text, at)), |start| {
        Some(line_start(text, start.checked_sub(1)?))
    });
    let has_text = |start: &usize| {
        let line = line_at(text, *start);
        !line.is_empty() && !line.starts_with(['#', '{'])
    };
    let is_glued = |start: &usize| {
        let rest = line_at(text, *start).strip_prefix('-');
        rest.is_some_and(|rest| rest.starts_with(char::is_alphabetic))
    };
    let start = starts.filter(has_text).take(most).find(is_glued)?;
    Some(skip_blanks(text, start) + 1)
}

fn is_key(line: &str) -> bool {
    line.contains(": ") || line.ends_with(':')
}

/// True if the first mistake is on the line, and nothing that an action writes can make it right.
fn is_wrong(written: &Written) -> bool {
    let options = Options {
        templates: Templates::Always,
        most_problems: 1,
        ..Options::default()
    };
    let text = &written.text;
    let tree = parse_with(text, options);
    let problem = tree.problems().first();
    problem.is_some_and(|problem| {
        let place = problem.place.map_or(text.len(), |place| place.offset);
        line_start(text, place) == line_start(text, written.at) && !can_fit(text, problem, place)
    })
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

/// Rails, Handlebars, Mustache, Hugo, Django and Liquid have blocks that are not known here. Some of Jinja move their text.
pub(super) fn is_for_another_language(text: &str) -> bool {
    const MOVING: [&str; 13] = [
        "raw",
        "filter",
        "call",
        "extends",
        "endset",
        "include",
        "load",
        "comment",
        "verbatim",
        "unless",
        "ifchanged",
        "case",
        "capture",
    ];
    let is_moving = |action: &str| {
        let inside = action.get(2..).unwrap_or_default();
        let word = inside.trim_start_matches(['-', '+']).trim_start();
        let is_comment = action.starts_with("{#") || word.starts_with("/*");
        let first = word.split(|letter: char| !letter.is_ascii_alphabetic()).next();
        !is_comment
            && (inside.starts_with(['/', '<', '>', '%'])
                || action.starts_with("{%") && first.is_some_and(|word| MOVING.contains(&word)))
    };
    let mut actions = find_actions(text.as_bytes()).into_iter();
    // marks that some programs use so that {{ }} stays
    let has_own_marks = ["{=", "{!"].iter().any(|mark| text.contains(mark));
    has_own_marks
        || first_ruby_action(text).is_some()
        || actions.any(|span| is_moving(slice(text, span.start as usize, span.end as usize)))
}

/// True for an action that only stops the template with a message.
fn is_stopping(line: &str) -> bool {
    line.contains("required ") || line.contains("{{ fail ") || line.contains("{{- fail ")
}

/// Without the blanks around it.
fn line_at(text: &str, at: usize) -> &str {
    slice(text, line_start(text, at), line_end(text, at)).trim()
}

/// True if the line can be right because of what an action writes.
fn can_fit(text: &str, problem: &Problem, at: usize) -> bool {
    let line = without_comment(line_at(text, at));
    let start = line_start(text, at);
    let layout = Layout::new(text);
    let starts_with_action = line.starts_with("{{");
    if layout.is_inside(start) || starts_with_action && can_write_lines(line) || is_placeholder(line) {
        return true;
    }
    match problem.code {
        "tab" | "unclosed-quote" => false,
        "no-space-after-colon" => {
            // a value of a chart hardly ever starts with a line break, a variable or a text can
            let mut actions = line.split(":{{").skip(1).map(str::trim_start);
            line.contains(":{%") || actions.any(|action| !is_simple_value(action) || can_write_lines(action))
        }
        // the colon can come from an action that is joined to the line
        "missing-colon" | "key-over-lines" => starts_with_action || line.contains("{{-"),
        "wrong-indentation" | "missing-dash" | "unexpected-dash" => {
            let is_moved = problem.code == "wrong-indentation";
            let is_entry = line.starts_with("- ") || is_key(line);
            // the message about the first line of a map comes from the lines below it
            let is_about_below = problem.message.contains("the lines below it have");
            is_moved && !is_entry
                || layout.is_unclear(start)
                || is_about_below && layout.is_unclear_somewhere()
                || layout.is_directly_below_written(start)
        }
        // other marks than {{ }} can be set
        _ => line.contains("{{") || line.contains("[[") || layout.is_unclear(start),
    }
}

fn is_simple_value(action: &str) -> bool {
    let names = [".Values.", ".Release.", ".Chart."];
    names.iter().any(|start| action.starts_with(start))
}

/// Such as `<volumes>` or `VOLUMES_PLACEHOLDER`, which another program replaces.
fn is_placeholder(line: &str) -> bool {
    line.starts_with(['<', '@', '$', '%']) || line.chars().all(|letter| letter.is_uppercase() || letter == '_')
}
