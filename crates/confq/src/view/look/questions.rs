//! The questions in front of the text.

use super::{Cursor, Layout, Page};
use crate::view::app::Mode;
use crate::view::field::Field;
use crate::view::outline::Holds;
use crate::view::pen::{clean, columns, width, wrap};
use crate::view::plural_is;
use crate::view::session::Misfit;
use ratatui_core::style::Style;

impl Page<'_, '_> {
    pub(super) fn question(&mut self, layout: &Layout) -> Cursor {
        let session = self.session;
        match self.mode {
            Mode::Value {
                entry, field, problem, ..
            } => {
                let title = format!("change {}", session.outline.path_for_people(*entry));
                let (note, style) = self.note(problem.as_deref(), "");
                let line = session.draft.as_ref().and_then(|draft| draft.as_ref().ok());
                let line = line.map_or(session.line, |draft| draft.first + draft.new_lines.len().max(1) - 1);
                Some(self.ask_for_text(layout, line, &title, field, &note, style))
            }
            Mode::Add { around, field, problem } => {
                let entry = session.outline.entry(*around);
                let is_top = session.outline.is_hidden(*around) || session.outline.entries.is_empty();
                let place = if is_top {
                    "the top".into()
                } else {
                    session.outline.path_for_people(*around)
                };
                let hint = if entry.holds == Holds::List {
                    "the value of the new item"
                } else {
                    "key: value"
                };
                let (note, style) = self.note(problem.as_deref(), hint);
                let draft = session.draft.as_ref().and_then(|draft| draft.as_ref().ok());
                let line = draft.map_or(session.line, |draft| draft.first + draft.new_lines.len().max(1) - 1);
                Some(self.ask_for_text(layout, line, &format!("add to {place}"), field, &note, style))
            }
            Mode::Leave => {
                let changed = plural_is(session.difference.lines, "changed line");
                let text = if session.is_gone() {
                    format!("{} is gone, and its text is only here.", session.name)
                } else if session.can_save() {
                    format!("{changed} not written to {}.", session.name)
                } else {
                    format!("{changed} only here, a text from standard input cannot be saved.")
                };
                self.ask("not saved yet", &text);
                None
            }
            Mode::Outside(misfits) if misfits.is_empty() => {
                let text = format!("{} has changed since you opened it. Nothing was written.", session.name);
                self.ask("changed by another program", &text);
                None
            }
            Mode::Outside(misfits) => {
                self.ask("not all changes fit", &in_words(misfits));
                None
            }
            Mode::Broken { problem, .. } => {
                let text = format!("{problem}. Your text is kept for another try, the file is as it was.");
                let title = if problem.code == "editor" {
                    "your text is not in the file yet"
                } else {
                    "this does not fit"
                };
                self.ask(title, &text);
                None
            }
            _ => None,
        }
    }

    fn note(&self, problem: Option<&str>, hint: &str) -> (String, Style) {
        match (problem, &self.session.draft) {
            (Some(problem), _) => (problem.into(), self.theme.error),
            (None, Some(Ok(draft))) if draft.is_trap => (draft.words.clone(), self.theme.warning),
            (None, Some(Ok(draft))) => (draft.words.clone(), self.theme.good),
            (None, Some(Err(problem))) => (problem.message.clone(), self.theme.error),
            (None, None) => (hint.into(), self.theme.faint),
        }
    }

    fn ask_for_text(
        &mut self,
        layout: &Layout,
        line: usize,
        title: &str,
        field: &Field,
        note: &str,
        note_style: Style,
    ) -> (u16, u16) {
        const LEAST_WIDTH: usize = 44;
        let theme = self.theme;
        let (title, note) = (clean(title), clean(note));
        let x = layout.text.start + 1;
        let most = usize::from(self.width - x - 1);
        let wanted = [
            width(&title) + 6,
            width(field.text()) + 8,
            width(&note) + 5,
            LEAST_WIDTH,
        ];
        let size = wanted.into_iter().max().unwrap_or(LEAST_WIDTH).min(most);
        let notes = wrap(&note, size.saturating_sub(4));
        let height = 3 + u16::try_from(notes.len().min(3)).unwrap_or(1);
        let row = u16::try_from(line.saturating_sub(layout.text_top)).unwrap_or(0) + 1;
        let below = row + 1;
        let y = if below + height <= self.height - 2 {
            below
        } else {
            row.saturating_sub(height).max(1)
        };
        let end = x + u16::try_from(size).unwrap_or(0);
        self.pen.clear(x..self.width, y..y + height);
        self.pen.frame(x..end, y..y + height, &title, theme.accent);
        let room = usize::from(end - x).saturating_sub(5);
        // a long text moves to the left so that the cursor stays visible
        let mut hidden = 0;
        let mut before = width(field.before_cursor());
        for letter in field.before_cursor().chars() {
            if before <= room {
                break;
            }
            before -= usize::from(columns(letter));
            hidden += letter.len_utf8();
        }
        self.pen.fill(x + 2..end - 2, y + 1, theme.bar);
        let shown = field.text().get(hidden..).unwrap_or_default();
        self.pen.put(x + 2, y + 1, end - 2, shown, theme.base.patch(theme.bar));
        for (note, y) in notes.iter().zip(y + 2..y + height - 1) {
            self.pen.put(x + 2, y, end - 2, note, note_style);
        }
        (x + 2 + u16::try_from(before).unwrap_or(0), y + 1)
    }

    fn ask(&mut self, title: &str, text: &str) {
        let size = 60.min(self.width - 4);
        let lines: Vec<_> = text
            .lines()
            .flat_map(|line| wrap(&clean(line), usize::from(size) - 4))
            .collect();
        let (x, y) = ((self.width - size) / 2, (self.height / 3).max(2));
        let height = u16::try_from(lines.len()).unwrap_or(1) + 2;
        let end = (y + height).min(self.height - 2);
        self.pen.frame(x..x + size, y..end, title, self.theme.warning);
        for (line, y) in lines.iter().zip(y + 1..end.saturating_sub(1)) {
            self.pen.put(x + 2, y, x + size - 2, line, self.theme.base);
        }
    }
}

/// One line for each reason, but not more than fit into a small window.
fn in_words(misfits: &[Misfit]) -> String {
    const MOST: usize = 3;
    let mut lines = vec!["Nothing was written. Only these do not fit there:"];
    for misfit in misfits {
        if !lines.contains(&misfit.reason.as_str()) {
            lines.push(&misfit.reason);
        }
    }
    let hidden = lines.len().saturating_sub(MOST + 1);
    lines.truncate(MOST + 1);
    let more = format!("and {hidden} more");
    if hidden > 0 {
        lines.push(&more);
    }
    lines.join("\n")
}
