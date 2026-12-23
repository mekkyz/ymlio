//! The text on the right, with what is typed in it.

use super::{Cursor, Layout, Page, part_on_screen, sign_style};
use crate::view::app::Mode;
use crate::view::area::Area;
use crate::view::engine::Draft;
use crate::view::pen::{clean, width, width16, wrap};
use crate::view::search::hits;
use crate::view::session::Focus;
use crate::view::theme::Depth;
use crate::view::widgets::FileLine;
use ratatui_core::style::{Modifier, Style};
use std::ops::Range;

impl Page<'_, '_> {
    pub(super) fn text(&mut self, layout: &mut Layout) -> Cursor {
        if let Mode::Area(area) = self.mode {
            return self.area(layout, area);
        }
        let session = self.session;
        let total = session.outline.line_count();
        let height = usize::from(layout.text_rows);
        let part = session.here.map(|here| session.outline.lines_of(here));
        match part.filter(|_| session.focus == Focus::Tree) {
            Some((first, last)) if first >= layout.text_top && last < layout.text_top + height => {}
            // a long part starts near the top, a short one is in the upper third
            Some((first, last)) if last + 1 - first >= height => layout.text_top = first.saturating_sub(2),
            Some((first, last)) => {
                let above = (height - (last + 1 - first)) / 3;
                layout.text_top = first.saturating_sub(above);
                layout.keep_line(first, total);
            }
            None => layout.keep_line(session.line, total),
        }
        self.keep_mistake(layout);
        layout.text_top = layout.text_top.min(total.saturating_sub(1));
        layout.keep_column(&session.outline);
        let draft = match (self.mode, &session.draft) {
            (Mode::Value { .. } | Mode::Add { .. }, Some(Ok(draft))) => Some(draft),
            _ => None,
        };
        if let Some(draft) = draft
            && draft.first >= layout.text_top + height.saturating_sub(5)
        {
            layout.text_top = (draft.first + 6).saturating_sub(height);
        }
        let end = layout.text_rows + 1;
        let mut y = 1;
        let mut line = layout.text_top;
        while y < end && line < total.max(draft.map_or(0, |draft| draft.first + 1)) {
            if let Some(draft) = draft.filter(|draft| draft.first == line) {
                y = self.draft(layout, draft, y, end);
                line += draft.old_lines;
                if draft.old_lines > 0 {
                    continue;
                }
            }
            if y >= end || line >= total {
                break;
            }
            let is_here = line == session.line && session.focus == Focus::Text;
            let is_part = part.is_some_and(|(first, last)| (first..=last).contains(&line));
            y = self.file_line(layout, line, y, is_here, is_part, end);
            line += 1;
        }
        None
    }

    fn file_line(&mut self, layout: &Layout, line: usize, y: u16, is_here: bool, is_part: bool, end: u16) -> u16 {
        let (theme, session) = (self.theme, self.session);
        let background = if is_here { theme.chosen } else { Style::new() };
        if is_here {
            self.pen.fill(layout.text.clone(), y, background);
        }
        let is_wrong = session.problem_place() == Some(line);
        let sign = if is_wrong { Some('×') } else { session.mark(line, line) };
        let x = self.gutter(layout, y, line + 1, sign, is_part, background);
        let start = session.outline.line_start(line);
        let text = session.outline.line(line);
        let trapped = theme.warning.add_modifier(Modifier::UNDERLINED);
        let in_line = |range: Range<usize>| {
            let range = range.start.max(start)..range.end.min(start + text.len());
            (range.start < range.end).then(|| range.start - start..range.end - start)
        };
        // a line can have millions of letters, and only a few of them are on the screen
        let room = layout.text.end.saturating_sub(x);
        let seen = part_on_screen(text, layout.text_left, room, &session.words);
        let first_trap = session.traps.partition_point(|trap| trap.end <= start + seen.start);
        let traps = session.traps.iter().skip(first_trap);
        let traps = traps.take_while(|trap| trap.start < start + seen.end);
        let mut marked: Vec<_> = traps
            .filter_map(|trap| Some((in_line(trap.start..trap.end)?, trapped)))
            .collect();
        let found = hits(text.get(seen.clone()).unwrap_or_default(), &session.words);
        let found = found
            .into_iter()
            .map(|hit| hit.start + seen.start..hit.end + seen.start);
        marked.extend(found.map(|hit| (hit, theme.hit)));
        FileLine {
            outline: &session.outline,
            line,
            background,
            left: layout.text_left,
            marked,
        }
        .draw(self.pen, theme, x, y, layout.text.end);
        let mut y = y + 1;
        for (text, style) in self.about_mistake().into_iter().filter(|_| is_wrong) {
            y = self.below(x, y, end, layout.text.end, &text, style);
        }
        y
    }

    /// The texts below the wrong line.
    fn about_mistake(&self) -> Vec<(String, Style)> {
        let (theme, session) = (self.theme, self.session);
        let Some(problem) = &session.outline.problem else {
            return Vec::new();
        };
        if let Some(words) = session.looks_like {
            return vec![(format!("this is not YAML, it looks like {words}"), theme.error)];
        }
        let repair = session.repair_in_words();
        // the repair says better what to do
        let hint = Some(&problem.hint).filter(|hint| !hint.is_empty() && repair.is_none());
        let hint = hint.map(|hint| format!(", {hint}")).unwrap_or_default();
        let mistake = (clean(&format!("{}{hint}", problem.message)), theme.error);
        let repair = repair.map(|words| format!("possible repair, r makes it: {words}"));
        let repair = repair.map(|text| (clean(&text), theme.good));
        [mistake].into_iter().chain(repair).collect()
    }

    /// Moves the text up so that the lines below a wrong line are on the screen too.
    fn keep_mistake(&self, layout: &mut Layout) {
        let line = self.session.line;
        if self.session.problem_place() != Some(line) {
            return;
        }
        let start = usize::from(layout.text.start) + self.outline().digits() + 4;
        let room = usize::from(layout.text.end).saturating_sub(start);
        let texts = self.about_mistake();
        let below: usize = texts.iter().map(|(text, _)| lines_below(text, room).len()).sum();
        let top = (line + 1 + below).saturating_sub(usize::from(layout.text_rows));
        layout.text_top = layout.text_top.max(top).min(line);
    }

    /// Returns the column where the line starts.
    fn gutter(
        &mut self,
        layout: &Layout,
        y: u16,
        number: usize,
        sign: Option<char>,
        is_part: bool,
        back: Style,
    ) -> u16 {
        let theme = self.theme;
        let x = layout.text.start;
        if let Some(sign) = sign {
            let shown = match (sign, theme.depth) {
                ('×', _) | (_, Depth::None) => sign,
                _ => '▎',
            };
            let style = if sign == '×' {
                theme.error
            } else {
                sign_style(theme, sign)
            };
            self.pen.set(x, y, shown, style.patch(back));
        }
        let digits = self.outline().digits();
        let style = if is_part { theme.base } else { theme.faint };
        let number = format!("{number:>digits$}");
        let x = self.pen.put(x + 1, y, layout.text.end, &number, theme.on(style, back));
        if is_part {
            self.pen.set(x + 1, y, '┃', theme.on(theme.accent, back));
        }
        x + 3
    }

    fn below(&mut self, x: u16, mut y: u16, end: u16, right: u16, text: &str, style: Style) -> u16 {
        let pieces = lines_below(text, usize::from(right.saturating_sub(x)));
        for (number, piece) in pieces.into_iter().enumerate() {
            if y >= end {
                break;
            }
            let start = if number == 0 { "▲ " } else { "  " };
            let x = self.pen.put(x, y, right, start, style);
            self.pen.put(x, y, right, &piece, style);
            y += 1;
        }
        y
    }

    fn draft(&mut self, layout: &Layout, draft: &Draft, mut y: u16, end: u16) -> u16 {
        let theme = self.theme;
        let last = draft.new_lines.len().saturating_sub(1);
        let sign = match draft.old_lines {
            _ if draft.is_same => None,
            0 => Some('+'),
            _ => Some('~'),
        };
        for (number, text) in draft.new_lines.iter().enumerate() {
            if y >= end {
                break;
            }
            let x = self.gutter(layout, y, draft.first + number + 1, sign, true, Style::new());
            let start = if number == 0 { draft.start } else { 0 };
            let stop = if number == last { draft.end } else { text.len() };
            let end_of_new = self.pen.put(x, y, layout.text.end, text, theme.base);
            let before = width16(text.get(..start).unwrap_or_default());
            let size = width16(text.get(start..stop).unwrap_or_default());
            let first = x.saturating_add(before).min(end_of_new);
            self.pen
                .fill(first..first.saturating_add(size).min(end_of_new), y, theme.new_words);
            y += 1;
        }
        y
    }

    fn area(&mut self, layout: &mut Layout, area: &Area) -> Cursor {
        let (theme, session) = (self.theme, self.session);
        let right = layout.text.end;
        let place = &area.place;
        let total = session.outline.line_count() + area.line_count() - place.covers.min(session.outline.line_count());
        layout.keep_line(place.first + area.row(), total);
        let checked = session.checked.as_deref();
        let wrong = checked.and_then(|outline| outline.problem.as_ref()?.place);
        let mut cursor = None;
        for (number, y) in (1..=layout.text_rows).enumerate() {
            let line = layout.text_top + number;
            let Some(row) = line.checked_sub(place.first).filter(|row| *row < area.line_count()) else {
                let line_of_file = if line < place.first {
                    line
                } else {
                    line - area.line_count() + place.covers
                };
                if line_of_file < session.outline.line_count() {
                    let x = self.gutter(layout, y, line + 1, None, false, Style::new());
                    self.pen
                        .put(x, y, right, session.outline.line(line_of_file), theme.faint);
                }
                continue;
            };
            let is_wrong = wrong.is_some_and(|place| place.line == row + 1);
            let x = self.gutter(layout, y, line + 1, is_wrong.then_some('×'), true, Style::new());
            self.pen.fill(x..right, y, theme.bar);
            let before = if row == 0 && !place.before.is_empty() {
                place.before.clone()
            } else {
                " ".repeat(place.indentation)
            };
            let x = self.pen.put(x, y, right, &before, theme.faint.patch(theme.bar));
            let text = area.line(row);
            let to_cursor = if row == area.row() {
                width(area.before_cursor())
            } else {
                0
            };
            // a long line moves to the left so that the cursor stays visible
            let room = usize::from(right.saturating_sub(x + 1)).max(1);
            let left = (to_cursor + 1).saturating_sub(room);
            let end = match checked.filter(|outline| outline.line(row) == text) {
                Some(outline) => FileLine {
                    background: theme.bar,
                    left,
                    ..FileLine::new(outline, row)
                }
                .draw(self.pen, theme, x, y, right),
                None => {
                    let rest: String = text.chars().skip(left).collect();
                    self.pen.put(x, y, right, &rest, theme.base.patch(theme.bar))
                }
            };
            if row + 1 == area.line_count() {
                self.pen.put(end, y, right, &place.behind, theme.faint.patch(theme.bar));
            }
            if row == area.row() {
                let column = u16::try_from(to_cursor - left.min(to_cursor)).unwrap_or(0);
                cursor = Some(((x + column).min(right - 1), y));
            }
        }
        cursor
    }
}

fn lines_below(text: &str, room: usize) -> Vec<String> {
    wrap(text, room.saturating_sub(3))
}
