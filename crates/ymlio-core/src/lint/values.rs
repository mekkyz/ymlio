//! Values in a template that programs read differently than people, and keys that are there twice.

use super::layout::Layout;
use super::likely::is_for_another_language;
use super::{Finding, Rule, check};
use crate::double_keys::DoubleKey;
use crate::lines::{is_first_on_line, line_end, skip_blanks, slice};
use crate::parser::template::{branches, definitions, find_actions};
use crate::template::{is_silent, own_indent};
use crate::text::{Lines, Place, Span, line_start};
use crate::tree::Tree;
use std::collections::HashMap;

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
        is_about_a_value(value.rule) && !is_workflow(value.place) && !around.can_change_value(value.place.offset)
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
    actions: Vec<Span>,
    layout: Layout,
}

#[derive(Clone, Copy, Debug)]
struct Line {
    start: usize,
    /// An action can write the line in another way.
    is_changed: bool,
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
            actions: find_actions(text.as_bytes()),
            layout: Layout::new(text),
        }
    }

    fn line(&mut self, at: usize) -> Line {
        let number = self.lines.line(at);
        if let Some(line) = self.known.get(&number) {
            return *line;
        }
        let (start, end) = (line_start(self.text, at), line_end(self.text, at));
        let content = slice(self.text, start, end);
        let comment = content.split_once('#').map(|(_, comment)| comment);
        let choice = comment.and_then(|comment| comment.split_once('['));
        let line = Line {
            start,
            is_changed: self.is_joined(start, end) || self.layout.is_inside(start),
            is_chosen: choice.is_some_and(|(_, choice)| choice.contains(']')),
        };
        self.known.insert(number, line);
        line
    }

    /// True if an action can change what is at this place, or if it is in an action or a definition.
    fn can_change(&mut self, at: usize) -> bool {
        let next = self
            .definitions
            .partition_point(|definition| definition.start as usize <= at);
        let last = next.checked_sub(1).and_then(|last| self.definitions.get(last));
        last.is_some_and(|last| at < last.end as usize) || self.layout.is_in_action(at) || self.line(at).is_changed
    }

    fn can_change_value(&mut self, at: usize) -> bool {
        let start = self.line(at).start;
        self.can_change(at) || self.layout.goes_on(start)
    }

    /// True if an `if` or the like is on the line, or if an action joins it to what comes before or after it.
    fn is_joined(&self, start: usize, end: usize) -> bool {
        let first = self.actions.partition_point(|action| (action.end as usize) <= start);
        let on_line = self.actions.iter().skip(first);
        let mut on_line = on_line.take_while(|action| (action.start as usize) < end);
        let is_changing = |action: &Span| {
            let content = self.content(action);
            is_silent(content) || removes_blanks_behind(content)
        };
        on_line.any(is_changing)
            || slice(self.text, start, end).trim_start().starts_with("{{-")
            || removes_blanks_behind(slice(self.text, 0, start).trim_end())
            || self.is_joined_below(end)
    }

    /// True if nothing is left of the line break, because actions such as `{{- .x }}` remove it.
    fn is_joined_below(&self, line_end: usize) -> bool {
        const MOST: usize = 100;
        let mut from = line_end;
        let mut is_removed = false;
        // Ansible removes the line break behind {% %}
        let mut can_remove_break = false;
        let first = self
            .actions
            .partition_point(|action| (action.start as usize) < line_end);
        for action in self.actions.iter().skip(first).take(MOST) {
            let content = self.content(action);
            let mut between = slice(self.text, from, action.start as usize);
            if can_remove_break {
                between = between.trim_start_matches('\r');
                between = between.strip_prefix('\n').unwrap_or(between);
            }
            if !between.trim().is_empty() {
                return is_removed;
            }
            is_removed |= ["{{-", "{%-", "{#-"].iter().any(|mark| content.starts_with(mark));
            if !is_removed && between.contains(['\n', '\r']) {
                return false;
            }
            if !is_silent(content) {
                return own_indent(content).is_none_or(|indent| !indent.is_new_line);
            }
            from = action.end as usize;
            is_removed = removes_blanks_behind(content);
            can_remove_break = !content.starts_with("{{");
        }
        is_removed
    }

    fn content(&self, action: &Span) -> &'text str {
        slice(self.text, action.start as usize, action.end as usize)
    }
}

fn removes_blanks_behind(text: &str) -> bool {
    ["-}}", "-%}", "-#}"].iter().any(|end| text.ends_with(end))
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
    let breakers = breakers(text, &around.actions);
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

/// The actions that can end a map, with the spaces in front of what they write. `None` if they are not known.
fn breakers(text: &str, actions: &[Span]) -> Vec<(usize, Option<usize>)> {
    let mut breakers = Vec::new();
    // the end of the actions that nothing but blanks comes before on their line
    let mut first_end = 0;
    for action in actions {
        let start = action.start as usize;
        let content = slice(text, start, action.end as usize);
        let is_first = is_first_on_line(text, start) || first_end > 0 && skip_blanks(text, first_end) == start;
        if is_first {
            first_end = action.end as usize;
        }
        let word = content.trim_start_matches(['{', '%', '-', '+', ' ']);
        if ["break", "continue"].iter().any(|leave| word.starts_with(leave)) {
            breakers.push((start, None));
        } else if !is_silent(content) && (is_first || content.contains("indent")) {
            // a line with --- can be at the start of a line
            let spaces = own_indent(content).map(|indent| indent.spaces);
            breakers.push((start, spaces.filter(|spaces| *spaces > 0)));
        }
    }
    breakers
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
