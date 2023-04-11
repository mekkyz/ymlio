//! What several pages are made of: lines of a file, rows of a list, the keys at the bottom and long messages.

use super::look::Layout;
use super::outline::{Class, Holds, Outline};
use super::pen::{Pen, columns, width, wrap};
use super::session::Tone;
use super::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui_core::style::Style;
use std::ops::Range;

/// The first row of a list, so that the chosen one is on the screen.
pub(super) fn first_row(top: usize, chosen: usize, room: usize, total: usize) -> usize {
    let top = top.min(chosen).min(total.saturating_sub(room));
    top.max((chosen + 1).saturating_sub(room))
}

/// Marks the row of a list if it is the chosen one, and returns the style behind its letters.
pub(super) fn row_background(pen: &mut Pen, theme: &Theme, y: u16, right: u16, is_chosen: bool) -> Style {
    if !is_chosen {
        return Style::new();
    }
    pen.fill(0..right, y, theme.chosen);
    pen.set(0, y, '▌', theme.on(theme.accent, theme.chosen));
    theme.chosen
}

pub(super) struct Key {
    name: &'static str,
    text: &'static str,
    event: KeyEvent,
    /// Keys with a low one go first if there is no room.
    rank: u8,
}

impl Key {
    pub(super) fn new(name: &'static str, text: &'static str, code: KeyCode) -> Key {
        Key {
            name,
            text,
            event: KeyEvent::new(code, KeyModifiers::NONE),
            rank: 5,
        }
    }

    pub(super) fn letter(name: &'static str, text: &'static str) -> Key {
        let letter = name.chars().next().unwrap_or(' ');
        Key::new(name, text, KeyCode::Char(letter))
    }

    pub(super) fn rank(self, rank: u8) -> Key {
        Key { rank, ..self }
    }

    pub(super) fn with_ctrl(name: &'static str, text: &'static str, letter: char) -> Key {
        Key {
            event: KeyEvent::new(KeyCode::Char(letter), KeyModifiers::CONTROL),
            ..Key::new(name, text, KeyCode::Null)
        }
    }

    fn size(&self) -> usize {
        width(self.name) + width(self.text) + 3
    }
}

pub(super) fn foot(
    pen: &mut Pen,
    theme: &Theme,
    layout: &mut Layout,
    y: u16,
    width: u16,
    mut keys: Vec<Key>,
    last: &[Key],
) {
    let size = |keys: &[Key]| keys.iter().map(|key| key.size()).sum::<usize>();
    while size(&keys) + size(last) > usize::from(width) && keys.len() > 1 {
        // the first one with the lowest rank goes, the page with all keys still has it
        let rank = keys.iter().map(|key| key.rank).min();
        let place = keys.iter().rposition(|key| Some(key.rank) == rank);
        keys.remove(place.unwrap_or(0));
    }
    pen.fill(0..width, y, theme.bar);
    layout.foot.clear();
    layout.foot_row = y;
    let start_of_last = width.saturating_sub(u16::try_from(size(last)).unwrap_or(0));
    let mut x = 1;
    for (number, key) in keys.iter().chain(last).enumerate() {
        if number == keys.len() {
            x = start_of_last.max(x);
        }
        let start = x;
        x = pen.put(x, y, width, key.name, theme.accent.patch(theme.bar));
        x = pen.put(x + 1, y, width, key.text, theme.faint.patch(theme.bar));
        layout.foot.push((start..x, key.event));
        x += 2;
    }
}

pub(super) struct FileLine<'a> {
    pub(super) outline: &'a Outline,
    pub(super) line: usize,
    pub(super) background: Style,
    /// How many columns are hidden on the left.
    pub(super) left: usize,
    pub(super) marked: Vec<(Range<usize>, Style)>,
}

impl<'a> FileLine<'a> {
    pub(super) fn new(outline: &'a Outline, line: usize) -> FileLine<'a> {
        FileLine {
            outline,
            line,
            background: Style::new(),
            left: 0,
            marked: Vec::new(),
        }
    }

    /// Returns the next column.
    pub(super) fn draw(&self, pen: &mut Pen, theme: &Theme, x: u16, y: u16, right: u16) -> u16 {
        let start = self.outline.line_start(self.line);
        let text = self.outline.line(self.line);
        let mut runs = self.outline.runs_of_line(self.line).peekable();
        let mut skipped = 0;
        let mut at = x;
        for (place, character) in text.char_indices() {
            let needed = columns(character);
            if skipped < self.left {
                skipped += usize::from(needed);
                continue;
            }
            if at.saturating_add(needed) > right {
                pen.set(right - 1, y, '…', theme.faint.patch(self.background));
                return right;
            }
            let byte = start + place;
            while runs.next_if(|run| run.end <= byte).is_some() {}
            let run = runs.peek().filter(|run| run.start <= byte);
            let style = run.map_or(theme.faint, |run| class_style(theme, run.class));
            let marked = self.marked.iter().filter(|(range, _)| range.contains(&place));
            let style = marked.fold(theme.on(style, self.background), |style, (_, mark)| style.patch(*mark));
            pen.set(at, y, character, style);
            at += needed;
        }
        if self.left > 0 && !text.is_empty() {
            pen.set(x, y, '…', theme.faint.patch(self.background));
        }
        at
    }
}

pub(super) fn value_style(theme: &Theme, holds: Holds) -> Style {
    match holds {
        Holds::Text | Holds::Date => theme.text,
        Holds::Number => theme.number,
        Holds::Switch | Holds::Nothing => theme.word,
        Holds::Alias => theme.alias,
        Holds::Map | Holds::List => theme.base,
    }
}

pub(super) fn class_style(theme: &Theme, class: Class) -> Style {
    match class {
        Class::Key => theme.key,
        Class::Comment => theme.comment,
        Class::Anchor => theme.alias,
        Class::Template => theme.word,
        Class::Value(holds) => value_style(theme, holds),
    }
}

pub(super) fn tone_style(theme: &Theme, tone: Tone) -> Style {
    match tone {
        Tone::Information => theme.base,
        Tone::Good => theme.good,
        Tone::Warning => theme.warning,
        Tone::Bad => theme.error,
    }
}

/// The last line is at `y`, the others cover what stands above it. Returns the next column.
pub(super) fn cover(pen: &mut Pen, theme: &Theme, y: u16, width: u16, text: &str, style: Style) -> u16 {
    const MOST_LINES: usize = 4;
    let lines = wrap(text, usize::from(width) - 2);
    let count = lines.len().min(MOST_LINES);
    let first = y.saturating_sub(u16::try_from(count).unwrap_or(1) - 1).max(1);
    if count > 1 {
        pen.clear(0..width, first - 1..y + 1);
        for x in 0..width {
            pen.set(x, first - 1, '─', theme.faint);
        }
    }
    let mut x = 1;
    for (line, y) in lines.iter().zip(first..=y) {
        x = pen.put(1, y, width, line, style);
    }
    x
}
