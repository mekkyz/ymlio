//! Which lines of a template can mean something else, because an action writes the text around them.

use crate::lines::{lines, slice};
use crate::parser::template::find_actions;
use crate::template::{is_silent, own_indent};
use crate::text::Span;

/// What is not known about the lines of a text.
#[derive(Default, Debug)]
pub(super) struct Layout {
    /// The lines that go on in what an action writes. They can also be a part of a text.
    inside: Vec<(usize, usize)>,
    /// Places behind which the columns say nothing sure, up to the next document.
    unclear: Vec<(usize, usize)>,
    /// The lines with nothing but actions that write something.
    written: Vec<usize>,
    /// The lines directly below one of them.
    below_written: Vec<usize>,
    /// The values that go on with what an action writes.
    going_on: Vec<usize>,
    actions: Vec<Span>,
}

/// The last line that can go on.
#[derive(Clone, Copy, Debug)]
struct Open {
    start: usize,
    column: usize,
    /// An action writes it, or its value.
    is_written: bool,
}

/// A line by what is on it.
enum Line {
    /// Nothing that is written.
    Silent,
    /// Only actions. With the column of the text that they write, if it is known.
    Actions(Option<usize>),
    Text,
}

impl Layout {
    pub(super) fn new(text: &str) -> Layout {
        let mut layout = Layout {
            actions: find_actions(text.as_bytes()),
            ..Layout::default()
        };
        let mut at = 0;
        let mut next_action = 0;
        let mut open: Option<Open> = None;
        // the start and the column of the lines inside of what an action writes
        let mut inside: Option<(usize, usize)> = None;
        let mut document = 0;
        let mut unclear = None;
        let mut has_text = false;
        for line in lines(text) {
            let (start, end) = (at, at + line.len());
            at = end;
            let before = layout.actions.get(..next_action).and_then(<[Span]>::last);
            if before.is_some_and(|action| action.end as usize > start) {
                // the line starts inside of an action
                while layout
                    .actions
                    .get(next_action)
                    .is_some_and(|action| (action.start as usize) < end)
                {
                    next_action += 1;
                }
                continue;
            }
            let first_action = next_action;
            while layout
                .actions
                .get(next_action)
                .is_some_and(|action| (action.start as usize) < end)
            {
                next_action += 1;
            }
            let on_line = layout.actions.get(first_action..next_action).unwrap_or_default();
            let content = line.trim();
            let column = line.len() - line.trim_start_matches([' ', '\t']).len();
            if line.starts_with("---") {
                layout.unclear.extend(unclear.take().map(|from| (from, start)));
                layout.inside.extend(inside.take().map(|(from, _)| (from, start)));
                (document, open, has_text) = (start, None, false);
                continue;
            }
            match kind(text, start, end, on_line) {
                _ if content.is_empty() || content.starts_with('#') => {}
                Line::Silent => {}
                Line::Actions(known) => {
                    let written = known.unwrap_or(column);
                    if let Some(open) = open.filter(|open| !open.is_written && written > open.column) {
                        layout.going_on.push(open.start);
                    }
                    if known.is_none() {
                        unclear.get_or_insert(start);
                    }
                    if let Some((from, _)) = inside.filter(|(_, column)| written <= *column) {
                        layout.inside.push((from, start));
                        inside = None;
                    }
                    layout.written.push(start);
                    open = Some(Open {
                        start,
                        column: written,
                        is_written: true,
                    });
                }
                Line::Text => {
                    if !has_text && column > 0 {
                        // Helm removes the spaces at the start of a document
                        unclear = Some(document);
                    }
                    has_text = true;
                    if let Some((from, _)) = inside.filter(|(_, around)| column <= *around) {
                        layout.inside.push((from, start));
                        inside = None;
                    }
                    if open.is_some_and(|open| layout.written.last() == Some(&open.start)) {
                        layout.below_written.push(start);
                    }
                    if let Some(open) = open.filter(|open| open.is_written && column > open.column) {
                        inside = inside.or(Some((start, open.column)));
                        unclear.get_or_insert(start);
                    }
                    let is_written = on_line.last().is_some_and(|action| {
                        let is_last = without_comment(slice(text, action.end as usize, end)).is_empty();
                        let content = slice(text, action.start as usize, action.end as usize);
                        is_last && (can_write_lines(content) || can_be_empty(content))
                    });
                    // no blank is left between `{{-` and the text before it
                    let is_glued = |action: &Span| {
                        let is_open = slice(text, action.start as usize, end).starts_with("{{-");
                        is_open && !slice(text, start, action.start as usize).trim().is_empty()
                    };
                    let is_glued = on_line.last().is_some_and(is_glued);
                    let first = on_line.first();
                    if is_glued || first.is_some_and(|action| starts_with_words(text, start + column, *action, end)) {
                        unclear.get_or_insert(start);
                    }
                    if is_glued {
                        layout.written.push(start);
                    }
                    open = Some(Open {
                        start,
                        column: column + dashes(content),
                        is_written,
                    });
                }
            }
        }
        layout.unclear.extend(unclear.map(|from| (from, text.len() + 1)));
        layout.inside.extend(inside.map(|(from, _)| (from, text.len() + 1)));
        layout
    }

    /// True if the line belongs to what an action writes above it.
    pub(super) fn is_inside(&self, at: usize) -> bool {
        contains(&self.inside, at)
    }

    /// True if the columns up to this place say nothing sure.
    pub(super) fn is_unclear(&self, at: usize) -> bool {
        contains(&self.unclear, at)
    }

    /// True if something in this document is not clear.
    pub(super) fn is_unclear_somewhere(&self) -> bool {
        !self.unclear.is_empty()
    }

    /// True if an action writes the value of this line further on the next lines.
    pub(super) fn goes_on(&self, line_start: usize) -> bool {
        self.going_on.binary_search(&line_start).is_ok()
    }

    /// True if the closest line above that writes something has only actions.
    pub(super) fn is_directly_below_written(&self, line_start: usize) -> bool {
        self.below_written.binary_search(&line_start).is_ok()
    }

    pub(super) fn is_in_action(&self, at: usize) -> bool {
        let next = self.actions.partition_point(|action| action.start as usize <= at);
        let last = next.checked_sub(1).and_then(|last| self.actions.get(last));
        last.is_some_and(|action| at < action.end as usize)
    }
}

fn contains(areas: &[(usize, usize)], at: usize) -> bool {
    let next = areas.partition_point(|(from, _)| *from <= at);
    let last = next.checked_sub(1).and_then(|last| areas.get(last));
    last.is_some_and(|(_, to)| at < *to)
}

fn kind(text: &str, start: usize, end: usize, actions: &[Span]) -> Line {
    let mut from = start;
    let mut writes = false;
    let mut column = Some(usize::MAX);
    for action in actions {
        let (action_start, action_end) = (action.start as usize, action.end as usize);
        if !slice(text, from, action_start).trim().is_empty() {
            return Line::Text;
        }
        let content = slice(text, action_start, action_end);
        if !is_silent(content) {
            writes = true;
            let own = own_indent(content).map(|indent| indent.spaces);
            column = column.zip(own).map(|(column, own)| column.min(own));
        }
        from = action_end;
    }
    if from == start || !without_comment(slice(text, from, end.max(from))).is_empty() {
        return Line::Text;
    }
    if writes { Line::Actions(column) } else { Line::Silent }
}

/// The length of the dashes in front of a key.
fn dashes(content: &str) -> usize {
    let rest = content.trim_start_matches(['-', ' ']);
    let is_key = rest.contains(": ") || without_comment(rest).ends_with(':');
    if is_key && content.starts_with("- ") {
        content.len() - rest.len()
    } else {
        0
    }
}

/// True for a line such as `{{ dash }}name: a`, where the action can write the start of an item.
fn starts_with_words(text: &str, start: usize, action: Span, end: usize) -> bool {
    let behind = slice(text, action.end as usize, end);
    action.start as usize == start && behind.starts_with(|letter: char| letter.is_alphabetic())
}

/// Without a comment and the blanks around it.
pub(super) fn without_comment(text: &str) -> &str {
    let text = text.trim();
    if text.starts_with('#') {
        return "";
    }
    text.split_once(" #").map_or(text, |(before, _)| before.trim_end())
}

pub(super) fn can_write_lines(action: &str) -> bool {
    let words = ["indent", "toYaml", "to_yaml", "to_nice_yaml", "tpl"];
    words.iter().any(|word| action.contains(word))
}

/// Such as `{{ ternary nil "[]" .x }}` and `{{ [] if x }}`, where a list can follow below.
fn can_be_empty(action: &str) -> bool {
    let words = ["ternary", "nil", "\"\"", "''", " if "];
    action.starts_with("{{") && words.iter().any(|word| action.contains(word))
}
