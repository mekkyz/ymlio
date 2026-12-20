//! The page that takes a map, a list or the documents apart: it shows every file first, and enter writes them.

use super::app::{Mode, View};
use super::engine::{Answer, Question, SplitWish};
use super::field::Field;
use super::look::{FileLine, Key, Layout, cover, first_row, foot, tone_style};
use super::outline::Outline;
use super::pen::{Pen, clean, width16};
use super::session::{Session, Tone, one_problem};
use super::terminal::{Surface, undisturbed};
use super::theme::Theme;
use crate::files::{self, Action, Planned};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui_core::style::Style;
use std::path::Path as Folder;
use std::time::Duration;
use ymlio_core::{Plan, Problem, Result, parse};

/// The rows for the folder, the names and the line below them.
const HEAD: u16 = 4;
const PAGE: isize = 15;

/// What happens to one file, and what it holds.
struct Part {
    name: String,
    action: Action,
    outline: Outline,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Typing {
    Folder,
    Names,
}

pub(super) struct Parts {
    wish: SplitWish,
    /// What is taken apart, in words.
    what: String,
    folder: Field,
    names: Field,
    /// The field that is typed in, and its text from before.
    typing: Option<(Typing, Field)>,
    parts: Vec<Part>,
    plan: Option<Box<Plan>>,
    notes: Vec<String>,
    problem: Option<Problem>,
    row: usize,
    top: usize,
    text_top: usize,
    /// The columns of the list, for the mouse.
    list: u16,
}

impl Parts {
    fn new(wish: SplitWish, what: String, folder: &str) -> Parts {
        Parts {
            wish,
            what,
            folder: Field::new(folder),
            names: Field::default(),
            typing: None,
            parts: Vec::new(),
            plan: None,
            notes: Vec::new(),
            problem: None,
            row: 0,
            top: 0,
            text_top: 0,
            list: 0,
        }
    }

    /// The command that writes the same files.
    fn command(&self, session: &Session) -> String {
        use super::commands::quoted;
        let mut command = format!("ymlio split {}", quoted(&session.name));
        if let Some(at) = &self.wish.at {
            command.push_str(&format!(" --at {}", quoted(&at.to_string())));
        }
        if let Some(names) = &self.wish.names {
            command.push_str(&format!(" --name {}", quoted(names)));
        }
        format!("{command} -o {}", quoted(self.folder_name()))
    }

    /// The command that brings changes of the files back.
    fn command_back(&self, session: &Session) -> String {
        use super::commands::quoted;
        let mut command = format!(
            "ymlio combine {} --into {}",
            quoted(self.folder_name()),
            quoted(&session.name)
        );
        if let Some(at) = &self.wish.at {
            command.push_str(&format!(" --at {}", quoted(&at.to_string())));
        }
        if let Some(names) = &self.wish.names {
            command.push_str(&format!(" --name {}", quoted(names)));
        }
        command
    }

    fn folder_name(&self) -> &str {
        match self.folder.text().trim() {
            "" => ".",
            folder => folder,
        }
    }

    /// Works out the files again, without writing anything.
    fn plan(&mut self, session: &mut Session) {
        let names = self.names.text().trim();
        self.wish.names = (!names.is_empty()).then(|| names.to_string());
        session.engine.ask(Question::Split(self.wish.clone()));
        let plan = session.wait_for(|answer| match answer {
            Answer::Split(plan) => Ok(plan),
            other => Err(other),
        });
        match plan.and_then(|plan| plan) {
            Ok(plan) => {
                self.notes = plan.notes().map(ToString::to_string).collect();
                self.plan = Some(plan);
                self.look_into_folder();
            }
            Err(problem) => {
                self.plan = None;
                self.parts.clear();
                self.problem = Some(problem);
            }
        }
        self.row = self.row.min(self.parts.len().saturating_sub(1));
    }

    fn planned(&self) -> Vec<Planned> {
        let Some(plan) = &self.plan else { return Vec::new() };
        let files = plan
            .files()
            .iter()
            .map(|file| Planned::file(&file.name, file.part.text.as_str()));
        files.chain(plan.folders().iter().map(Planned::folder)).collect()
    }

    /// Finds out which files are there already.
    fn look_into_folder(&mut self) {
        let Some(plan) = &self.plan else { return };
        let options = files::Options {
            dry_run: true,
            force: true,
            ..files::Options::default()
        };
        self.problem = None;
        let outcome = match files::write(Folder::new(self.folder_name()), self.planned(), &options) {
            Ok(outcome) => outcome,
            Err(problems) => {
                self.parts.clear();
                self.problem = Some(one_problem(problems));
                return;
            }
        };
        let texts = plan.files().iter().map(|file| file.part.text.as_str());
        let texts = texts.chain(std::iter::repeat(""));
        self.parts = outcome
            .files
            .iter()
            .zip(texts)
            .map(|(file, text)| Part {
                name: file.name.clone(),
                action: file.action,
                outline: Outline::new(&parse(text)),
            })
            .collect();
    }

    fn count(&self, action: Action) -> usize {
        self.parts.iter().filter(|part| part.action == action).count()
    }

    /// One sentence about all files together.
    fn summary(&self) -> (String, Tone) {
        if let Some(problem) = &self.problem {
            let hint = if problem.hint.is_empty() {
                String::new()
            } else {
                format!(", {}", problem.hint)
            };
            return (format!("{problem}{hint}"), Tone::Bad);
        }
        let (new, other, same) = (
            self.count(Action::Create),
            self.count(Action::Overwrite),
            self.count(Action::Unchanged),
        );
        if other > 0 {
            let files = if other == 1 {
                "1 file there holds something else".to_string()
            } else {
                format!("{other} files there hold something else")
            };
            return (format!("{files}, o overwrites, f takes another folder"), Tone::Warning);
        }
        if new == 0 {
            return (
                format!("all {same} files are there already and say the same"),
                Tone::Good,
            );
        }
        let mut text = if new == 1 {
            "1 new file".to_string()
        } else {
            format!("{new} new files")
        };
        if same > 0 {
            text.push_str(&format!(", {same} are there already"));
        }
        (text, Tone::Good)
    }

    pub(super) fn paste(&mut self, text: &str) {
        match self.typing.as_ref().map(|(typing, _)| *typing) {
            Some(Typing::Folder) => self.folder.insert(text.trim_end()),
            Some(Typing::Names) => self.names.insert(text.trim_end()),
            None => {}
        }
    }

    fn go_to(&mut self, row: usize) {
        self.row = row.min(self.parts.len().saturating_sub(1));
        self.text_top = 0;
    }

    pub(super) fn scroll(&mut self, column: u16, by: isize) {
        if column < self.list {
            self.go_to(self.row.saturating_add_signed(by.signum()));
        } else {
            self.scroll_text(by);
        }
    }

    fn scroll_text(&mut self, by: isize) {
        let lines = self.parts.get(self.row).map_or(0, |part| part.outline.line_count());
        self.text_top = self.text_top.saturating_add_signed(by).min(lines.saturating_sub(1));
    }

    pub(super) fn click(&mut self, x: u16, y: u16) {
        if x < self.list && y >= HEAD && self.typing.is_none() {
            let row = self.top + usize::from(y - HEAD);
            if row < self.parts.len() {
                self.go_to(row);
            }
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
        const FIELD: u16 = 12;
        pen.fill(0..width, 0, theme.bar);
        let x = pen.put(1, 0, width, "take apart ", theme.accent.patch(theme.bar));
        let what = format!("{} › {}", session.name, self.what);
        pen.put(x, 0, width, &clean(&what), theme.base.patch(theme.bar));
        let mut cursor = None;
        let usual_names = if self.wish.by_document {
            "from kind and name, or such as {namespace}/{name}.yml"
        } else {
            "from the keys, or such as {key}-part.yml"
        };
        for (y, typing, key, title, field, usual) in [
            (1, Typing::Folder, "f", "folder", &self.folder, "this folder"),
            (2, Typing::Names, "n", "names", &self.names, usual_names),
        ] {
            let x = pen.put(1, y, width, key, theme.accent);
            pen.put(x + 2, y, width, title, theme.faint);
            let is_typed = self.typing.as_ref().is_some_and(|(now, _)| *now == typing);
            let style = if is_typed {
                theme.base.patch(theme.bar)
            } else {
                theme.base
            };
            if is_typed {
                pen.fill(FIELD..width - 1, y, theme.bar);
                let x = FIELD + width16(field.before_cursor());
                cursor = Some((x.min(width - 1), y));
            }
            if field.text().is_empty() && !is_typed {
                pen.put(FIELD, y, width, usual, theme.faint);
            } else {
                pen.put(FIELD, y, width - 1, field.text(), style);
            }
        }
        for x in 0..width {
            pen.set(x, HEAD - 1, '─', theme.faint);
        }
        self.list = (width * 2 / 5).clamp(20, 60);
        let end = height - 4;
        let room = usize::from(end.saturating_sub(HEAD));
        self.draw_list(pen, theme, HEAD..end, room);
        self.draw_text(pen, theme, HEAD..end, width);
        let (summary, tone) = self.summary();
        pen.put(1, end, width, &clean(&summary), tone_style(theme, tone));
        if let Some(note) = self.notes.first().filter(|_| self.problem.is_none()) {
            let more = match self.notes.len() - 1 {
                0 => String::new(),
                more => format!(" (and {more} more notes)"),
            };
            pen.put(1, end + 1, width, &clean(&format!("{note}{more}")), theme.faint);
        }
        let x = pen.put(1, end + 2, width, "the same as  ", theme.faint);
        pen.put(x, end + 2, width, &clean(&self.command(session)), theme.base);
        let long = match &session.message {
            Some((tone, text)) => Some((text.clone(), tone_style(theme, *tone))),
            // a problem can be long, and it is all that counts then
            None => self.problem.as_ref().map(|_| (summary, theme.error)),
        };
        if let Some((text, style)) = long {
            cover(pen, theme, end + 2, width, &clean(&text), style);
        }
        let keys = if self.typing.is_some() {
            vec![
                Key::new("enter", "take it", KeyCode::Enter),
                Key::new("esc", "leave it as it was", KeyCode::Esc),
            ]
        } else {
            self.keys()
        };
        foot(pen, theme, layout, height - 1, width, keys, &[]);
        cursor
    }

    fn keys(&self) -> Vec<Key> {
        let mut keys = Vec::new();
        if self.count(Action::Overwrite) > 0 {
            keys.push(Key::letter("o", "overwrite them"));
        } else if self.count(Action::Create) > 0 {
            keys.push(Key::new("enter", "write the files", KeyCode::Enter));
        }
        keys.extend([
            Key::letter("f", "folder"),
            Key::letter("n", "names").rank(3),
            Key::new("↑↓", "look at them", KeyCode::Down).rank(1),
            Key::letter("y", "copy the command").rank(2),
            Key::new("esc", "back", KeyCode::Esc),
        ]);
        keys
    }

    fn draw_list(&mut self, pen: &mut Pen, theme: &Theme, rows: std::ops::Range<u16>, room: usize) {
        let right = self.list - 1;
        self.top = first_row(self.top, self.row, room, self.parts.len());
        let parts = self.parts.iter().enumerate().skip(self.top);
        for y in rows.clone() {
            pen.set(self.list, y, '│', theme.faint);
        }
        for ((number, part), y) in parts.zip(rows) {
            let is_chosen = number == self.row;
            let background = if is_chosen { theme.chosen } else { Style::new() };
            if is_chosen {
                pen.fill(0..right + 1, y, background);
                pen.set(0, y, '▌', theme.on(theme.accent, background));
            }
            let (word, style) = match part.action {
                Action::Create => ("new", theme.good),
                Action::Overwrite => ("other", theme.warning),
                Action::Remove => ("goes", theme.error),
                Action::Unchanged => ("same", theme.faint),
            };
            let end = pen.put_right(2, y, right, word, theme.on(style, background));
            pen.put(2, y, end - 1, &clean(&part.name), theme.on(theme.base, background));
        }
    }

    fn draw_text(&self, pen: &mut Pen, theme: &Theme, rows: std::ops::Range<u16>, width: u16) {
        let Some(part) = self.parts.get(self.row) else { return };
        if part.name.ends_with('/') {
            pen.put(self.list + 2, rows.start, width, "an empty folder", theme.faint);
            return;
        }
        for (line, y) in (self.text_top..part.outline.line_count()).zip(rows) {
            FileLine {
                outline: &part.outline,
                line,
                background: Style::new(),
                left: 0,
                marked: Vec::new(),
            }
            .draw(pen, theme, self.list + 2, y, width);
        }
    }
}

/// What the key `p` takes apart: the chosen map or list, or the documents of a file with several.
fn wish_for(session: &Session) -> Result<(SplitWish, String, String)> {
    let outline = &session.outline;
    if outline.problem.is_some() {
        return Err(Problem::new(
            "unreadable",
            "first the file has to be readable",
            "i or e opens the line with the mistake",
        ));
    }
    if outline.is_template {
        let message = "this is a template and stays in one piece";
        return Err(Problem::new(
            "template",
            message,
            "take apart what the template produces",
        ));
    }
    let file = Folder::new(&session.name);
    let stem = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    if outline.has_several_documents() {
        let wish = SplitWish {
            by_document: true,
            ..SplitWish::default()
        };
        return Ok((wish, "one file for each document".into(), stem));
    }
    let Some(here) = session.here else {
        return Err(Problem::new("nothing-to-split", "the file is empty", ""));
    };
    let entry = outline.entry(here);
    let around = if entry.is_collection() {
        Some(here)
    } else {
        entry.parent
    };
    let at = around
        .and_then(|around| outline.path(around))
        .filter(|at| !at.is_empty());
    let count = around.map_or(0, |around| outline.entry(around).count);
    let what = match &at {
        Some(at) => format!("{at}, {count} entries"),
        None => format!("all {count} entries"),
    };
    let folder = match at.as_ref().and_then(|at| at.steps().last()) {
        Some(ymlio_core::Step::Key(key)) if is_good_name(key) => key.clone(),
        _ => stem,
    };
    let wish = SplitWish {
        at,
        ..SplitWish::default()
    };
    Ok((wish, what, folder))
}

fn is_good_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|letter| letter.is_alphanumeric() || "._-".contains(letter))
}

impl<S: Surface> View<S> {
    pub(super) fn start_parts(&mut self) {
        if self.session.is_changed() {
            let text = "first save your changes with s, so that the files are made from what is written";
            return self.session.say(Tone::Warning, text);
        }
        let (wish, what, folder) = match wish_for(&self.session) {
            Ok(wish) => wish,
            Err(problem) => return self.session.say_problem(&problem),
        };
        let around = Folder::new(&self.session.name).parent().unwrap_or(Folder::new(""));
        let mut parts = Parts::new(wish, what, &around.join(folder).to_string_lossy());
        self.announce("working out the files …");
        parts.plan(&mut self.session);
        self.session.message = None;
        // without a plan and without a name that could change it there is nothing to show
        let can_be_named = matches!(&parts.problem, Some(problem) if CAN_BE_NAMED.contains(&problem.code));
        match &parts.problem {
            Some(problem) if parts.plan.is_none() && !can_be_named => {
                let problem = problem.clone();
                self.session.say_problem(&problem);
            }
            _ => self.mode = Mode::Parts(Box::new(parts)),
        }
    }

    pub(super) fn press_parts(&mut self, key: KeyEvent, mut parts: Box<Parts>) {
        self.session.message = None;
        if let Some((typing, before)) = parts.typing.take() {
            let field = match typing {
                Typing::Folder => &mut parts.folder,
                Typing::Names => &mut parts.names,
            };
            match key.code {
                KeyCode::Enter | KeyCode::Tab => {
                    self.announce("working out the files …");
                    match typing {
                        Typing::Folder => parts.look_into_folder(),
                        Typing::Names => parts.plan(&mut self.session),
                    }
                }
                KeyCode::Esc => *field = before,
                _ => {
                    field.press(&key);
                    parts.typing = Some((typing, before));
                }
            }
            self.mode = Mode::Parts(parts);
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return,
            KeyCode::Enter => {
                if self.write_parts(&parts, false) {
                    return;
                }
            }
            KeyCode::Char('o') if parts.count(Action::Overwrite) > 0 => {
                if self.write_parts(&parts, true) {
                    return;
                }
            }
            KeyCode::Char('f') => parts.typing = Some((Typing::Folder, parts.folder.clone())),
            KeyCode::Char('n') => parts.typing = Some((Typing::Names, parts.names.clone())),
            KeyCode::Char('y') => {
                let command = parts.command(&self.session);
                self.copy(&command, "the command is in the clipboard".into());
            }
            KeyCode::Down | KeyCode::Char('j') => parts.go_to(parts.row + 1),
            KeyCode::Up | KeyCode::Char('k') => parts.go_to(parts.row.saturating_sub(1)),
            KeyCode::Home | KeyCode::Char('g') => parts.go_to(0),
            KeyCode::End | KeyCode::Char('G') => parts.go_to(usize::MAX),
            KeyCode::PageDown | KeyCode::Char(' ') => parts.scroll_text(PAGE),
            KeyCode::PageUp => parts.scroll_text(-PAGE),
            _ => {}
        }
        self.mode = Mode::Parts(parts);
    }

    /// Writes the files and says how changes come back. False if nothing was written.
    fn write_parts(&mut self, parts: &Parts, overwrites: bool) -> bool {
        let others = parts.count(Action::Overwrite);
        if parts.problem.is_some() || others > 0 && !overwrites {
            let (text, tone) = parts.summary();
            self.session.say(tone, text);
            return false;
        }
        match self
            .session
            .write_files(parts.folder_name(), parts.planned(), overwrites)
        {
            Ok(written) => {
                let files = match written {
                    1 => "1 file is".to_string(),
                    count => format!("{count} files are"),
                };
                let back = parts.command_back(&self.session);
                let text = format!("{files} in {}, changes come back with {back}", parts.folder_name());
                self.session.say(Tone::Good, text);
                true
            }
            Err(problem) => {
                self.session.say_problem(&problem);
                false
            }
        }
    }
}

/// Problems that another pattern for the names can solve.
const CAN_BE_NAMED: [&str; 4] = ["same-file", "file-name", "no-name", "wrong-name"];

impl Session {
    /// Writes new files below a folder, all of them or none. Returns how many there are.
    pub(super) fn write_files(&self, folder: &str, planned: Vec<Planned>, force: bool) -> Result<usize> {
        let count = planned.len();
        let options = files::Options {
            force,
            wait: Duration::from_secs(5),
            new_mode: self.rights(),
            ..files::Options::default()
        };
        let outcome = undisturbed(|| files::write(Folder::new(folder), planned, &options));
        outcome.map(|_| count).map_err(one_problem)
    }

    /// The parts of a file that only one person can read must not be open for everybody.
    fn rights(&self) -> u32 {
        const USUAL: u32 = 0o644;
        #[cfg(unix)]
        if let Some(found) = self.file().and_then(|file| std::fs::metadata(file).ok()) {
            return std::os::unix::fs::PermissionsExt::mode(&found.permissions()) & 0o666;
        }
        USUAL
    }
}

/// Takes the chosen entry apart for the plain way of working. Returns the number of files and their folder.
pub(super) fn split_plainly(session: &mut Session, folder: &str) -> Result<(usize, String)> {
    let (wish, what, usual) = wish_for(session)?;
    let around = Folder::new(&session.name).parent().unwrap_or(Folder::new(""));
    let folder = if folder.is_empty() {
        around.join(usual).to_string_lossy().into_owned()
    } else {
        folder.to_string()
    };
    let mut parts = Parts::new(wish, what, &folder);
    parts.plan(session);
    if let Some(problem) = parts.problem {
        return Err(problem);
    }
    let count = session.write_files(parts.folder_name(), parts.planned(), false)?;
    Ok((count, folder))
}
