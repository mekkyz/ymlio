//! One small change that may repair a text.

use super::page::{Line, Page};
use crate::change::Edit;
use crate::find::plural;
use crate::lines::spaces;
use crate::text::Span;

/// A small change with the mistake that it would repair.
#[derive(Clone, Debug)]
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
        }
    }

    pub(super) fn move_lines(mut self, lines: Move) -> Attempt {
        self.moves.push(lines);
        self
    }

    /// All changes to the text.
    pub(super) fn edits(&self, page: &Page) -> Vec<Edit> {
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
    pub(super) fn add_everywhere(&mut self, number: usize, repair: impl Fn(&Line<'text>) -> Option<Attempt>) {
        const MOST_LINES: usize = 5000;
        let Some(line) = self.page.line(number) else { return };
        let Some(attempt) = repair(&line) else { return };
        let mut all = attempt.clone();
        all.changes.clear();
        let lines = self.page.lines.iter().filter(|line| !line.is_block_text);
        let mut count = 0;
        for same in lines.filter_map(&repair).filter(|same| same.code == attempt.code) {
            if count == 0 {
                all.at = same.at;
                all.message = same.message;
                all.hint = same.hint;
            }
            all.changes.extend(same.changes);
            count += 1;
        }
        self.list.push(attempt);
        if (2..=MOST_LINES).contains(&count) {
            let others = plural(count - 1, "more line");
            all.message.push_str(&format!(", here and on {others}"));
            all.cost += 2;
            self.list.push(all);
        }
    }
}
