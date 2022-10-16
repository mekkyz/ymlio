//! Clicks and the wheel of the mouse.

use super::app::{Mode, View};
use super::look::LEAST_TREE;
use super::pen::columns;
use super::session::Focus;
use super::terminal::Surface;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use std::time::{Duration, Instant};

const DOUBLE_CLICK: Duration = Duration::from_millis(450);
const LINES: isize = 3;

impl<S: Surface> View<S> {
    pub(super) fn take_mouse(&mut self, mouse: MouseEvent) {
        match mouse.kind {
            MouseEventKind::ScrollDown => self.scroll(mouse.column, LINES),
            MouseEventKind::ScrollUp => self.scroll(mouse.column, -LINES),
            MouseEventKind::Down(MouseButton::Left) => self.click(mouse.column, mouse.row),
            MouseEventKind::Drag(MouseButton::Left) if self.layout.is_dragged => {
                self.layout.tree_width = Some(mouse.column.max(LEAST_TREE));
            }
            MouseEventKind::Up(_) => self.layout.is_dragged = false,
            _ => {}
        }
    }

    fn scroll(&mut self, column: u16, by: isize) {
        let move_top = |top: &mut usize| *top = top.saturating_add_signed(by);
        match &mut self.mode {
            Mode::Review(review) => move_top(&mut review.top),
            Mode::Keys { top } => move_top(top),
            Mode::Parts(parts) => parts.scroll(column, by),
            Mode::Past(page) => page.scroll(by),
            Mode::Area(area) => area.scroll(by),
            _ if self.layout.tree.contains(&column) => self.scroll_tree(by),
            _ => self.scroll_text(by),
        }
    }

    /// The chosen entry only moves if it would leave the screen.
    fn scroll_tree(&mut self, by: isize) {
        let height = self.layout.body.len();
        let last_top = self.session.rows.len().saturating_sub(height);
        let top = self.layout.tree_top.saturating_add_signed(by).min(last_top);
        self.layout.tree_top = top;
        let row = self.session.row.clamp(top, top + height.saturating_sub(1));
        if row != self.session.row {
            self.session.focus = Focus::Tree;
            self.session.go_to_row(row);
        }
    }

    fn scroll_text(&mut self, by: isize) {
        let height = usize::from(self.layout.text_rows);
        let total = self.session.outline.line_count();
        let top = self
            .layout
            .text_top
            .saturating_add_signed(by)
            .min(total.saturating_sub(height));
        self.layout.text_top = top;
        let edge = 3.min(height / 3);
        let first = if top == 0 { 0 } else { top + edge };
        let last = (top + height).saturating_sub(edge + 1).max(first);
        let line = self.session.line.clamp(first, last);
        self.session.focus = Focus::Text;
        self.session.go_to_line(line);
    }

    fn click(&mut self, x: u16, y: u16) {
        if y == self.layout.foot_row {
            let key = self.layout.foot.iter().find(|(place, _)| place.contains(&x));
            if let Some(key) = key.map(|(_, key)| *key) {
                self.press(key);
            }
            return;
        }
        match &mut self.mode {
            Mode::Look | Mode::Find { .. } => {}
            Mode::Parts(parts) => return parts.click(x, y),
            Mode::Past(page) => return page.click(y),
            _ => return,
        }
        if y == 0 {
            let step = self.layout.crumbs.iter().find(|(place, _)| place.contains(&x));
            if let Some(id) = step.map(|(_, id)| *id) {
                self.end_finding();
                self.session.focus = Focus::Tree;
                self.session.choose(id);
            }
            return;
        }
        if x == self.layout.tree.end {
            self.layout.is_dragged = true;
        } else if self.layout.tree.contains(&x) {
            if self.layout.body.contains(&y) {
                self.click_tree(x, usize::from(y - self.layout.body.start));
            }
        } else if y <= self.layout.text_rows {
            self.click_text(x, usize::from(y - 1));
        }
    }

    fn end_finding(&mut self) {
        if matches!(self.mode, Mode::Find { .. }) {
            self.mode = Mode::Look;
            self.session.stop_finding();
        }
    }

    fn click_tree(&mut self, x: u16, row: usize) {
        let Some(id) = self.session.rows.get(self.layout.tree_top + row).copied() else {
            return;
        };
        self.end_finding();
        self.session.focus = Focus::Tree;
        self.session.message = None;
        self.session.choose(id);
        let is_twice = self
            .layout
            .clicked
            .is_some_and(|(time, last)| last == id && time.elapsed() < DOUBLE_CLICK);
        self.layout.clicked = Some((Instant::now(), id));
        let entry = self.session.outline.entry(id);
        let level = entry
            .depth
            .saturating_sub(usize::from(!self.session.outline.has_several_documents()));
        let arrow = 1 + 2 * level;
        if entry.is_collection() && (arrow..arrow + 2).contains(&usize::from(x)) {
            let is_open = self.session.is_open(id);
            self.session.set_open(id, !is_open);
        } else if is_twice {
            self.layout.clicked = None;
            self.enter();
        }
    }

    fn click_text(&mut self, x: u16, row: usize) {
        let outline = &self.session.outline;
        let line = self.layout.text_top + row;
        if line >= outline.line_count() {
            return;
        }
        let digits = outline.line_count().to_string().len().max(3);
        let start = usize::from(self.layout.text.start) + 1 + digits + 3;
        let mut wanted = (usize::from(x) + self.layout.text_left).saturating_sub(start);
        let mut at = outline.line_start(line);
        for letter in outline.line(line).chars() {
            let needed = usize::from(columns(letter));
            if wanted < needed {
                break;
            }
            wanted -= needed;
            at += letter.len_utf8();
        }
        let at = at.min(outline.line_start(line) + outline.line(line).len());
        self.end_finding();
        self.session.focus = Focus::Text;
        self.session.message = None;
        self.session.go_to_place(at);
    }
}
