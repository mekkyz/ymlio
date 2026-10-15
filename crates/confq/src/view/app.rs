//! The view as a whole: it waits for keys, hands them to the page that is open, and draws.

use super::Options;
use super::area::Area;
use super::engine::{Action, Change};
use super::field::Field;
use super::keys;
use super::look::Layout;
use super::outline::{EntryId, Holds};
use super::parts::Parts;
use super::past::PastPage;
use super::pen::Pen;
use super::review::Review;
use super::session::{Focus, Misfit, Saved, Session, Tone};
use super::terminal::{LateAnswer, Screen, Surface};
use super::theme::Theme;
use crate::editor::file_name;
use confq_core::{Path, Problem, ReadAs, Result};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui_core::terminal::Frame;
use std::io;
use std::time::{Duration, Instant};

const SMALLEST: (u16, u16) = (40, 8);

pub(super) enum Mode {
    Look,
    /// `from` is the entry to go back to.
    Find {
        field: Field,
        from: Option<EntryId>,
    },
    Value {
        entry: EntryId,
        field: Field,
        read_as: ReadAs,
        problem: Option<String>,
    },
    Add {
        around: EntryId,
        field: Field,
        problem: Option<String>,
    },
    Area(Box<Area>),
    Review(Review),
    Leave,
    /// Another program has written the file. These own changes do not fit there.
    Outside(Vec<Misfit>),
    /// The text from the editor does not fit.
    Broken {
        target: Change,
        text: String,
        problem: Problem,
    },
    Keys {
        top: usize,
    },
    Parts(Box<Parts>),
    Past(Box<PastPage>),
}

pub(super) struct View<S: Surface> {
    pub(super) session: Session,
    pub(super) mode: Mode,
    pub(super) layout: Layout,
    pub(super) theme: Theme,
    pub(super) surface: S,
    pub(super) options: Options,
    pub(super) is_over: bool,
    size: (u16, u16),
}

enum Edited {
    Part(Change, String),
    Whole,
}

pub(super) fn run(session: Session, options: &Options) -> io::Result<()> {
    // the terminal can only be asked before it is taken over
    let theme = Theme::choose(options.colours);
    let screen = Screen::open(!options.without_mouse)?;
    let mut view = View::new(session, theme, screen, options.clone());
    view.welcome();
    view.work()
}

impl<S: Surface> View<S> {
    pub(super) fn new(session: Session, theme: Theme, surface: S, options: Options) -> View<S> {
        View {
            session,
            mode: Mode::Look,
            layout: Layout::default(),
            theme,
            surface,
            options,
            is_over: false,
            size: SMALLEST,
        }
    }

    pub(super) fn welcome(&mut self) {
        if !self.session.can_save() {
            let text = "this came from standard input and cannot be saved, s shows the changes as a command";
            self.session.say(Tone::Warning, text);
        } else if self.session.is_top_of_page && self.session.message.is_none() {
            let text = "this is the YAML at the top, the page below it stays as it is";
            self.session.say(Tone::Information, text);
        } else if self.session.outline.problem.is_none() && self.session.message.is_none() {
            let text = "changes are only here until s saves them, a closed terminal loses them";
            self.session.say(Tone::Information, text);
        }
    }

    fn work(&mut self) -> io::Result<()> {
        /// How often it looks for an answer that is on its way, and for a file that another program changed.
        const SOON: Duration = Duration::from_millis(30);
        const LATER: Duration = Duration::from_millis(700);
        let mut late = LateAnswer::default();
        let mut has_looked = Instant::now();
        while !self.is_over {
            self.draw()?;
            loop {
                if event::poll(if self.is_waiting() { SOON } else { LATER })? {
                    let mut event = event::read()?;
                    loop {
                        if !late.is_part(&event) {
                            self.take(event);
                        }
                        if self.is_over || !event::poll(Duration::ZERO)? {
                            break;
                        }
                        event = event::read()?;
                    }
                    break;
                }
                let has_answers = self.session.take_answers();
                let mut is_new = has_answers || self.take_past();
                if has_looked.elapsed() >= LATER {
                    has_looked = Instant::now();
                    let is_looking = matches!(self.mode, Mode::Look);
                    is_new |= self.session.look_outside(is_looking);
                }
                if is_new {
                    break;
                }
            }
        }
        Ok(())
    }

    fn is_waiting(&self) -> bool {
        let reads_past = matches!(&self.mode, Mode::Past(page) if page.is_waiting());
        self.session.is_waiting() || reads_past
    }

    fn take_past(&mut self) -> bool {
        match &mut self.mode {
            Mode::Past(page) => page.take_answer(),
            _ => false,
        }
    }

    pub(super) fn take(&mut self, event: Event) {
        match event {
            Event::Resize(width, height) => self.size = (width, height),
            Event::Mouse(_) | Event::Paste(_) if self.is_too_small() => {}
            Event::Key(key) if key.kind != KeyEventKind::Release => self.press(key),
            Event::Mouse(mouse) => self.take_mouse(mouse),
            Event::Paste(text) => self.paste(&text),
            _ => {}
        }
    }

    fn is_too_small(&self) -> bool {
        self.size.0 < SMALLEST.0 || self.size.1 < SMALLEST.1
    }

    /// Nobody sees what a key does here, so only leaving works.
    fn press_too_small(&mut self, key: KeyEvent) {
        match (key.code, &self.mode) {
            (KeyCode::Char('x'), Mode::Leave) => self.is_over = true,
            (KeyCode::Esc, Mode::Leave) => self.mode = Mode::Look,
            (KeyCode::Char('q'), Mode::Look) if self.session.is_changed() => self.mode = Mode::Leave,
            (KeyCode::Char('q'), Mode::Look) => self.is_over = true,
            _ => {}
        }
    }

    pub(super) fn draw(&mut self) -> io::Result<()> {
        if matches!(self.mode, Mode::Look) && self.layout.has_details {
            self.session.ask_why();
        }
        let View {
            session,
            mode,
            layout,
            theme,
            surface,
            size,
            ..
        } = self;
        layout.rest = (0, 0);
        let mut has_cursor = false;
        surface.draw(&mut |frame: &mut Frame| {
            let area = frame.area();
            let (width, height) = (area.width, area.height);
            *size = (width, height);
            let mut pen = Pen {
                buffer: frame.buffer_mut(),
            };
            let cursor = if width < SMALLEST.0 || height < SMALLEST.1 {
                pen.put(0, 0, width, "this window is too small,", theme.warning);
                pen.put(0, 1, width, "40 columns and 8 lines are needed", theme.base);
                if matches!(mode, Mode::Leave) {
                    pen.put(0, 2, width, "not saved: x leaves, esc stays", theme.warning);
                }
                None
            } else {
                match mode {
                    Mode::Review(review) => {
                        review.draw(&mut pen, theme, layout, session, (width, height));
                        None
                    }
                    Mode::Keys { top } => {
                        keys::draw(&mut pen, theme, layout, top, (width, height));
                        None
                    }
                    Mode::Parts(parts) => parts.draw(&mut pen, theme, layout, session, (width, height)),
                    Mode::Past(page) => {
                        page.draw(&mut pen, theme, layout, session, (width, height));
                        None
                    }
                    _ => super::look::draw(&mut pen, theme, layout, session, mode, (width, height)),
                }
            };
            theme.make_readable(frame.buffer_mut());
            has_cursor = cursor.is_some();
            if let Some(cursor) = cursor {
                frame.set_cursor_position(cursor);
            }
        })?;
        if has_cursor { Ok(()) } else { surface.rest(layout.rest) }
    }

    /// Only for a long text, where the next step takes a moment.
    pub(super) fn announce(&mut self, text: &str) {
        if self.session.is_long() {
            self.session.say(Tone::Information, text);
            // if this cannot be drawn, the next time tells it
            let _ = self.draw();
            self.session.message = None;
        }
    }

    pub(super) fn copy(&mut self, text: &str, what: String) {
        match self.surface.copy(text) {
            Ok(()) => self.session.say(Tone::Good, what),
            Err(error) => self.session.say(Tone::Bad, format!("nothing is copied: {error}")),
        }
    }

    fn report(&mut self, result: Result<()>) {
        if let Err(problem) = result {
            self.session.say_problem(&problem);
        }
    }

    // ---- keys

    pub(super) fn press(&mut self, key: KeyEvent) {
        let has_ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if has_ctrl && key.code == KeyCode::Char('c') {
            if self.session.is_changed() && !matches!(self.mode, Mode::Leave) {
                self.mode = Mode::Leave;
            } else {
                self.is_over = true;
            }
            return;
        }
        if self.is_too_small() {
            return self.press_too_small(key);
        }
        if has_ctrl && key.code == KeyCode::Char('l') {
            let result = self.surface.forget();
            let result = result.map_err(|error| Problem::new("terminal", format!("this cannot be drawn: {error}"), ""));
            return self.report(result);
        }
        match std::mem::replace(&mut self.mode, Mode::Look) {
            Mode::Look => self.press_look(key),
            Mode::Find { field, from } => self.press_find(key, field, from),
            Mode::Value {
                entry, field, read_as, ..
            } => self.press_value(key, entry, field, read_as),
            Mode::Add { around, field, .. } => self.press_add(key, around, field),
            Mode::Area(area) => self.press_area(key, area),
            Mode::Review(review) => self.press_review(key, review),
            Mode::Leave => match key.code {
                KeyCode::Char('s') => self.start_review(),
                KeyCode::Char('x') => self.is_over = true,
                KeyCode::Esc => {}
                _ => self.mode = Mode::Leave,
            },
            Mode::Outside(misfits) => self.press_outside(key, misfits),
            Mode::Broken { target, text, problem } => match key.code {
                KeyCode::Char('e') | KeyCode::Enter => self.edit_outside(Edited::Part(target, text)),
                KeyCode::Esc => self.session.say(Tone::Information, "nothing changed"),
                _ => self.mode = Mode::Broken { target, text, problem },
            },
            Mode::Keys { top } => match key.code {
                KeyCode::Down | KeyCode::Char('j') => self.mode = Mode::Keys { top: top + 1 },
                KeyCode::Up | KeyCode::Char('k') => {
                    self.mode = Mode::Keys {
                        top: top.saturating_sub(1),
                    }
                }
                _ => {}
            },
            Mode::Parts(parts) => self.press_parts(key, parts),
            Mode::Past(page) => self.press_past(key, page),
        }
    }

    fn press_look(&mut self, key: KeyEvent) {
        let has_ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let has_shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let page = isize::try_from(self.layout.page()).unwrap_or(1);
        let is_tree = self.session.focus == Focus::Tree;
        self.session.message = None;
        match key.code {
            KeyCode::Char(letter) if has_ctrl => match letter {
                'd' => self.session.move_by(page / 2),
                'u' => self.session.move_by(-page / 2),
                'r' => self.redo(),
                'z' => self.undo(),
                's' => self.start_review(),
                'f' => self.start_finding(),
                _ => {}
            },
            KeyCode::Down if has_shift => self.session.go_beside(true),
            KeyCode::Up if has_shift => self.session.go_beside(false),
            KeyCode::Char('J') => self.session.go_beside(true),
            KeyCode::Char('K') => self.session.go_beside(false),
            KeyCode::Down | KeyCode::Char('j') => self.session.move_by(1),
            KeyCode::Up | KeyCode::Char('k') => self.session.move_by(-1),
            KeyCode::PageDown => self.session.move_by(page),
            KeyCode::PageUp => self.session.move_by(-page),
            KeyCode::Home | KeyCode::Char('g') => self.session.move_by(isize::MIN),
            KeyCode::End | KeyCode::Char('G') => self.session.move_by(isize::MAX),
            KeyCode::Tab | KeyCode::BackTab => {
                self.session.change_side();
                if self.session.focus == Focus::Tree {
                    self.layout.text_left = 0;
                }
            }
            KeyCode::Right if !is_tree => self.layout.scroll_sideways(4),
            KeyCode::Left if !is_tree => self.layout.scroll_sideways(-4),
            KeyCode::Right => self.go_in(),
            KeyCode::Left => self.session.go_out(),
            KeyCode::Char(' ') => self.open_or_close(),
            KeyCode::Char('+') => self.session.set_all_open(true),
            KeyCode::Char('-') => self.session.set_all_open(false),
            KeyCode::Enter => self.enter(),
            KeyCode::Char('/') => self.start_finding(),
            KeyCode::Char('n') => self.go_to_match(true),
            KeyCode::Char('N') => self.go_to_match(false),
            KeyCode::Char('w') => self.session.go_to_trap(),
            KeyCode::Char('c') => {
                let changed = self.session.changed_entries();
                self.session.go_to_next(&changed, true, "change");
            }
            KeyCode::Char('i') => self.start_area(),
            KeyCode::Char('e') => self.start_editor(),
            KeyCode::Char('a') => self.start_adding(),
            KeyCode::Char('d') | KeyCode::Delete => self.delete(),
            KeyCode::Char('t') => {
                if let Some(here) = self.session.here {
                    self.announce(CHECKING);
                    let result = self.session.make_text(here);
                    self.report(result);
                }
            }
            KeyCode::Char('u') => self.undo(),
            KeyCode::Char('U') => self.redo(),
            KeyCode::Char('s') => self.start_review(),
            KeyCode::Char('p') => self.start_parts(),
            KeyCode::Char('r') => {
                let result = self.session.repair();
                self.report(result);
            }
            KeyCode::Char('h') => self.start_past(),
            KeyCode::Char('y') => self.copy_path(),
            KeyCode::Char('Y') => self.copy_value(),
            KeyCode::Char('?') | KeyCode::F(1) => self.mode = Mode::Keys { top: 0 },
            KeyCode::Esc => self.session.forget_words(),
            KeyCode::Char('q') if self.session.is_changed() => self.mode = Mode::Leave,
            KeyCode::Char('q') => self.is_over = true,
            _ => {}
        }
    }

    fn go_in(&mut self) {
        let Some(here) = self.session.here else { return };
        if !self.session.outline.entry(here).is_collection() {
            return;
        }
        if self.session.is_open(here) {
            self.session.move_by(1);
        } else {
            self.session.set_open(here, true);
        }
    }

    fn open_or_close(&mut self) {
        let Some(here) = self.session.here else { return };
        if self.session.outline.entry(here).is_collection() {
            let is_open = self.session.is_open(here);
            self.session.set_open(here, !is_open);
        }
    }

    fn go_to_match(&mut self, is_down: bool) {
        if !self.session.found_lines.is_empty() {
            return self.session.go_to_found_line(is_down);
        }
        let found = self.session.found.clone();
        self.session.go_to_next(&found, is_down, "match");
        if !found.is_empty() {
            // the last line says it anyway
            self.session.message = None;
        }
    }

    pub(super) fn enter(&mut self) {
        let Some(here) = self.session.here else { return };
        let entry = self.session.outline.entry(here);
        if entry.is_collection() && self.session.focus == Focus::Tree {
            return self.open_or_close();
        }
        if entry.holds == Holds::Alias {
            let Some(target) = self.session.outline.target(here) else {
                let text = format!("there is no anchor for {}", entry.text);
                return self.session.say(Tone::Warning, text);
            };
            let text = format!(
                "{} points here: {}",
                entry.text,
                self.session.outline.path_for_people(target)
            );
            self.session.choose(target);
            return self.session.say(Tone::Information, text);
        }
        let has_lines = entry.is_collection() || entry.is_block_text || entry.text.contains('\n');
        if has_lines {
            return self.start_area();
        }
        if let Err(problem) = self.session.check_can_change(here) {
            return self.session.say_problem(&problem);
        }
        let field = Field::new(&entry.text);
        self.session.choose(here);
        self.start_value(here, field, ReadAs::LikeBefore);
    }

    // ---- searching

    fn start_finding(&mut self) {
        let from = self.session.here;
        self.session.start_finding();
        self.mode = Mode::Find {
            field: Field::default(),
            from,
        };
    }

    fn press_find(&mut self, key: KeyEvent, mut field: Field, from: Option<EntryId>) {
        match key.code {
            KeyCode::Esc => {
                self.session.forget_words();
                if let Some(from) = from {
                    self.session.choose(from);
                }
                return;
            }
            KeyCode::Enter => return self.session.stop_finding(),
            KeyCode::Down | KeyCode::Tab => self.go_to_match(true),
            KeyCode::Up | KeyCode::BackTab => self.go_to_match(false),
            _ => {
                let before = field.text().to_string();
                field.press(&key);
                if field.text() != before {
                    self.session.find(field.text());
                }
            }
        }
        self.mode = Mode::Find { field, from };
    }

    // ---- one value

    fn start_value(&mut self, entry: EntryId, field: Field, read_as: ReadAs) {
        match self.session.check_can_change(entry) {
            Ok((document, path)) => {
                let action = Action::Set {
                    value: field.text().into(),
                    read_as,
                    is_odd_key: false,
                };
                self.session.ask_for_draft(Change { document, path, action });
                self.mode = Mode::Value {
                    entry,
                    field,
                    read_as,
                    problem: None,
                };
            }
            Err(problem) => self.session.say_problem(&problem),
        }
    }

    fn press_value(&mut self, key: KeyEvent, entry: EntryId, mut field: Field, read_as: ReadAs) {
        match key.code {
            KeyCode::Esc => {
                self.session.forget_draft();
                self.session.say(Tone::Information, "nothing changed");
            }
            KeyCode::Enter => {
                self.announce(CHECKING);
                if let Err(problem) = self.session.set(entry, field.text(), read_as) {
                    self.mode = Mode::Value {
                        entry,
                        field,
                        read_as,
                        problem: Some(problem.to_string()),
                    };
                }
            }
            KeyCode::Tab => {
                let other = if self.is_text(entry) {
                    ReadAs::Yaml
                } else {
                    ReadAs::Text
                };
                let next = if read_as == ReadAs::LikeBefore {
                    other
                } else {
                    ReadAs::LikeBefore
                };
                self.start_value(entry, field, next);
            }
            _ => {
                field.press(&key);
                self.start_value(entry, field, read_as);
            }
        }
    }

    fn is_text(&self, entry: EntryId) -> bool {
        self.session.outline.entry(entry).holds == Holds::Text && !self.session.needs_quotes(entry)
    }

    // ---- new entries

    fn start_adding(&mut self) {
        match self.session.place_for_new_entry() {
            Ok(around) => {
                self.session.forget_draft();
                self.mode = Mode::Add {
                    around,
                    field: Field::default(),
                    problem: None,
                };
            }
            Err(problem) => self.session.say_problem(&problem),
        }
    }

    fn press_add(&mut self, key: KeyEvent, around: EntryId, mut field: Field) {
        match key.code {
            KeyCode::Esc => {
                self.session.forget_draft();
                return self.session.say(Tone::Information, "nothing changed");
            }
            KeyCode::Enter => {
                self.announce(CHECKING);
                let result = self.session.add(around, field.text());
                if let Err(problem) = result {
                    self.mode = Mode::Add {
                        around,
                        field,
                        problem: Some(problem.to_string()),
                    };
                }
                return;
            }
            _ => field.press(&key),
        }
        self.ask_for_new_entry(around, &field);
        self.mode = Mode::Add {
            around,
            field,
            problem: None,
        };
    }

    fn ask_for_new_entry(&mut self, around: EntryId, field: &Field) {
        match self.session.new_entry(around, field.text()) {
            Ok(change) if !field.text().trim().is_empty() => self.session.ask_for_draft(change),
            _ => self.session.forget_draft(),
        }
    }

    fn delete(&mut self) {
        let Some(here) = self.session.here else { return };
        self.announce(CHECKING);
        let result = self.session.delete(here);
        self.report(result);
    }

    fn undo(&mut self) {
        self.announce("undoing the last change …");
        let result = self.session.undo();
        self.report(result);
    }

    fn redo(&mut self) {
        self.announce("redoing the change …");
        let result = self.session.redo();
        self.report(result);
    }

    // ---- several lines

    fn start_area(&mut self) {
        match self.session.start_area() {
            Ok(area) => {
                self.layout.text_left = 0;
                self.session.checked = None;
                self.session.ask_for_check(&area);
                self.mode = Mode::Area(Box::new(area));
            }
            Err(problem) => self.session.say_problem(&problem),
        }
    }

    fn press_area(&mut self, key: KeyEvent, mut area: Box<Area>) {
        let has_ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        self.session.message = None;
        match key.code {
            KeyCode::Esc if area.is_changed() && !area.is_warned => {
                area.is_warned = true;
                self.session
                    .say(Tone::Warning, "esc again throws this text away, ctrl-s keeps it");
            }
            KeyCode::Esc => return self.session.say(Tone::Information, "nothing changed"),
            KeyCode::Char('s') if has_ctrl => {
                self.announce(CHECKING);
                match self.session.finish_area(&area) {
                    Ok(()) => return,
                    Err(problem) => self.session.say_problem(&problem),
                }
            }
            _ => {
                if area.press(&key) {
                    self.session.ask_for_check(&area);
                }
            }
        }
        self.mode = Mode::Area(area);
    }

    // ---- the user's editor

    fn start_editor(&mut self) {
        let outline = &self.session.outline;
        if outline.problem.is_some() || outline.entries.is_empty() {
            return self.edit_outside(Edited::Whole);
        }
        let Some(here) = self.session.here else { return };
        let target = self.session.check_can_change(here).and_then(|(document, path)| {
            let before = self.session.edit_text(document, &path)?;
            let action = Action::Edit {
                before: before.clone(),
                after: String::new(),
            };
            Ok((Change { document, path, action }, before))
        });
        match target {
            Ok((target, text)) => self.edit_outside(Edited::Part(target, text)),
            Err(problem) => self.session.say_problem(&problem),
        }
    }

    fn edit_outside(&mut self, edited: Edited) {
        let is_json = self.session.outline.is_json;
        let (name, given, line) = match &edited {
            Edited::Part(target, text) => (file_name(&target.path, is_json), text.clone(), 1),
            Edited::Whole => {
                let text = self.session.outline.text.clone();
                (file_name(&Path::default(), is_json), text, self.session.line + 1)
            }
        };
        let (text, problem) = match self.surface.edit(&name, &given, line) {
            Ok(edited) => edited,
            Err(problem) => return self.session.say_problem(&problem),
        };
        let is_saved = !text.is_empty() && text != given;
        match (edited, problem) {
            (_, Some(problem)) if !is_saved => {
                let message = format!("{}, nothing changed", problem.message);
                self.session.say(Tone::Bad, message);
            }
            (Edited::Whole, problem) => match (self.session.commit_text(text), problem) {
                (Ok(_), Some(problem)) => {
                    let message = format!("{}. The text that you saved is here, u undoes it", problem.message);
                    self.session.say(Tone::Warning, message);
                }
                (Ok(is_new), None) => self.session.say_state(is_new),
                (Err(problem), _) => self.session.say_problem(&problem),
            },
            (Edited::Part(target, _), Some(problem)) => self.mode = Mode::Broken { target, text, problem },
            (Edited::Part(target, _), None) => {
                if let Err(problem) = self.session.replace_part(&target, text.clone()) {
                    self.mode = Mode::Broken { target, text, problem };
                }
            }
        }
    }

    // ---- saving

    pub(super) fn start_review(&mut self) {
        if self.session.is_changed_outside {
            self.mode = Mode::Outside(Vec::new());
            return;
        }
        if !self.session.is_changed() {
            return self
                .session
                .say(Tone::Information, "nothing to save, the file is as it was");
        }
        if let Err(problem) = self.session.check_text() {
            return self.session.say_problem(&problem);
        }
        self.session.message = None;
        self.mode = Mode::Review(Review::new(&mut self.session, &self.theme));
    }

    fn press_outside(&mut self, key: KeyEvent, misfits: Vec<Misfit>) {
        match key.code {
            KeyCode::Char('r') => {
                self.announce("making your changes in the new file …");
                match self.session.repeat_on_new_file(&misfits) {
                    Ok(misfits) if misfits.is_empty() => {
                        let message = self.session.message.take();
                        self.start_review();
                        self.session.message = message;
                    }
                    Ok(misfits) => self.mode = Mode::Outside(misfits),
                    Err(problem) => self.session.say_problem(&problem),
                }
                return;
            }
            KeyCode::Char('y') => {
                let commands = self.session.commands();
                self.copy_commands(commands);
            }
            KeyCode::Esc => return self.session.say(Tone::Information, "nothing is written"),
            _ => {}
        }
        self.mode = Mode::Outside(misfits);
    }

    fn copy_commands(&mut self, commands: Option<Vec<String>>) {
        match commands {
            Some(commands) => self.copy(&commands.join("\n"), format!("the command {SENT}")),
            None => self
                .session
                .say(Tone::Information, "there is no command for these changes"),
        }
    }

    fn press_review(&mut self, key: KeyEvent, mut review: Review) {
        match key.code {
            KeyCode::Enter => {
                return match self.session.save() {
                    Ok(Saved::Written) => {}
                    Ok(Saved::ChangedOutside) => self.mode = Mode::Outside(Vec::new()),
                    Err(problem) => self.session.say_problem(&problem),
                };
            }
            KeyCode::Esc | KeyCode::Char('q') => {
                self.session.message = None;
                return;
            }
            KeyCode::Char('y') => self.copy_commands(review.commands.clone()),
            _ => review.scroll(&key),
        }
        self.mode = Mode::Review(review);
    }

    fn copy_path(&mut self) {
        let Some(path) = self.session.here.and_then(|here| self.session.outline.path(here)) else {
            return self.session.say(Tone::Information, "no path leads here");
        };
        self.copy(&path.to_string(), format!("the path {path} {SENT}"));
    }

    fn copy_value(&mut self) {
        let Some(here) = self.session.here else { return };
        let entry = self.session.outline.entry(here);
        let value = if entry.is_collection() {
            let text = self.session.outline.path(here).map(|path| (entry.document, path));
            let text = text.map(|(document, path)| self.session.edit_text(document, &path));
            match text {
                Some(Ok(text)) => text,
                _ => return self.session.say(Tone::Warning, "this part cannot be copied as a text"),
            }
        } else {
            entry.text.to_string()
        };
        let lines = match value.lines().count() {
            0 | 1 => String::new(),
            count => format!(", {count} lines"),
        };
        self.copy(&value, format!("the value {SENT}{lines}"));
    }

    fn paste(&mut self, text: &str) {
        let has_lines = text.trim_end().contains(['\n', '\r']);
        match &mut self.mode {
            Mode::Find { field, .. } => {
                field.insert(text);
                let typed = field.text().to_string();
                self.session.find(&typed);
            }
            Mode::Value {
                entry, field, read_as, ..
            } => {
                field.insert(text.trim_end_matches(['\n', '\r']));
                let (entry, field, read_as) = (*entry, field.clone(), *read_as);
                self.start_value(entry, field, read_as);
                if let Mode::Value { problem, .. } = &mut self.mode {
                    *problem = has_lines.then(|| LINES_ARE_JOINED.into());
                }
            }
            Mode::Add { around, field, problem } => {
                field.insert(text.trim_end_matches(['\n', '\r']));
                *problem = has_lines.then(|| LINES_ARE_JOINED.into());
                let (around, field) = (*around, field.clone());
                self.ask_for_new_entry(around, &field);
            }
            Mode::Area(area) => {
                area.insert(text);
                self.session.ask_for_check(area);
            }
            Mode::Parts(parts) => parts.paste(text),
            _ => self
                .session
                .say(Tone::Information, "to paste a text, open a value or a part first"),
        }
    }
}

/// A terminal can refuse it without a word.
pub(super) const SENT: &str = "is sent to the clipboard of the terminal";
const LINES_ARE_JOINED: &str = "each line break is a blank now, esc and then i opens the text, which can have lines";
pub(super) const CHECKING: &str = "checking that nothing else changes …";
