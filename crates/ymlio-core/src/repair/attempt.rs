//! One small change that may repair a text.

use super::page::{Line, Page};
use crate::change::Edit;
use crate::find::plural;
use crate::lines::spaces;
use crate::problem::Problem;
use crate::text::Span;
use std::rc::Rc;

/// Finds a mistake in one line and repairs it.
type Repair = Rc<dyn Fn(&Line) -> Option<Attempt>>;

/// A small change with the mistake that it would repair.
#[derive(Clone)]
pub(super) struct Attempt {
    /// The place of the mistake.
    pub at: usize,
    /// The names are the ones of the parser where it knows the same mistake.
    pub code: &'static str,
    pub message: String,
    pub hint: String,
    /// How unlikely it is. Only the order counts.
    pub cost: u32,
    changes: Vec<Edit>,
    moves: Vec<Move>,
    /// The same mistake is repaired on all lines.
    everywhere: Option<Repair>,
}

/// Lines that go from one column to another one. Their edits are only made when somebody tries them.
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
            changes: Vec::new(),
            moves: Vec::new(),
            everywhere: None,
        }
    }

    pub(super) fn move_lines(mut self, lines: Move) -> Attempt {
        self.moves.push(lines);
        self
    }

    /// All changes to the text of a page.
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

    /// True if lines far away have to be repaired too.
    pub(super) fn is_everywhere(&self) -> bool {
        self.everywhere.is_some()
    }

    /// What is wrong, for a repair with so many changes.
    pub(super) fn cause(&self, count: usize) -> Problem {
        let mut message = self.message.clone();
        if self.is_everywhere() && count > 1 {
            message.push_str(&format!(", here and on {}", plural(count - 1, "more line")));
        }
        Problem::new(self.code, message, self.hint.clone())
    }

    /// Takes a piece of the text out and puts another one there.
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

/// All attempts for a text, collected by the parts of this module.
pub(super) struct Attempts<'page, 'text> {
    pub page: &'page Page<'text>,
    pub list: Vec<Attempt>,
}

impl<'text> Attempts<'_, 'text> {
    pub(super) fn add(&mut self, attempt: Attempt) {
        self.list.push(attempt);
    }

    /// Adds the attempt for one line, and another one that repairs the same mistake on all lines.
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
    let lines = page.lines.iter().filter(|line| !line.is_block_text);
    lines
        .filter_map(|line| repair(line))
        .filter(move |same| same.code == code)
}
