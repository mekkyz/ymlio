//! The page that shows every changed line before anything is written.

use super::look::{Key, Layout, cover, foot, tone_style};
use super::outline::Outline;
use super::pen::{Pen, clean, columns, width16};
use super::session::Session;
use super::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui_core::style::{Modifier, Style};
use ymlio_core::preview::{Hunk, Preview, Side};

const AROUND: usize = 2;
const PAGE: usize = 15;
const SIDEWAYS: usize = 8;

#[derive(Default)]
struct Line {
    /// The number and the sign, which stay when the rest moves sideways.
    start: Vec<(String, Style)>,
    pieces: Vec<(String, Style)>,
    background: Option<Style>,
}

impl Line {
    fn text(text: String, style: Style) -> Line {
        Line {
            pieces: vec![(text, style)],
            ..Line::default()
        }
    }
}

pub(super) struct Review {
    lines: Vec<Line>,
    /// The same changes as commands, if there are some.
    pub(super) commands: Option<Vec<String>>,
    pub(super) top: usize,
    left: usize,
}

impl Review {
    pub(super) fn new(session: &mut Session, theme: &Theme) -> Review {
        let commands = session.commands();
        let preview = Preview::new(&session.saved, &session.outline.text, AROUND);
        let digits = session.outline.line_count().to_string().len().max(3);
        let mut lines = Vec::new();
        for hunk in &preview.hunks {
            lines.push(Line::default());
            let path = path_of(hunk, &session.outline);
            lines.push(Line::text(format!(" {path}"), theme.key.add_modifier(Modifier::BOLD)));
            lines.extend(lines_of(hunk, theme, digits));
        }
        lines.push(Line::default());
        if let Some(problem) = &session.outline.problem {
            let line = problem.place.map_or(1, |place| place.line);
            let text = format!(" line {line} still cannot be read: {}", problem.message);
            lines.push(Line::text(text, theme.error));
        }
        if let Some(commands) = &commands {
            lines.push(Line::text(" the same as a command".into(), theme.faint));
            let parts = commands.iter().flat_map(|command| command.lines());
            lines.extend(parts.map(|part| Line::text(format!("   {part}"), theme.base)));
        }
        Review {
            lines,
            commands,
            top: 0,
            left: 0,
        }
    }

    pub(super) fn scroll(&mut self, key: &KeyEvent) {
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.top += 1,
            KeyCode::Up | KeyCode::Char('k') => self.top = self.top.saturating_sub(1),
            KeyCode::PageDown | KeyCode::Char(' ') => self.top += PAGE,
            KeyCode::PageUp => self.top = self.top.saturating_sub(PAGE),
            KeyCode::Home | KeyCode::Char('g') => self.top = 0,
            KeyCode::End | KeyCode::Char('G') => self.top = self.lines.len(),
            KeyCode::Right => self.left += SIDEWAYS,
            KeyCode::Left => self.left = self.left.saturating_sub(SIDEWAYS),
            _ => {}
        }
    }

    pub(super) fn draw(
        &mut self,
        pen: &mut Pen,
        theme: &Theme,
        layout: &mut Layout,
        session: &Session,
        (width, height): (u16, u16),
    ) -> Option<(u16, u16)> {
        pen.fill(0..width, 0, theme.bar);
        let title = if session.can_save() {
            format!("save {}?", session.name)
        } else {
            format!("the changes of {}", session.name)
        };
        let x = pen.put(1, 0, width, &title, theme.accent.patch(theme.bar));
        let summary = &session.difference.summary;
        if usize::from(x) + summary.len() + 3 < usize::from(width) {
            pen.put_right(x + 2, 0, width - 1, summary, theme.good.patch(theme.bar));
        }
        let room = usize::from(height - 3);
        self.top = self.top.min(self.lines.len().saturating_sub(room));
        for (line, y) in self.lines.iter().skip(self.top).zip(1..height - 2) {
            if let Some(background) = line.background {
                pen.fill(0..width, y, background);
            }
            let mut x = 0;
            for (text, style) in &line.start {
                x = pen.put(x, y, width, text, *style);
            }
            sideways(pen, (x, y, width), &line.pieces, self.left, theme);
        }
        let hidden = self.lines.len().saturating_sub(self.top + room);
        if let Some((tone, text)) = &session.message {
            cover(pen, theme, height - 2, width, &clean(text), tone_style(theme, *tone));
        } else if hidden > 0 {
            let lines = if hidden == 1 { "line" } else { "lines" };
            pen.put(
                1,
                height - 2,
                width,
                &format!("{hidden} more {lines} below"),
                theme.faint,
            );
        }
        let mut keys = vec![Key::new("esc", "back", KeyCode::Esc)];
        if session.can_save() {
            keys.insert(0, Key::new("enter", "write the file", KeyCode::Enter));
        }
        if self.commands.is_some() {
            keys.push(Key::letter("y", "copy the command"));
        }
        keys.push(Key::new("↑↓", "scroll", KeyCode::Down).rank(1));
        foot(pen, theme, layout, height - 1, width, keys, &[]);
        None
    }
}

/// Draws pieces without their first columns.
fn sideways(pen: &mut Pen, (x, y, right): (u16, u16, u16), pieces: &[(String, Style)], left: usize, theme: &Theme) {
    let mut hidden = left;
    let mut at = x;
    for (text, style) in pieces {
        let mut start = 0;
        for letter in text.chars() {
            if hidden == 0 {
                break;
            }
            hidden = hidden.saturating_sub(usize::from(columns(letter)));
            start += letter.len_utf8();
        }
        let rest = text.get(start..).unwrap_or_default();
        if at + width16(rest).min(right) > right || at >= right {
            pen.put(at, y, right, rest, *style);
            return;
        }
        at = pen.put(at, y, right, rest, *style);
    }
    if left > 0 && !pieces.is_empty() {
        pen.set(x, y, '…', theme.faint);
    }
}

/// The path where the lines of a hunk are, or the map around lines that are gone.
fn path_of(hunk: &Hunk, outline: &Outline) -> String {
    let new = hunk.rows.iter().find(|row| row.side == Side::New);
    let first_old = hunk.rows.iter().position(|row| row.side == Side::Old).unwrap_or(0);
    let line = match new.and_then(|row| row.new_line) {
        Some(line) => line - 1,
        None => hunk.new.start + first_old,
    };
    let last = outline.line_count().saturating_sub(1);
    let entry = outline.at_line(line.min(last));
    let entry = if new.is_some() {
        entry
    } else {
        entry.and_then(|entry| outline.entry(entry).parent)
    };
    let entry = entry.filter(|entry| !outline.is_hidden(*entry));
    entry.map_or("the top".into(), |entry| outline.path_for_people(entry))
}

fn lines_of(hunk: &Hunk, theme: &Theme, digits: usize) -> Vec<Line> {
    let line = |row: &ymlio_core::preview::Row| {
        let (sign, background, words, style) = match row.side {
            Side::Same => (' ', None, Style::new(), theme.faint),
            Side::Old => (
                '-',
                Some(theme.old),
                theme.old_words,
                theme.error.remove_modifier(Modifier::BOLD),
            ),
            Side::New => ('+', Some(theme.new), theme.new_words, theme.good),
        };
        let behind = background.unwrap_or_default();
        let number = row.new_line.or(row.old_line).unwrap_or(0);
        let base = if row.side == Side::Same {
            theme.faint
        } else {
            theme.base.patch(behind)
        };
        let mut pieces: Vec<_> = row
            .pieces
            .iter()
            .map(|piece| {
                let style = if piece.is_changed { base.patch(words) } else { base };
                (piece.text.to_string(), style)
            })
            .collect();
        if row.is_break_changed {
            let text = match row.line_break {
                "\r\n" => "  (line break of Windows)",
                "" => "  (no line break at the end)",
                _ => "  (line break)",
            };
            pieces.push((text.into(), base.patch(words)));
        }
        Line {
            start: vec![
                (format!(" {number:>digits$} "), theme.faint.patch(behind)),
                (format!("{sign} "), style.patch(behind)),
            ],
            pieces,
            background,
        }
    };
    hunk.rows.iter().map(line).collect()
}
