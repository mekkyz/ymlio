//! A small change that may repair a text.

use super::page::{Inside, Line, Page};
use crate::change::Edit;
use crate::find::plural;
use crate::lines::spaces;
use crate::problem::Problem;
use crate::text::Span;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Stands in a hint for the number of a line, see [`Attempt::name_line`].
pub(super) const LINE: &str = "<line>";

/// Finds a mistake in a line and repairs it.
type Repair = Rc<dyn Fn(&Line) -> Option<Attempt>>;

#[derive(Clone)]
pub(super) struct Attempt {
    /// The place of the mistake.
    pub at: usize,
    /// The code of the mistake, taken from the parser if it has one.
    pub code: &'static str,
    pub message: String,
    pub hint: String,
    /// How unlikely the change is. Only the order matters.
    pub cost: u32,
    /// The offsets of the lines that the hint names.
    pub lines: Vec<usize>,
    changes: Vec<Edit>,
    moves: Vec<Move>,
    /// Set if the same mistake is repaired on all lines.
    everywhere: Option<Repair>,
}

/// Lines that move to another column. The edits are only computed when needed.
#[derive(Clone, Copy, Debug)]
pub(super) struct Move {
    pub first: usize,
    pub last: usize,
    pub from: usize,
    pub to: usize,
}

impl Attempt {
    pub(super) fn new(
        at: usize,
        code: &'static str,
        cost: u32,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Attempt {
        Attempt {
            at,
            code,
            message: message.into(),
            hint: hint.into(),
            cost,
            lines: Vec::new(),
            changes: Vec::new(),
            moves: Vec::new(),
            everywhere: None,
        }
    }

    /// The offset of the line for the next [`LINE`] in the hint. Its number in the whole text is only known at the end.
    pub(super) fn name_line(mut self, at: usize) -> Attempt {
        self.lines.push(at);
        self
    }

    pub(super) fn move_lines(mut self, lines: Move) -> Attempt {
        self.moves.push(lines);
        self
    }

    pub(super) fn edits(&self, page: &Page) -> Vec<Edit> {
        if let Some(repair) = &self.everywhere {
            return same_mistakes(page, repair, self.code)
                .flat_map(|same| same.changes)
                .collect();
        }
        let mut edits = self.changes.clone();
        for Move { first, last, from, to } in &self.moves {
            let lines = page.lines.get(*first..=*last).unwrap_or_default();
            edits.extend(lines.iter().filter(|line| !line.is_blank()).map(|line| Edit {
                span: Span::new(line.start, line.at()),
                text: spaces((line.column + to).saturating_sub(*from)),
            }));
        }
        edits
    }

    /// True if distant lines change too.
    pub(super) fn is_everywhere(&self) -> bool {
        self.everywhere.is_some()
    }

    /// The cause to show for a repair of `count` lines.
    pub(super) fn cause(&self, count: usize) -> Problem {
        let mut message = self.message.clone();
        if self.is_everywhere() && count > 1 {
            message.push_str(&format!(", here and on {}", plural(count - 1, "more line")));
        }
        Problem::new(self.code, message, self.hint.clone())
    }

    pub(super) fn replace(mut self, start: usize, end: usize, text: impl Into<String>) -> Attempt {
        self.changes.push(Edit {
            span: Span::new(start, end),
            text: text.into(),
        });
        self
    }

    pub(super) fn insert(self, at: usize, text: impl Into<String>) -> Attempt {
        self.replace(at, at, text)
    }
}

pub(super) struct Attempts<'page, 'text> {
    pub page: &'page Page<'text>,
    pub list: Vec<Attempt>,
    /// If a value in brackets can be read by itself. The same lines are looked at again and again.
    pub correct: Rc<RefCell<HashMap<String, bool>>>,
}

impl<'text> Attempts<'_, 'text> {
    pub(super) fn add(&mut self, attempt: Attempt) {
        self.list.push(attempt);
    }

    /// Adds an attempt for this line, and one for the same mistake on all lines.
    pub(super) fn add_everywhere(&mut self, number: usize, repair: impl Fn(&Line) -> Option<Attempt> + 'static) {
        let Some(line) = self.page.line(number) else { return };
        let Some(attempt) = repair(&line) else { return };
        let repair: Repair = Rc::new(repair);
        let mut same = same_mistakes(self.page, &repair, attempt.code);
        if let (Some(first), Some(_)) = (same.next(), same.next()) {
            self.list.push(Attempt {
                cost: attempt.cost + 2,
                everywhere: Some(Rc::clone(&repair)),
                ..first
            });
        }
        self.list.push(attempt);
    }
}

fn same_mistakes<'page>(
    page: &'page Page,
    repair: &'page Repair,
    code: &'static str,
) -> impl Iterator<Item = Attempt> + 'page {
    let lines = page
        .lines
        .iter()
        .filter(|line| !line.is_block_text && line.inside != Some(Inside::Text));
    lines
        .filter_map(|line| repair(line))
        .filter(move |same| same.code == code)
}
