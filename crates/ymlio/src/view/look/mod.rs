//! The main page: the tree, the text, and what is asked in front of them.

mod details;
mod keys;
mod questions;
mod text;
mod tree;

use super::app::Mode;
use super::outline::{EntryId, Outline};
use super::pen::{Pen, width};
use super::session::{Focus, Session};
use super::theme::Theme;
use super::widgets::foot;
use crate::output::plural;
use crossterm::event::KeyEvent;
use ratatui_core::style::{Modifier, Style};
use std::ops::Range;
use std::time::Instant;

const LEAST_TEXT: u16 = 24;
pub(super) const LEAST_TREE: u16 = 16;
/// A wider tree is mostly empty, so it only gets wider if the user makes it so.
const USUAL_TREE: u16 = 48;
const DETAILS: u16 = 12;

/// Where everything stands on the screen, for the mouse and for moving by a page.
#[derive(Default)]
pub(super) struct Layout {
    pub(super) tree: Range<u16>,
    pub(super) text: Range<u16>,
    /// The rows of the tree.
    pub(super) body: Range<u16>,
    pub(super) text_rows: u16,
    pub(super) tree_top: usize,
    pub(super) text_top: usize,
    pub(super) text_left: usize,
    /// Set by dragging the line between the two sides.
    pub(super) tree_width: Option<u16>,
    pub(super) is_dragged: bool,
    pub(super) has_details: bool,
    pub(super) crumbs: Vec<(Range<u16>, EntryId)>,
    /// The keys in the last line, which can be clicked.
    pub(super) foot: Vec<(Range<u16>, KeyEvent)>,
    pub(super) foot_row: u16,
    pub(super) clicked: Option<(Instant, EntryId)>,
    /// Where the hidden cursor waits, for programs that follow it, such as a magnifier.
    pub(super) rest: (u16, u16),
}

impl Layout {
    pub(super) fn page(&self) -> usize {
        usize::from(self.text_rows).saturating_sub(2).max(1)
    }

    pub(super) fn scroll_sideways(&mut self, by: isize) {
        self.text_left = self.text_left.saturating_add_signed(by);
    }

    /// Stops at the end of the longest line on the screen.
    fn keep_column(&mut self, outline: &Outline) {
        // the letters of a very long line are not counted
        const LONG: usize = 10_000;
        let size = |line: usize| match outline.line(line) {
            text if text.len() > LONG => text.len(),
            text => width(text),
        };
        let last = (self.text_top + usize::from(self.text_rows)).min(outline.line_count());
        let longest = (self.text_top..last).map(size).max().unwrap_or(0);
        let room = self.text.len().saturating_sub(outline.digits() + 4);
        self.text_left = self.text_left.min(longest.saturating_sub(room));
    }

    fn keep_line(&mut self, line: usize, total: usize) {
        self.text_top = keep(self.text_top, line, usize::from(self.text_rows), total);
    }
}

fn keep(top: usize, line: usize, height: usize, total: usize) -> usize {
    let edge = 3.min(height / 3);
    let top = if line < top + edge {
        line.saturating_sub(edge)
    } else if line + edge >= top + height {
        (line + edge + 1).saturating_sub(height)
    } else {
        top
    };
    top.min(total.saturating_sub(height))
}

/// The piece of a line that is on the screen, with so much around it that words at its edges are still found.
fn part_on_screen(text: &str, left: usize, room: u16, words: &[String]) -> Range<usize> {
    let more = words.iter().map(|word| word.chars().count()).max().unwrap_or(0);
    let mut places = text.char_indices().map(|(at, _)| at);
    // a letter needs at most four columns, as a tab does, and at least none
    let start = places.nth((left / 4).saturating_sub(more)).unwrap_or(text.len());
    let letters = left + usize::from(room) + 2 * more;
    let end = places.nth(letters).unwrap_or(text.len());
    start..end
}

struct Page<'a, 'b> {
    pen: &'a mut Pen<'b>,
    theme: &'a Theme,
    session: &'a Session,
    mode: &'a Mode,
    width: u16,
    height: u16,
}

type Cursor = Option<(u16, u16)>;

pub(super) fn draw(
    pen: &mut Pen,
    theme: &Theme,
    layout: &mut Layout,
    session: &Session,
    mode: &Mode,
    (width, height): (u16, u16),
) -> Cursor {
    let usual = (u32::from(width) * 38 / 100).min(u32::from(USUAL_TREE));
    let tree = layout.tree_width.unwrap_or(u16::try_from(usual).unwrap_or(USUAL_TREE));
    let tree = tree.min(width - LEAST_TEXT).max(LEAST_TREE);
    layout.tree = 0..tree;
    layout.text = tree + 1..width;
    layout.has_details = height >= 30 && width >= 100;
    let end = height - 2;
    let details = end - if layout.has_details { DETAILS } else { 0 };
    layout.body = 1..details;
    layout.text_rows = end - 1;
    let mut page = Page {
        pen,
        theme,
        session,
        mode,
        width,
        height,
    };
    for y in 1..end {
        page.pen.set(tree, y, '│', theme.faint);
    }
    page.head(layout);
    page.tree(layout);
    if layout.has_details {
        page.details(layout, details..end);
    }
    let in_text = page.text(layout);
    layout.rest = match session.focus {
        Focus::Tree => (
            0,
            layout.body.start + u16::try_from(session.row - layout.tree_top).unwrap_or(0),
        ),
        Focus::Text => {
            let row = session.line.saturating_sub(layout.text_top);
            (layout.text.start, 1 + u16::try_from(row).unwrap_or(0))
        }
    };
    let in_status = page.status(end);
    let (keys, last) = page.keys();
    foot(page.pen, theme, layout, height - 1, width, keys, &last);
    let in_box = page.question(layout);
    in_box.or(in_status).or(in_text)
}

fn sign_style(theme: &Theme, sign: char) -> Style {
    match sign {
        '-' => theme.error,
        '+' => theme.good,
        _ => theme.warning,
    }
}

impl Page<'_, '_> {
    fn outline(&self) -> &Outline {
        &self.session.outline
    }

    fn head(&mut self, layout: &mut Layout) {
        let (theme, session) = (self.theme, self.session);
        self.pen.fill(0..self.width, 0, theme.bar);
        let mut right: Vec<(String, Style)> = Vec::new();
        if let Some(line) = session.problem_place() {
            right.push((format!("mistake on line {}", line + 1), theme.error));
        }
        if session.is_changed() {
            let lines = plural(session.difference.lines, "line");
            right.push((format!("{lines} changed"), theme.warning));
        }
        if session.is_changed_outside {
            right.push(("changed outside".into(), theme.error));
        }
        if !session.trapped.is_empty() {
            right.push((plural(session.trapped.len(), "trap"), theme.warning));
        }
        if self.outline().is_template {
            right.push(("template".into(), theme.word));
        }
        right.push((plural(self.outline().line_count(), "line"), theme.faint));
        let size: usize = right.iter().map(|(text, _)| width(text) + 3).sum();
        let edge = self.width.saturating_sub(u16::try_from(size + 1).unwrap_or(u16::MAX));
        let mut x = self.pen.put(1, 0, edge, &session.name, theme.accent.patch(theme.bar));
        x = self.crumbs(layout, x, edge);
        x = x.max(edge);
        for (text, style) in right {
            x = self
                .pen
                .put(x, 0, self.width, &format!("   {text}"), style.patch(theme.bar));
        }
    }

    /// Every step of the path can be clicked.
    fn crumbs(&mut self, layout: &mut Layout, start: u16, edge: u16) -> u16 {
        const BETWEEN: &str = " › ";
        let (theme, outline) = (self.theme, &self.session.outline);
        layout.crumbs.clear();
        let around = self.session.here.into_iter().flat_map(|here| outline.upwards(here));
        let mut steps: Vec<_> = around
            .filter(|id| !outline.is_hidden(*id))
            .map(|id| (id, outline.name(id)))
            .collect();
        steps.reverse();
        let faint = theme.faint.patch(theme.bar);
        let mut x = start;
        let needed = |steps: &[(EntryId, String)]| steps.iter().map(|(_, name)| width(name) + 3).sum::<usize>();
        let room = usize::from(edge.saturating_sub(x));
        if needed(&steps) > room {
            while steps.len() > 1 && needed(&steps) + 4 > room {
                steps.remove(0);
            }
            x = self.pen.put(x, 0, edge, " › …", faint);
        }
        let last = steps.len().saturating_sub(1);
        for (number, (id, name)) in steps.iter().enumerate() {
            x = self.pen.put(x, 0, edge, BETWEEN, faint);
            let start = x;
            let style = if number == last {
                theme.base.add_modifier(Modifier::BOLD)
            } else {
                theme.base
            };
            x = self.pen.put(x, 0, edge, name, style.patch(theme.bar));
            layout.crumbs.push((start..x, *id));
        }
        x
    }
}
