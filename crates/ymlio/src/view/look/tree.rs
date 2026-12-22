//! The tree on the left.

use super::{Layout, Page, part_on_screen, sign_style};
use crate::view::outline::EntryId;
use crate::view::pen::width16;
use crate::view::search::hits;
use crate::view::session::Focus;
use crate::view::theme::Depth;
use crate::view::widgets::{first_row, value_style};
use ratatui_core::style::{Modifier, Style};

impl Page<'_, '_> {
    pub(super) fn tree(&mut self, layout: &mut Layout) {
        let session = self.session;
        let height = layout.body.len();
        layout.tree_top = first_row(layout.tree_top, session.row, height, session.rows.len());
        let right = layout.tree.end - 1;
        if session.shows_found() && session.found.is_empty() && session.found_lines.is_empty() {
            self.pen
                .put(1, layout.body.start, right, "nothing found", self.theme.faint);
            return;
        }
        if session.outline.entries.is_empty() {
            let (start, faint) = (layout.body.start, self.theme.faint);
            let text = if session.outline.problem.is_some() {
                "nothing can be read"
            } else if session.outline.text.trim().is_empty() {
                "the file is empty"
            } else {
                "only comments in this file"
            };
            self.pen.put(1, start, right, text, faint);
            if session.outline.problem.is_none() {
                self.pen.put(1, start + 1, right, "a adds the first entry", faint);
            }
            return;
        }
        let rows = session.rows.iter().enumerate().skip(layout.tree_top);
        let mut next = layout.body.start;
        for ((number, id), y) in rows.zip(layout.body.clone()) {
            self.row(*id, number == session.row, y, right);
            next = y + 1;
        }
        let hidden = session.rows.len().saturating_sub(layout.tree_top + height);
        if hidden > 0 && session.row + 1 < layout.tree_top + height {
            let text = format!(" {hidden} more ↓ ");
            self.pen
                .put_right(0, layout.body.end - 1, right - 1, &text, self.theme.faint);
        }
        if let Some(line) = session.problem_place().filter(|_| next < layout.body.end) {
            let text = format!("only sure above line {}", line + 1);
            self.pen.put(1, next, right, &text, self.theme.error);
        }
    }

    fn row(&mut self, id: EntryId, is_chosen: bool, y: u16, right: u16) {
        let (theme, session, outline) = (self.theme, self.session, &self.session.outline);
        let entry = outline.entry(id);
        let background = match (is_chosen, session.focus) {
            (false, _) => Style::new(),
            (true, Focus::Tree) => theme.chosen,
            (true, Focus::Text) => theme.chosen_beside,
        };
        if is_chosen {
            self.pen.fill(0..right + 1, y, background);
            self.pen.set(0, y, '▌', theme.on(theme.accent, background));
        }
        // a very deep entry still shows its name
        let level = outline.level(id);
        let deepest = usize::from(right.saturating_sub(10)) / 2;
        let mut x = 1 + 2 * u16::try_from(level.min(deepest)).unwrap_or(0);
        let is_open = session.is_open(id) || session.shows_found();
        if entry.is_collection() && entry.count > 0 {
            let arrow = if is_open { '▾' } else { '▸' };
            self.pen.set(x, y, arrow, theme.on(theme.faint, background));
        }
        x += 2;
        let trap = session.trap(id);
        let name_style = match (entry.key.is_some(), entry.is_double, entry.is_collection()) {
            (_, true, _) => theme.warning,
            (true, _, true) => theme.key.add_modifier(Modifier::BOLD),
            (true, _, false) => theme.key,
            (false, ..) if entry.is_document() => theme.key.add_modifier(Modifier::BOLD),
            (false, ..) => theme.faint,
        };
        x = self.with_hits(x, y, right - 1, &outline.name(id), theme.on(name_style, background));
        let shows_content = !(entry.is_collection() && is_open && entry.count > 0);
        if entry.is_double {
            self.pen
                .put(x + 2, y, right - 1, "twice", theme.on(theme.warning, background));
        } else if shows_content && !entry.is_document() {
            let room = usize::from(right.saturating_sub(x + 3));
            let style = if entry.is_collection() {
                theme.faint
            } else if trap.is_some() {
                theme.warning
            } else if entry.has_action {
                theme.word
            } else {
                value_style(theme, entry.holds)
            };
            if room > 3 {
                self.with_hits(
                    x + 2,
                    y,
                    right - 1,
                    &outline.summary(id, room),
                    theme.on(style, background),
                );
            }
        } else if entry.is_document() && !entry.is_collection() {
            let room = usize::from(right.saturating_sub(x + 3));
            let style = theme.on(value_style(theme, entry.holds), background);
            self.with_hits(x + 2, y, right - 1, &outline.summary(id, room), style);
        } else if entry.key.is_none()
            && !entry.is_document()
            && let Some(title) = outline.title(id)
        {
            self.pen
                .put(x + 2, y, right - 1, &title, theme.on(theme.faint, background));
        }
        let (first, last) = outline.lines_of(id);
        let sign = session.mark(first, if shows_content { last } else { first });
        if let Some(sign) = sign {
            let shown = if theme.depth == Depth::None { sign } else { '●' };
            self.pen
                .set(right, y, shown, theme.on(sign_style(theme, sign), background));
        } else if trap.is_some() || entry.is_double {
            self.pen.set(right, y, '!', theme.on(theme.warning, background));
        }
    }

    fn with_hits(&mut self, x: u16, y: u16, right: u16, text: &str, style: Style) -> u16 {
        let end = self.pen.put(x, y, right, text, style);
        let seen = part_on_screen(text, 0, right.saturating_sub(x), &self.session.words);
        for hit in hits(text.get(seen).unwrap_or_default(), &self.session.words) {
            let before = width16(text.get(..hit.start).unwrap_or_default());
            let size = width16(text.get(hit).unwrap_or_default());
            let start = x.saturating_add(before).min(end);
            self.pen
                .fill(start..start.saturating_add(size).min(end), y, self.theme.hit);
        }
        end
    }
}
