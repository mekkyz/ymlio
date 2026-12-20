//! The page with the older values of an entry. Where they come from is the business of somebody else: the program gives the
//! view a [`History`], which reads them from git.

use super::app::{Mode, View};
use super::look::{Key, Layout, cover, first_row, foot, tone_style};
use super::pen::{Pen, clean, width, wrap};
use super::session::{Session, Tone};
use super::terminal::Surface;
use super::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui_core::style::{Modifier, Style};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use ymlio_core::{Problem, Result};

/// Finds the older values of an entry. It runs in a thread of its own and may take its time.
pub type History = fn(&PastQuestion) -> Result<Past>;

/// Which entry somebody asks about.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PastQuestion {
    /// The file as it was named.
    pub file: PathBuf,
    /// The number of the document, the first one is 0. `None` if there is only one.
    pub document: Option<usize>,
    /// The path of the entry.
    pub path: String,
}

/// The commit that made a change.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PastCommit {
    /// Its id.
    pub id: String,
    /// Who made it.
    pub author: String,
    /// The day, such as `2026-12-20`, also with a time behind it.
    pub date: String,
    /// The first line of its message.
    pub subject: String,
}

/// One change of the entry.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PastChange {
    /// `None` for a change that is not committed yet.
    pub commit: Option<PastCommit>,
    /// One word such as "changed" or "added".
    pub kind: String,
    /// The value before, as it is written.
    pub old: Option<String>,
    /// The value after.
    pub new: Option<String>,
    /// Where it happened, if that is another place than the one somebody asks about: an entry below it, an older key or
    /// another file.
    pub place: Option<String>,
}

/// The changes of an entry, the newest one first.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Past {
    /// The changes.
    pub changes: Vec<PastChange>,
    /// What else is worth knowing, in whole sentences.
    pub notes: Vec<String>,
}

pub(super) struct PastPage {
    path: String,
    /// Where the answer comes from, until it is there.
    open: Option<Receiver<Result<Past>>>,
    past: Past,
    problem: Option<Problem>,
    row: usize,
    top: usize,
}

const DATE: usize = 10;
/// A window with so many columns has room for the names of the authors.
const WIDE: u16 = 100;
const AUTHOR: u16 = 16;
/// The rows that tell more about one change.
const ABOUT: u16 = 8;

impl PastPage {
    fn start(history: History, question: PastQuestion) -> PastPage {
        let (ready, open) = channel();
        let path = question.path.clone();
        std::thread::spawn(move || {
            // nobody waits any more if the page is closed
            let _ = ready.send(history(&question));
        });
        PastPage {
            path,
            open: Some(open),
            past: Past::default(),
            problem: None,
            row: 0,
            top: 0,
        }
    }

    pub(super) fn is_waiting(&self) -> bool {
        self.open.is_some()
    }

    /// Takes the answer if it is there. True if there is something new to draw.
    pub(super) fn take_answer(&mut self) -> bool {
        let Some(open) = &self.open else { return false };
        match open.try_recv() {
            Ok(Ok(past)) => self.past = past,
            Ok(Err(problem)) => self.problem = Some(problem),
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                let message = "the older values could not be read because of a mistake in ymlio";
                self.problem = Some(Problem::new("mistake", message, "please report it"));
            }
        }
        self.open = None;
        true
    }

    #[cfg(test)]
    pub(super) fn wait(&mut self) {
        while self.is_waiting() {
            self.take_answer();
            std::thread::yield_now();
        }
    }

    pub(super) fn scroll(&mut self, by: isize) {
        self.go_to(self.row.saturating_add_signed(by.signum()));
    }

    fn go_to(&mut self, row: usize) {
        self.row = row.min(self.past.changes.len().saturating_sub(1));
    }

    pub(super) fn click(&mut self, y: u16) {
        let row = self.top + usize::from(y.saturating_sub(1));
        if y > 0 && row < self.past.changes.len() {
            self.row = row;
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
        let x = pen.put(1, 0, width, "older values ", theme.accent.patch(theme.bar));
        let title = clean(&format!("{} › {}", session.name, self.path));
        let x = pen.put(x, 0, width, &title, theme.base.patch(theme.bar));
        let changes = self.past.changes.len();
        if changes > 0 {
            let text = if changes == 1 {
                "1 change".into()
            } else {
                format!("{changes} changes")
            };
            pen.put_right(x + 2, 0, width - 1, &text, theme.faint.patch(theme.bar));
        }
        let end = height - 2;
        let text = match (&self.open, &self.problem) {
            (Some(_), _) => Some(("reading the history …".to_string(), theme.faint)),
            (None, Some(problem)) if problem.hint.is_empty() => Some((problem.to_string(), theme.error)),
            (None, Some(problem)) => Some((format!("{problem}, {}", problem.hint), theme.error)),
            (None, None) if changes == 0 => Some(("nothing was changed here".into(), theme.faint)),
            (None, None) => None,
        };
        if let Some((text, style)) = text {
            for (line, y) in wrap(&clean(&text), usize::from(width) - 2).iter().zip(2..end) {
                pen.put(1, y, width, line, style);
            }
        } else {
            let about = if end > ABOUT + 4 { end - ABOUT } else { end };
            self.draw_list(pen, theme, 1..about, width);
            self.draw_change(pen, theme, about..end, width);
        }
        let status = match &session.message {
            Some((tone, text)) => Some((text.as_str(), tone_style(theme, *tone))),
            None => self.past.notes.first().map(|note| (note.as_str(), theme.faint)),
        };
        if let Some((text, style)) = status {
            cover(pen, theme, end, width, &clean(text), style);
        }
        let mut keys = Vec::new();
        if changes > 0 {
            keys.push(Key::new("↑↓", "choose", KeyCode::Down));
            keys.push(Key::letter("y", "copy the commit"));
        }
        keys.push(Key::new("esc", "back", KeyCode::Esc));
        foot(pen, theme, layout, height - 1, width, keys, &[]);
        None
    }

    fn draw_list(&mut self, pen: &mut Pen, theme: &Theme, rows: std::ops::Range<u16>, right: u16) {
        let room = rows.len();
        self.top = first_row(self.top, self.row, room, self.past.changes.len());
        let kinds = self
            .past
            .changes
            .iter()
            .map(|change| width(&change.kind))
            .max()
            .unwrap_or(0);
        let kinds = u16::try_from(kinds).unwrap_or(0);
        for ((number, change), y) in self.past.changes.iter().enumerate().skip(self.top).zip(rows) {
            let is_chosen = number == self.row;
            let background = if is_chosen { theme.chosen } else { Style::new() };
            if is_chosen {
                pen.fill(0..right, y, background);
                pen.set(0, y, '▌', theme.on(theme.accent, background));
            }
            let date = match &change.commit {
                Some(commit) => commit.date.chars().take(DATE).collect(),
                None => "not yet".to_string(),
            };
            pen.put(2, y, right, &date, theme.on(theme.faint, background));
            let x = 4 + u16::try_from(DATE).unwrap_or(0);
            pen.put(x, y, right, &change.kind, theme.on(theme.base, background));
            let mut x = x + kinds + 2;
            if let Some(author) = change
                .commit
                .as_ref()
                .map(|commit| clean(&commit.author))
                .filter(|_| right >= WIDE)
            {
                pen.put(x, y, x + AUTHOR, &author, theme.on(theme.faint, background));
                x += AUTHOR + 2;
            }
            if let Some(place) = &change.place {
                x = pen.put(x, y, right, &format!("{place}  "), theme.on(theme.key, background));
            }
            let old = theme.error.remove_modifier(Modifier::BOLD);
            if let Some(value) = &change.old {
                x = pen.put(x, y, right, &one_line(value), theme.on(old, background));
                if change.new.is_some() {
                    x = pen.put(x, y, right, " → ", theme.on(theme.faint, background));
                }
            }
            if let Some(value) = &change.new {
                pen.put(x, y, right, &one_line(value), theme.on(theme.good, background));
            }
        }
    }

    /// Everything about the chosen change.
    fn draw_change(&self, pen: &mut Pen, theme: &Theme, rows: std::ops::Range<u16>, right: u16) {
        const NAMES: u16 = 10;
        let Some(change) = self.past.changes.get(self.row).filter(|_| !rows.is_empty()) else {
            return;
        };
        for x in 0..right {
            pen.set(x, rows.start, '─', theme.faint);
        }
        let mut facts: Vec<(&str, String)> = Vec::new();
        match &change.commit {
            Some(commit) => {
                let id: String = commit.id.chars().take(12).collect();
                facts.push(("commit", format!("{id}  {}  {}", commit.date, commit.author)));
                facts.push(("message", commit.subject.clone()));
            }
            None => facts.push(("commit", "this change is not committed yet".into())),
        }
        facts.extend(change.place.iter().map(|place| ("place", place.clone())));
        facts.extend(change.old.iter().map(|value| ("before", one_line(value))));
        facts.extend(change.new.iter().map(|value| ("after", one_line(value))));
        let mut y = rows.start + 1;
        for (name, text) in facts {
            for (number, line) in wrap(&clean(&text), usize::from(right - NAMES - 1)).iter().enumerate() {
                if y >= rows.end {
                    return;
                }
                if number == 0 {
                    pen.put(1, y, right, name, theme.faint);
                }
                pen.put(NAMES, y, right, line, theme.base);
                y += 1;
            }
        }
    }
}

fn one_line(value: &str) -> String {
    super::outline::first_line(value.trim_end())
}

impl<S: Surface> View<S> {
    pub(super) fn start_past(&mut self) {
        let outline = &self.session.outline;
        let (Some(history), Some(file)) = (self.options.history, self.session.file()) else {
            return self.session.say(Tone::Information, "there are no older values here");
        };
        let Some(here) = self.session.here else { return };
        let Some(path) = outline.path(here) else {
            return self
                .session
                .say(Tone::Information, "no path leads here, so nothing is known about it");
        };
        let question = PastQuestion {
            file: file.to_path_buf(),
            document: outline.has_several_documents().then(|| outline.entry(here).document),
            path: path.to_string(),
        };
        self.mode = Mode::Past(Box::new(PastPage::start(history, question)));
    }

    pub(super) fn press_past(&mut self, key: KeyEvent, mut page: Box<PastPage>) {
        const PAGE: usize = 10;
        self.session.message = None;
        match key.code {
            KeyCode::Esc | KeyCode::Char('q' | 'h') => return,
            KeyCode::Down | KeyCode::Char('j') => page.go_to(page.row + 1),
            KeyCode::Up | KeyCode::Char('k') => page.go_to(page.row.saturating_sub(1)),
            KeyCode::PageDown | KeyCode::Char(' ') => page.go_to(page.row + PAGE),
            KeyCode::PageUp => page.go_to(page.row.saturating_sub(PAGE)),
            KeyCode::Home | KeyCode::Char('g') => page.go_to(0),
            KeyCode::End | KeyCode::Char('G') => page.go_to(usize::MAX),
            KeyCode::Char('y') => {
                let commit = page.past.changes.get(page.row).and_then(|change| change.commit.clone());
                match commit {
                    Some(commit) => self.copy(&commit.id, "the commit is in the clipboard".into()),
                    None => self.session.say(Tone::Information, "this change is not committed yet"),
                }
            }
            _ => {}
        }
        self.mode = Mode::Past(page);
    }
}
