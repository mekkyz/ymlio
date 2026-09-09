//! What is said about the chosen entry, and the line above the keys.

use super::{Cursor, Layout, Page};
use crate::command_line::shell_word;
use crate::view::app::Mode;
use crate::view::field::Field;
use crate::view::outline::Holds;
use crate::view::pen::{clean, width, width16, wrap};
use crate::view::session::Tone;
use crate::view::widgets::{cover, tone_style};
use confq_core::program::PROGRAM;
use ratatui_core::style::Style;
use std::ops::Range;

impl Page<'_, '_> {
    pub(super) fn details(&mut self, layout: &Layout, rows: Range<u16>) {
        const NAMES: u16 = 11;
        let (theme, session, outline) = (self.theme, self.session, &self.session.outline);
        let right = layout.tree.end;
        for x in 0..right {
            self.pen.set(x, rows.start, '─', theme.faint);
        }
        self.pen.put(1, rows.start, right, " about this part ", theme.faint);
        let Some(here) = session.here else { return };
        let entry = outline.entry(here);
        let (first, last) = outline.lines_of(here);
        let mut facts: Vec<(&str, String, Style)> = vec![
            ("path", outline.path_for_people(here), theme.base),
            (
                "kind",
                format!("{}, {}", outline.describe(here), lines_in_words(first, last)),
                theme.base,
            ),
        ];
        if let Some(trap) = session.trap(here) {
            facts.push(("trap", trap.message.clone(), theme.warning));
            facts.push(("help", trap.fix.clone(), theme.base));
        }
        if let Some(why) = &session.why {
            for hop in &why.way {
                let name = hop.anchor.as_ref().map_or("a map", |anchor| anchor.as_str());
                facts.push(("from", format!("{name}, line {}", hop.target.line), theme.alias));
            }
            if let [reader] = why.readers.as_slice()
                && reader.reads.starts_with("the number")
                && !reader.reads.ends_with(&format!(" {}", entry.text))
            {
                facts.push(("read as", reader.reads.clone(), theme.base));
            }
        }
        if !entry.anchor.is_empty() {
            let users: Vec<_> = outline
                .users(here)
                .into_iter()
                .map(|id| outline.path_for_people(id))
                .collect();
            let users = if users.is_empty() {
                "nobody".into()
            } else {
                users.join(", ")
            };
            facts.push(("used by", users, theme.alias));
        }
        if let Some(target) = outline.target(here) {
            facts.push(("points to", outline.path_for_people(target), theme.alias));
        }
        if let Some(path) = outline.path(here).filter(|path| !path.is_empty() && !entry.is_double) {
            let (file, path) = (shell_word(&session.name), shell_word(&path.to_string()));
            let document = if outline.has_several_documents() {
                format!(" --document {}", entry.document + 1)
            } else {
                String::new()
            };
            facts.push(("command", format!("{PROGRAM} get {file} {path}{document}"), theme.faint));
        }
        let mut y = rows.start + 1;
        for (name, text, style) in facts {
            let room = usize::from(right.saturating_sub(NAMES + 2));
            for (number, piece) in wrap(&clean(&text), room).into_iter().enumerate() {
                if y >= rows.end {
                    return;
                }
                if number == 0 {
                    self.pen.put(1, y, right, name, theme.faint);
                }
                self.pen.put(NAMES, y, right, &piece, style);
                y += 1;
            }
        }
    }

    pub(super) fn status(&mut self, y: u16) -> Cursor {
        let (theme, session) = (self.theme, self.session);
        if let Mode::Find { field, .. } = self.mode {
            return Some(self.find_line(field, y));
        }
        if let Mode::Area(area) = self.mode
            && session.message.is_none()
        {
            let problem = session.checked.as_ref().and_then(|outline| outline.problem.as_ref());
            let (text, style) = match problem {
                Some(problem) => {
                    let line = problem.place.map_or(1, |place| place.line) + area.place.first;
                    (format!("line {line}: {}", problem.message), theme.error)
                }
                None if session.checked.is_none() => ("reading …".into(), theme.faint),
                None => ("this fits".into(), theme.good),
            };
            self.pen.put(1, y, self.width, &clean(&text), style);
            return None;
        }
        let mut right = self.width;
        if !session.found.is_empty() && matches!(self.mode, Mode::Look) {
            let here = session.here.unwrap_or(0);
            let count = session.found.len();
            let text = match session.found.binary_search(&here) {
                Ok(number) => format!("match {} of {count}", number + 1),
                Err(_) if count == 1 => "1 match".into(),
                Err(_) => format!("{count} matches"),
            };
            let start = right.saturating_sub(width16(&text) + 9);
            let about = session
                .message
                .as_ref()
                .map_or_else(|| self.about_here().0, |(_, text)| text.clone());
            let needed = width(&about) + 2;
            if usize::from(start) > needed {
                let x = self.pen.put(start, y, right, &text, theme.faint);
                let x = self.pen.put(x + 2, y, right, "n", theme.accent);
                self.pen.put(x + 1, y, right, "next", theme.faint);
                right = start - 1;
            }
        }
        if let Some((tone, text)) = &session.message {
            let x = self.message(y, right, text, tone_style(theme, *tone));
            let offer = "   u undoes it";
            let is_change = session.has_steps() && session.is_changed() && matches!(self.mode, Mode::Look);
            if *tone == Tone::Good && is_change && x + width16(offer) <= right {
                self.pen.put(x, y, right, offer, theme.faint);
            }
            return None;
        }
        let (text, style) = self.about_here();
        self.message(y, right, &text, style);
        None
    }

    /// A long one covers the lines above it instead of losing its end. Returns the next column.
    fn message(&mut self, y: u16, right: u16, text: &str, style: Style) -> u16 {
        let text = clean(text);
        if width(&text) < usize::from(right) {
            return self.pen.put(1, y, right, &text, style);
        }
        cover(self.pen, self.theme, y, self.width, &text, style)
    }

    fn about_here(&self) -> (String, Style) {
        let (theme, session, outline) = (self.theme, self.session, &self.session.outline);
        if let Some(line) = session.problem_place() {
            let text = format!("only what is above line {} is sure, i opens the place", line + 1);
            return (text, theme.warning);
        }
        let Some(here) = session.here else {
            return (String::new(), theme.faint);
        };
        if let Some(warning) = session.warning(here) {
            return (format!("! {warning}"), theme.warning);
        }
        let entry = outline.entry(here);
        let (first, last) = outline.lines_of(here);
        let mut text = format!("{}, {}", outline.describe(here), lines_in_words(first, last));
        if entry.holds == Holds::Alias {
            text = format!("{} points to another place, enter goes there", entry.text);
        }
        match outline.users(here).len() {
            _ if entry.anchor.is_empty() => {}
            0 => text.push_str(&format!(", nobody uses the anchor &{}", entry.anchor)),
            1 => text.push_str(&format!(", 1 other place uses it as *{}", entry.anchor)),
            count => text.push_str(&format!(", {count} other places use it as *{}", entry.anchor)),
        }
        (text, theme.faint)
    }

    fn find_line(&mut self, field: &Field, y: u16) -> (u16, u16) {
        let (theme, session) = (self.theme, self.session);
        let x = self.pen.put(1, y, self.width, "find ", theme.accent);
        let end = self.pen.put(x, y, self.width - 14, field.text(), theme.base);
        let (text, style) = if session.words.is_empty() {
            (
                "names, values and comments, several words are possible".into(),
                theme.faint,
            )
        } else if !session.found_lines.is_empty() {
            let number = session.found_lines.partition_point(|line| *line <= session.line);
            (format!("{number} of {}", session.found_lines.len()), theme.faint)
        } else if session.found.is_empty() {
            ("nothing found".into(), theme.warning)
        } else {
            let here = session.here.and_then(|here| session.found.binary_search(&here).ok());
            let number = here.map_or(0, |number| number + 1);
            (format!("{number} of {}", session.found.len()), theme.faint)
        };
        if session.words.is_empty() {
            self.pen.put(end + 2, y, self.width, &text, style);
        } else {
            self.pen.put_right(end + 1, y, self.width - 1, &text, style);
        }
        ((x + width16(field.before_cursor())).min(self.width - 14), y)
    }
}

fn lines_in_words(first: usize, last: usize) -> String {
    if first == last {
        format!("line {}", first + 1)
    } else {
        format!("lines {} to {}", first + 1, last + 1)
    }
}
