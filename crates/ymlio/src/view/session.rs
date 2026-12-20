//! What the view knows and can do, without drawing anything.

use super::again;
use super::area::{Area, find_place};
use super::engine::{Action, Answer, Change, Draft, Engine, Question, Reading};
use super::field::Field;
use super::outline::{EntryId, Holds, Outline, first_line};
use super::search;
use super::terminal::undisturbed;
use crate::files::{self, Options as WriteOptions};
use std::collections::HashSet;
use std::path::{Path as FilePath, PathBuf};
use std::time::{Duration, SystemTime};
use ymlio_core::lint::{Finding, Rule};
use ymlio_core::preview::{Preview, Side};
use ymlio_core::suggest::closest;
use ymlio_core::why::Why;
use ymlio_core::{Kind, Note, Path, Problem, ReadAs, Repair, Result, Step, Tree, parse, same_value};

/// From this size on a text takes so long that nobody should wait for what can come later.
const LONG: usize = if cfg!(test) { 20_000 } else { 300_000 };

/// Up to this size the possible repairs are there at once. For others they come a moment after the first screen.
const SMALL: usize = 10_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Focus {
    Tree,
    Text,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tone {
    Information,
    Good,
    Warning,
    Bad,
}

/// A change that can go back: the piece of the text that became another one.
#[derive(Clone, Debug)]
struct Done {
    /// `None` if the whole text was edited.
    change: Option<Change>,
    entry: Option<u64>,
    at: usize,
    old: String,
    new: String,
}

/// A value that programs read in another way than people.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Trap {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) entry: EntryId,
    pub(super) message: String,
    pub(super) fix: String,
}

/// What is different from the file on the disk.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct Difference {
    pub(super) lines: usize,
    pub(super) summary: String,
    /// The changed lines of today with their signs: `~` for another line, `+` for a new one and `-` where one went.
    pub(super) marks: Vec<(usize, char)>,
}

/// How the attempt to write the file ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Saved {
    Written,
    /// Another program has written something else. Nothing was written.
    ChangedOutside,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Stamp {
    time: SystemTime,
    size: u64,
}

pub(super) struct Session {
    /// `None` for a text from standard input.
    file: Option<PathBuf>,
    pub(super) name: String,
    stamp: Option<Stamp>,
    /// The text as it is in the file, empty if the file is gone.
    pub(super) saved: String,
    /// What the file held before somebody removed it.
    gone: Option<String>,
    pub(super) outline: Outline,
    pub(super) difference: Difference,
    pub(super) engine: Engine,

    /// The entry that keys work on.
    pub(super) here: Option<EntryId>,
    open: HashSet<u64>,
    /// The entries that the tree shows.
    pub(super) rows: Vec<EntryId>,
    pub(super) row: usize,
    pub(super) line: usize,
    pub(super) focus: Focus,

    pub(super) words: Vec<String>,
    pub(super) found: Vec<EntryId>,
    /// The same in a file with nothing but comments.
    pub(super) found_lines: Vec<usize>,
    /// The tree only shows what was found.
    is_finding: bool,

    done: Vec<Done>,
    undone: Vec<Done>,
    /// How many changes are in the file already. `None` if they were taken back after that.
    written: Option<usize>,

    pub(super) traps: Vec<Trap>,
    /// The entries with a trap or with a key that is there twice.
    pub(super) trapped: Vec<EntryId>,
    /// What to do about a broken text, the best one first.
    pub(super) repairs: Vec<Repair>,
    /// What a broken text looks like if it is no YAML.
    pub(super) looks_like: Option<&'static str>,
    /// The broken text whose repair was made, and which one it was, so that the next time another one is made.
    tried: Option<(String, usize)>,
    pub(super) draft: Option<Result<Draft>>,
    pub(super) checked: Option<Box<Outline>>,
    pub(super) why: Option<Box<Why>>,
    /// The entry that `why` is about.
    why_entry: Option<EntryId>,
    /// The number of the last question.
    asked: u64,
    waits_for_draft: Option<u64>,
    waits_for_check: Option<u64>,
    waits_for_why: Option<u64>,
    waits_for_traps: bool,
    waits_for_repairs: bool,

    pub(super) message: Option<(Tone, String)>,
    pub(super) is_changed_outside: bool,
}

impl Session {
    pub(super) fn new(file: Option<PathBuf>, name: String, text: String) -> Result<Session> {
        let mut session = Session {
            stamp: file.as_deref().and_then(stamp_of),
            file,
            name,
            saved: text.clone(),
            gone: None,
            outline: Outline::default(),
            difference: Difference::default(),
            engine: Engine::start(text),
            here: None,
            open: HashSet::new(),
            rows: Vec::new(),
            row: 0,
            line: 0,
            focus: Focus::Tree,
            words: Vec::new(),
            found: Vec::new(),
            found_lines: Vec::new(),
            is_finding: false,
            done: Vec::new(),
            undone: Vec::new(),
            written: Some(0),
            traps: Vec::new(),
            trapped: Vec::new(),
            repairs: Vec::new(),
            looks_like: None,
            tried: None,
            draft: None,
            checked: None,
            why: None,
            why_entry: None,
            asked: 0,
            waits_for_draft: None,
            waits_for_check: None,
            waits_for_why: None,
            waits_for_traps: false,
            waits_for_repairs: false,
            message: None,
            is_changed_outside: false,
        };
        session.outline = session.read()?.outline;
        session.after_reading();
        session.open_a_little();
        session.go_to_row(0);
        if let Some(place) = session.problem_place() {
            session.focus = Focus::Text;
            session.go_to_line(place);
        }
        Ok(session)
    }

    /// Opens so much that the first screen is full and still shows the whole picture.
    fn open_a_little(&mut self) {
        const FULL: usize = 18;
        const DEEPEST: usize = 4;
        let first = if self.outline.has_several_documents() { 0 } else { 1 };
        for depth in first..=DEEPEST {
            let before = self.open.clone();
            let entries = self.outline.entries.iter();
            let at_depth = entries.filter(|entry| entry.depth == depth && entry.is_collection());
            self.open.extend(at_depth.map(|entry| entry.identity));
            self.refresh();
            if self.rows.len() > FULL && depth > 0 {
                self.open = before;
                break;
            }
        }
        self.refresh();
    }

    // ---- the thread with the text

    pub(super) fn is_long(&self) -> bool {
        self.outline.text.len() > LONG
    }

    /// Waits for the text after a change. Everything else that comes meanwhile is taken too.
    fn read(&mut self) -> Result<Box<Reading>> {
        loop {
            match self.engine.wait()? {
                Answer::Read(reading) => return reading,
                other => self.take(other),
            }
        }
    }

    /// Takes everything that the thread has finished. True if there is something new to draw.
    pub(super) fn take_answers(&mut self) -> bool {
        let mut is_new = false;
        while let Some(answer) = self.engine.answer() {
            self.take(answer);
            is_new = true;
        }
        is_new
    }

    fn take(&mut self, answer: Answer) {
        match answer {
            Answer::Traps(findings, double_keys) => {
                self.waits_for_traps = false;
                self.outline.mark_double_keys(&double_keys);
                self.traps = self.traps_of(findings);
                self.trapped = self.entries_with_traps();
            }
            Answer::Repairs(words, repairs) => {
                self.waits_for_repairs = false;
                (self.looks_like, self.repairs) = (words, repairs);
            }
            Answer::Draft(number, draft) if self.waits_for_draft == Some(number) => {
                self.waits_for_draft = None;
                self.draft = Some(draft);
            }
            Answer::Check(number, outline) if self.waits_for_check == Some(number) => {
                self.waits_for_check = None;
                self.checked = Some(outline);
            }
            Answer::Why(number, why) if self.waits_for_why == Some(number) => {
                self.waits_for_why = None;
                self.why = why.ok();
            }
            Answer::Draft(..) | Answer::Check(..) | Answer::Why(..) => {}
            // these are only asked by somebody who waits for them
            Answer::Read(_) | Answer::EditText(_) | Answer::Split(_) | Answer::Repeat(_) => {}
        }
    }

    /// Something is still on its way that the screen will show.
    pub(super) fn is_waiting(&self) -> bool {
        self.waits_for_traps
            || self.waits_for_repairs
            || [self.waits_for_draft, self.waits_for_check, self.waits_for_why]
                .iter()
                .any(Option::is_some)
    }

    fn next_number(&mut self) -> u64 {
        self.asked += 1;
        self.asked
    }

    /// In a short text an answer comes so fast that the screen can wait for it.
    fn wait_until(&mut self, is_there: impl Fn(&Session) -> bool) {
        while !self.is_long() && !is_there(self) {
            let Ok(answer) = self.engine.wait() else { return };
            self.take(answer);
        }
    }

    /// Waits for one kind of answer and takes all others.
    pub(super) fn wait_for<Value>(
        &mut self,
        pick: impl Fn(Answer) -> std::result::Result<Value, Answer>,
    ) -> Result<Value> {
        loop {
            match pick(self.engine.wait()?) {
                Ok(value) => return Ok(value),
                Err(other) => self.take(other),
            }
        }
    }

    /// Finds out how the line will look with a value that is typed right now.
    pub(super) fn ask_for_draft(&mut self, change: Change) {
        let number = self.next_number();
        self.waits_for_draft = Some(number);
        self.engine.ask(Question::Draft(number, change));
        self.wait_until(|session| session.waits_for_draft.is_none());
    }

    pub(super) fn forget_draft(&mut self) {
        self.draft = None;
        self.waits_for_draft = None;
    }

    /// Finds out if a text can be read that is typed right now.
    pub(super) fn ask_for_check(&mut self, text: String) {
        let number = self.next_number();
        self.waits_for_check = Some(number);
        self.engine.ask(Question::Check(number, text));
        self.wait_until(|session| session.waits_for_check.is_none());
    }

    /// Asks how programs read the chosen value, once for each entry.
    pub(super) fn ask_why(&mut self) {
        if self.here == self.why_entry {
            return;
        }
        self.why_entry = self.here;
        self.why = None;
        self.waits_for_why = None;
        let Some(entry) = self.here.map(|here| self.outline.entry(here)) else {
            return;
        };
        if entry.is_collection() || entry.is_double || self.outline.problem.is_some() {
            return;
        }
        let document = entry.document;
        let Some(path) = self.here.and_then(|here| self.outline.path(here)) else {
            return;
        };
        let number = self.next_number();
        self.waits_for_why = Some(number);
        self.engine.ask(Question::Why(number, document, path));
        self.wait_until(|session| session.waits_for_why.is_none());
    }

    fn traps_of(&self, findings: Vec<Finding>) -> Vec<Trap> {
        // the mistake itself is shown in another way
        let traps = findings.into_iter().filter(|finding| finding.rule != Rule::Syntax);
        let trap = |finding: Finding| Trap {
            start: finding.place.offset,
            end: finding.end.offset,
            entry: self.outline.at_place(finding.place.offset).unwrap_or_default(),
            message: finding.message,
            fix: finding.fix,
        };
        traps.map(trap).collect()
    }

    // ---- after every change

    fn after_reading(&mut self) {
        self.difference = difference(&self.saved, &self.outline.text);
        self.forget_draft();
        (self.checked, self.waits_for_check) = (None, None);
        (self.why, self.why_entry, self.waits_for_why) = (None, None, None);
        self.traps.clear();
        self.trapped.clear();
        self.waits_for_traps = true;
        self.wait_until(|session| !session.waits_for_traps);
        (self.looks_like, self.repairs) = (None, Vec::new());
        self.waits_for_repairs = self.outline.problem.is_some();
        if self.outline.text.len() < SMALL {
            self.wait_until(|session| !session.waits_for_repairs);
        }
        self.line = self.line.min(self.outline.line_count().saturating_sub(1));
        self.here = self.here.filter(|here| *here < self.outline.entries.len());
        self.found = search::find(&self.outline, &self.words).entries;
        self.found_lines = self.lines_with_words();
        self.refresh();
    }

    pub(super) fn refresh(&mut self) {
        let shows_found = self.shows_found();
        self.rows.clear();
        let outline = &self.outline;
        if shows_found {
            let mut kept = vec![false; outline.entries.len()];
            for found in &self.found {
                for id in outline.upwards(*found) {
                    match kept.get_mut(id) {
                        Some(is_kept) if !*is_kept => *is_kept = true,
                        _ => break,
                    }
                }
            }
            let shown = kept
                .iter()
                .enumerate()
                .filter(|(id, is_kept)| **is_kept && !outline.is_hidden(*id));
            self.rows.extend(shown.map(|(id, _)| id));
        } else {
            let mut id = 0;
            while let Some(entry) = outline.entries.get(id) {
                let is_hidden = outline.is_hidden(id);
                // a document with a single value has nothing else to show
                if !is_hidden || entry.count == 0 {
                    self.rows.push(id);
                }
                let is_closed = entry.is_collection() && !is_hidden && !self.open.contains(&entry.identity);
                id = if is_closed { entry.after.max(id + 1) } else { id + 1 };
            }
        }
        self.row = self.row_of_here();
    }

    /// The row of the chosen entry, or of the closest one around it that is shown.
    fn row_of_here(&self) -> usize {
        let Some(here) = self.here else { return 0 };
        let mut around = self.outline.upwards(here);
        around
            .find_map(|id| self.rows.binary_search(&id).ok())
            .unwrap_or_else(|| self.row.min(self.rows.len().saturating_sub(1)))
    }

    pub(super) fn is_changed(&self) -> bool {
        self.is_gone() || self.saved != self.outline.text
    }

    /// True if somebody has removed the file.
    pub(super) fn is_gone(&self) -> bool {
        self.gone.is_some()
    }

    /// False for a text from standard input.
    pub(super) fn can_save(&self) -> bool {
        self.file.is_some()
    }

    /// Waits until all traps are known, for somebody who reads line by line.
    pub(super) fn wait_for_traps(&mut self) {
        while self.waits_for_traps {
            let Ok(answer) = self.engine.wait() else { return };
            self.take(answer);
        }
    }

    pub(super) fn has_steps(&self) -> bool {
        !self.done.is_empty()
    }

    pub(super) fn say(&mut self, tone: Tone, text: impl Into<String>) {
        self.message = Some((tone, text.into()));
    }

    pub(super) fn say_problem(&mut self, problem: &Problem) {
        let hint = if problem.hint.is_empty() {
            String::new()
        } else {
            format!(", {}", problem.hint)
        };
        self.say(Tone::Bad, format!("{problem}{hint}"));
    }

    /// The line of the first mistake, the first one is 0.
    pub(super) fn problem_place(&self) -> Option<usize> {
        let problem = self.outline.problem.as_ref()?;
        Some(problem.place.map_or(0, |place| place.line.saturating_sub(1)))
    }

    pub(super) fn trap(&self, entry: EntryId) -> Option<&Trap> {
        self.traps.iter().find(|trap| trap.entry == entry)
    }

    /// The sign of the first changed line between two lines.
    pub(super) fn mark(&self, first: usize, last: usize) -> Option<char> {
        let marks = &self.difference.marks;
        let next = marks.partition_point(|(line, _)| *line < first);
        marks.get(next).filter(|(line, _)| *line <= last).map(|(_, sign)| *sign)
    }

    // ---- moving

    pub(super) fn is_open(&self, entry: EntryId) -> bool {
        self.open.contains(&self.outline.entry(entry).identity)
    }

    /// Chooses an entry, opens everything around it and moves both sides there.
    pub(super) fn choose(&mut self, entry: EntryId) {
        let around: Vec<u64> = self
            .outline
            .upwards(entry)
            .skip(1)
            .map(|id| self.outline.entry(id).identity)
            .collect();
        self.open.extend(around);
        self.here = Some(entry);
        self.line = self.outline.lines_of(entry).0;
        self.refresh();
    }

    fn choose_identity(&mut self, identity: u64) -> bool {
        let found = self.outline.with_identity(identity);
        if let Some(entry) = found {
            self.choose(entry);
        }
        found.is_some()
    }

    pub(super) fn go_to_row(&mut self, row: usize) {
        self.row = row.min(self.rows.len().saturating_sub(1));
        if let Some(entry) = self.rows.get(self.row).copied() {
            self.here = Some(entry);
            self.line = self.outline.lines_of(entry).0;
        }
    }

    pub(super) fn go_to_line(&mut self, line: usize) {
        self.line = line.min(self.outline.line_count().saturating_sub(1));
        self.here = self.outline.at_line(self.line);
        self.row = self.row_of_here();
    }

    /// Chooses the entry at a place of the text, for a click.
    pub(super) fn go_to_place(&mut self, at: usize) {
        self.line = self.outline.line_of(at);
        self.here = self.outline.at_place(at);
        self.row = self.row_of_here();
    }

    pub(super) fn move_by(&mut self, by: isize) {
        match self.focus {
            Focus::Tree => self.go_to_row(self.row.saturating_add_signed(by)),
            Focus::Text => self.go_to_line(self.line.saturating_add_signed(by)),
        }
    }

    pub(super) fn change_side(&mut self) {
        match self.focus {
            Focus::Tree => self.focus = Focus::Text,
            Focus::Text => {
                self.focus = Focus::Tree;
                if let Some(here) = self.here {
                    let line = self.line;
                    self.choose(here);
                    self.line = line;
                }
            }
        }
    }

    pub(super) fn set_open(&mut self, entry: EntryId, is_open: bool) {
        let identity = self.outline.entry(entry).identity;
        if is_open {
            self.open.insert(identity);
        } else {
            self.open.remove(&identity);
        }
        self.refresh();
    }

    /// Opens or closes everything below the chosen entry.
    pub(super) fn set_all_open(&mut self, is_open: bool) {
        let Some(here) = self.here else { return };
        for id in here..self.outline.entry(here).after {
            let identity = self.outline.entry(id).identity;
            if is_open {
                self.open.insert(identity);
            } else {
                self.open.remove(&identity);
            }
        }
        self.refresh();
    }

    /// Closes the chosen entry, or goes to the one around it.
    pub(super) fn go_out(&mut self) {
        let Some(here) = self.here else { return };
        if self.outline.entry(here).is_collection() && self.is_open(here) {
            return self.set_open(here, false);
        }
        let parent = self.outline.entry(here).parent;
        if let Some(parent) = parent.filter(|parent| !self.outline.is_hidden(*parent)) {
            self.choose(parent);
        }
    }

    /// Goes to the next or the previous entry in the same map or list.
    pub(super) fn go_beside(&mut self, is_down: bool) {
        let Some(here) = self.here else { return };
        let beside: Vec<EntryId> = match self.outline.entry(here).parent {
            Some(parent) => self.outline.children(parent).collect(),
            None => (0..self.outline.entries.len())
                .filter(|id| self.outline.entry(*id).is_document())
                .collect(),
        };
        let place = beside.iter().position(|id| *id == here).unwrap_or(0);
        let next = if is_down {
            place.checked_add(1)
        } else {
            place.checked_sub(1)
        };
        if let Some(next) = next.and_then(|next| beside.get(next)) {
            self.choose(*next);
        }
    }

    // ---- searching

    pub(super) fn start_finding(&mut self) {
        self.is_finding = true;
        self.focus = Focus::Tree;
        self.find("");
    }

    pub(super) fn find(&mut self, typed: &str) {
        self.words = search::words_of(typed);
        let mut found = search::find(&self.outline, &self.words);
        self.found_lines = self.lines_with_words();
        let has_capitals = typed.chars().any(char::is_uppercase);
        if has_capitals && found.entries.is_empty() && self.found_lines.is_empty() {
            // the word may be there in another form
            self.words = search::words_of(&typed.to_lowercase());
            found = search::find(&self.outline, &self.words);
            self.found_lines = self.lines_with_words();
        }
        self.found = found.entries;
        if let Some(line) = self.found_lines.first() {
            self.go_to_line(*line);
        }
        self.refresh();
        if let Some(first) = found.first {
            self.go_to_row(self.rows.binary_search(&first).unwrap_or(0));
        }
    }

    fn lines_with_words(&self) -> Vec<usize> {
        if !self.outline.entries.is_empty() || self.words.is_empty() {
            return Vec::new();
        }
        let has_all = |line: &usize| {
            self.words
                .iter()
                .all(|word| search::has(self.outline.line(*line), word))
        };
        (0..self.outline.line_count()).filter(has_all).collect()
    }

    pub(super) fn go_to_found_line(&mut self, is_down: bool) {
        let lines = &self.found_lines;
        let next = if is_down {
            lines.iter().find(|line| **line > self.line).or(lines.first())
        } else {
            lines.iter().rfind(|line| **line < self.line).or(lines.last())
        };
        if let Some(line) = next {
            self.go_to_line(*line);
        }
    }

    /// Shows the whole tree again. The words stay marked.
    pub(super) fn stop_finding(&mut self) {
        self.is_finding = false;
        match self.here {
            Some(here) => self.choose(here),
            None => self.refresh(),
        }
    }

    pub(super) fn forget_words(&mut self) {
        self.is_finding = false;
        self.words.clear();
        self.found.clear();
        self.found_lines.clear();
        self.refresh();
    }

    /// True if the tree only shows what was found.
    pub(super) fn shows_found(&self) -> bool {
        self.is_finding && !self.words.is_empty()
    }

    /// Goes to the next entry of a list, from the last one back to the first one.
    pub(super) fn go_to_next(&mut self, list: &[EntryId], is_down: bool, what: &str) {
        let here = self.here.unwrap_or(0);
        let next = if is_down {
            list.iter().position(|id| *id > here).unwrap_or(0)
        } else {
            let before = list.iter().rposition(|id| *id < here);
            before.unwrap_or_else(|| list.len().saturating_sub(1))
        };
        match list.get(next) {
            Some(id) if self.is_finding => self.go_to_row(self.rows.binary_search(id).unwrap_or(self.row)),
            Some(id) => {
                self.focus = Focus::Tree;
                self.choose(*id);
                self.say(Tone::Information, format!("{what} {} of {}", next + 1, list.len()));
            }
            None => self.say(Tone::Information, format!("no {what} in this file")),
        }
    }

    /// What somebody should know about an entry before anything else: its trap, or the other entry with its key.
    pub(super) fn warning(&self, id: EntryId) -> Option<String> {
        let entry = self.outline.entry(id);
        if !entry.is_double {
            return self.trap(id).map(|trap| trap.message.clone());
        }
        let is_same = |other: &EntryId| {
            let found = self.outline.entry(*other);
            *other != id && found.is_double && found.parent == entry.parent && found.name == entry.name
        };
        let same = (0..self.outline.entries.len()).find(is_same);
        let line = same.map_or(1, |same| self.outline.lines_of(same).0 + 1);
        Some(format!(
            "{} is in line {line} too, programs take only one of them, d removes this one",
            entry.name
        ))
    }

    pub(super) fn go_to_trap(&mut self) {
        let traps = self.trapped.clone();
        self.go_to_next(&traps, true, "trap");
        if let (Some((_, text)), Some(warning)) = (self.message.take(), self.here.and_then(|here| self.warning(here))) {
            self.say(Tone::Warning, format!("{text}: {warning}"));
        } else if traps.is_empty() {
            self.say(Tone::Information, "no trap in this file");
        }
    }

    fn entries_with_traps(&self) -> Vec<EntryId> {
        let mut entries: Vec<_> = self.traps.iter().map(|trap| trap.entry).collect();
        let double = self
            .outline
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.is_double);
        entries.extend(double.map(|(id, _)| id));
        entries.sort_unstable();
        entries.dedup();
        entries
    }

    pub(super) fn changed_entries(&self) -> Vec<EntryId> {
        let lines = self.difference.marks.iter().map(|(line, _)| *line);
        let mut entries: Vec<_> = lines.filter_map(|line| self.outline.at_line(line)).collect();
        entries.sort_unstable();
        entries.dedup();
        entries
    }

    // ---- changing

    /// Why an entry cannot be changed, before anybody types something.
    pub(super) fn check_can_change(&self, entry: EntryId) -> Result<(usize, Path)> {
        if self.outline.problem.is_some() {
            let hint = "i or e opens the line with the mistake";
            return Err(Problem::new("unreadable", "first the file has to be readable", hint));
        }
        let found = self.outline.entry(entry);
        if found.is_double {
            let message = format!("{} is there twice", self.outline.path_for_people(entry));
            let hint = "d removes this one, then the other one can be changed";
            return Err(Problem::new("double-key", message, hint));
        }
        if found.has_action {
            let action = first_line(&found.text);
            let message = format!("{action} belongs to the template and stays as it is");
            return Err(Problem::new(
                "template-action",
                message,
                "an editor outside of this view can change it",
            ));
        }
        let Some(path) = self.outline.path(entry) else {
            let message = "no path leads here, because a key on the way is a map or a list";
            return Err(Problem::new(
                "no-path",
                message,
                "i on an entry around it edits it as a text",
            ));
        };
        Ok((found.document, path))
    }

    /// Makes a change if the proof holds: everything else in the file is read as before. False if nothing is different.
    pub(super) fn commit(&mut self, change: Change) -> Result<bool> {
        let chosen = self.here.map(|here| self.outline.entry(here).identity);
        self.engine.ask(Question::Change(change.clone()));
        let reading = self.read()?;
        let Reading { outline, notes } = *reading;
        let is_different = outline.text != self.outline.text;
        let old = std::mem::replace(&mut self.outline, outline);
        let done = done(&old.text, &self.outline.text, Some(change), chosen);
        self.after_reading();
        if is_different {
            self.remember(done);
        }
        self.message = None;
        if let Some(chosen) = chosen {
            self.choose_identity(chosen);
        }
        if let Some(note) = notes.iter().find(|note| is_worth_saying(note)) {
            self.say(Tone::Information, note.to_string());
        }
        Ok(is_different)
    }

    fn remember(&mut self, done: Done) {
        if self.written.is_some_and(|written| written > self.done.len()) {
            self.written = None;
        }
        self.undone.clear();
        self.done.push(done);
    }

    /// Adds what was done to a note that came with the change.
    fn say_done(&mut self, text: String) {
        let text = match self.message.take() {
            Some((_, note)) => format!("{text}. {note}"),
            None => text,
        };
        self.say(Tone::Good, text);
    }

    /// Takes a whole new text, even if it is still broken.
    pub(super) fn commit_text(&mut self, text: String) -> Result<bool> {
        if text == self.outline.text {
            return Ok(false);
        }
        let done = done(&self.outline.text, &text, None, None);
        let at = done.at;
        self.take_text(text)?;
        self.remember(done);
        if self.open.is_empty() {
            self.open_a_little();
        }
        self.focus = Focus::Text;
        self.go_to_line(self.outline.line_of(at));
        Ok(true)
    }

    /// The best possible repair in words: the line if it is another one than the line of the mistake, and what to do.
    pub(super) fn repair_in_words(&self) -> Option<String> {
        let repair = self.repairs.get(self.next_repair())?;
        let line = |problem: &Problem| problem.place.map_or(1, |place| place.line);
        let here = self.outline.problem.as_ref().map(line);
        let causes = repair.causes.iter().map(|cause| {
            let place = Some(line(cause)).filter(|line| Some(*line) != here);
            let place = place.map(|line| format!("line {line}, {}: ", cause.message));
            format!("{}{}", place.unwrap_or_default(), cause.hint)
        });
        Some(causes.collect::<Vec<_>>().join(", then "))
    }

    /// The repair that was made and taken back is not offered again before all others.
    fn next_repair(&self) -> usize {
        let tried = self.tried.as_ref().filter(|(text, _)| *text == self.outline.text);
        tried.map_or(0, |(_, number)| (number + 1) % self.repairs.len().max(1))
    }

    /// Makes the possible repair. It is a change like all others, so it can be taken back and is only written with `s`.
    pub(super) fn repair(&mut self) -> Result<()> {
        if self.outline.problem.is_none() {
            self.say(Tone::Information, "the file can be read, there is nothing to repair");
            return Ok(());
        }
        let number = self.next_repair();
        let (Some(words), Some(repair)) = (self.repair_in_words(), self.repairs.get(number).cloned()) else {
            let text = match self.looks_like {
                Some(words) => format!("there is no repair, because this looks like {words}"),
                None if self.waits_for_repairs => "a repair is still looked for".into(),
                None => "no repair was found, i opens the place".into(),
            };
            self.say(Tone::Information, text);
            return Ok(());
        };
        self.tried = Some((self.outline.text.clone(), number));
        self.commit_text(repair.text)?;
        let text = format!("the possible repair is made, look at it before you save: {words}");
        self.say(Tone::Good, text);
        Ok(())
    }

    fn take_text(&mut self, text: String) -> Result<()> {
        self.engine.ask(Question::Read(text));
        self.outline = self.read()?.outline;
        self.after_reading();
        Ok(())
    }

    pub(super) fn set(&mut self, entry: EntryId, value: &str, read_as: ReadAs) -> Result<()> {
        let (document, path) = self.check_can_change(entry)?;
        let old = self.written_value(entry);
        let name = self.outline.path_for_people(entry);
        let action = Action::Set {
            value: value.into(),
            read_as,
            is_odd_key: false,
        };
        if !self.commit(Change { document, path, action })? {
            self.say(Tone::Information, "nothing changed");
            return Ok(());
        }
        let new = self.here.map(|here| self.written_value(here)).unwrap_or_default();
        self.say_done(format!("{name}: {old} is now {new}"));
        Ok(())
    }

    /// The value as it stands in the file, on one line.
    fn written_value(&self, entry: EntryId) -> String {
        let raw = self.outline.text.get(self.outline.entry(entry).value.clone());
        match first_line(raw.unwrap_or_default().trim_end()) {
            empty if empty.is_empty() => "nothing".into(),
            value => value,
        }
    }

    /// Puts quotes around a value, so that every program reads it as a text.
    pub(super) fn make_text(&mut self, entry: EntryId) -> Result<()> {
        self.check_can_change(entry)?;
        let found = self.outline.entry(entry);
        if found.is_collection() || found.holds == Holds::Alias {
            self.say(Tone::Information, "only a single value can become a text");
            return Ok(());
        }
        if found.is_quoted || found.is_block_text || found.holds == Holds::Text && self.trap(entry).is_none() {
            self.say(Tone::Information, "this is a text already");
            return Ok(());
        }
        let raw = self
            .outline
            .text
            .get(found.value.clone())
            .unwrap_or_default()
            .to_string();
        self.set(entry, &raw, ReadAs::Text)
    }

    /// The map or the list that a new entry goes into.
    pub(super) fn place_for_new_entry(&self) -> Result<EntryId> {
        let Some(here) = self.here else {
            return if self.outline.problem.is_some() {
                self.check_can_change(0).map(|_| 0)
            } else {
                Ok(0)
            };
        };
        let entry = self.outline.entry(here);
        let can_grow = entry.is_collection() || entry.holds == Holds::Nothing;
        let place = if can_grow { here } else { entry.parent.unwrap_or(here) };
        self.check_can_change(place).map(|_| place)
    }

    /// What somebody has typed for a new entry: `key: value` in a map, a value in a list.
    pub(super) fn new_entry(&self, around: EntryId, typed: &str) -> Result<Change> {
        let place = self.outline.entry(around);
        let is_empty_file = self.outline.entries.is_empty();
        let (document, path) = if is_empty_file {
            (0, Path::default())
        } else {
            self.check_can_change(around)?
        };
        let pair = key_and_value(typed);
        let (step, value) = match (place.holds, pair) {
            (Holds::List, _) => (Step::NewItem, typed.trim().to_string()),
            (Holds::Map | Holds::Nothing, Some((key, value))) => (Step::Key(key), value),
            (Holds::Nothing, None) if !is_empty_file => (Step::NewItem, typed.trim().to_string()),
            _ => return Err(Problem::new("no-entry", "write it as key: value", "")),
        };
        if let Step::Key(key) = &step
            && self
                .outline
                .children(around)
                .any(|child| *self.outline.entry(child).name == **key)
        {
            return Err(Problem::new(
                "double-key",
                format!("{key} is there already"),
                "enter on it changes it",
            ));
        }
        let names = self
            .outline
            .children(around)
            .map(|child| &*self.outline.entry(child).name);
        let is_odd_key = step.as_key().is_some_and(|key| closest(key, names).is_some());
        Ok(Change {
            document,
            path: path.join(step),
            action: Action::Set {
                value,
                read_as: ReadAs::LikeBefore,
                is_odd_key,
            },
        })
    }

    pub(super) fn add(&mut self, around: EntryId, typed: &str) -> Result<()> {
        let change = self.new_entry(around, typed)?;
        let (document, path) = (change.document, change.path.clone());
        let identity = self.outline.entry(around).identity;
        self.commit(change)?;
        let around = self.outline.with_identity(identity).unwrap_or(0);
        let new = self.outline.find(document, &path);
        if let Some(new) = new.or_else(|| self.outline.children(around).last()) {
            self.choose(new);
            let name = self.outline.path_for_people(new);
            // the note of the core says the same
            self.message = None;
            self.say_done(format!("{name} is new"));
        }
        Ok(())
    }

    pub(super) fn delete(&mut self, entry: EntryId) -> Result<()> {
        let found = self.outline.entry(entry);
        let name = self.outline.path_for_people(entry);
        let parent = found.parent;
        let next = Some(found.after).filter(|next| self.outline.entry(*next).parent == parent && parent.is_some());
        let stay = next.or(parent).map(|id| self.outline.entry(id).identity);
        let index = found.index;
        let is_item = found.key.is_none();
        let before = self.outline.line_count();
        let change = if found.is_double && self.outline.problem.is_none() {
            self.without_double(entry)?
        } else {
            let (document, path) = self.check_can_change(entry)?;
            let action = Action::Delete;
            Change { document, path, action }
        };
        self.commit(change)?;
        let lines = before.saturating_sub(self.outline.line_count());
        let is_next_item = is_item && next.is_some();
        match (stay, parent) {
            // the next item has the number of the old one now
            (_, Some(parent)) if is_next_item => {
                let item = self.outline.children(parent).nth(index);
                self.choose(item.unwrap_or(parent));
            }
            (Some(stay), _) => {
                self.choose_identity(stay);
            }
            _ => {}
        }
        self.say_done(match lines {
            0 | 1 => format!("{name} is gone"),
            lines => format!("{name} is gone, {lines} lines"),
        });
        Ok(())
    }

    /// Removes one of two entries with the same key. No path can name it, so the map around it is edited as a text.
    fn without_double(&mut self, entry: EntryId) -> Result<Change> {
        let found = self.outline.entry(entry).clone();
        let around = found.parent.unwrap_or(0);
        let (document, path) = self.check_can_change(around)?;
        let before = self.edit_text(document, &path)?;
        let after = without_entry(&before, found.index).ok_or_else(|| {
            let around = self.outline.path_for_people(around);
            let hint = format!("i on {around} opens its text, remove it there");
            Problem::new("double-key", "this one cannot be removed alone", hint)
        })?;
        Ok(Change {
            document,
            path,
            action: Action::Edit { before, after },
        })
    }

    /// An entry as a text to edit.
    pub(super) fn edit_text(&mut self, document: usize, path: &Path) -> Result<String> {
        self.engine.ask(Question::EditText(document, path.clone()));
        self.wait_for(|answer| match answer {
            Answer::EditText(text) => Ok(text),
            other => Err(other),
        })?
    }

    /// Opens the chosen part for editing, or the whole text at the line with the mistake.
    pub(super) fn start_area(&mut self) -> Result<Area> {
        let is_whole = self.outline.problem.is_some() || self.outline.entries.is_empty();
        let Some(here) = self.here.filter(|_| !is_whole) else {
            let line = self.problem_place().unwrap_or(self.line);
            let mut area = Area::new(&self.outline.text, super::area::Place::default(), None);
            area.place.covers = self.outline.line_count();
            area.go_to(line);
            self.focus = Focus::Text;
            return Ok(area);
        };
        let (document, path) = self.check_can_change(here)?;
        let text = self.edit_text(document, &path)?;
        let place = find_place(&self.outline, here, &text);
        let row = self.line.saturating_sub(place.first);
        let action = Action::Edit {
            before: text.clone(),
            after: String::new(),
        };
        let mut area = Area::new(&text, place, Some(Change { document, path, action }));
        area.go_to(row);
        self.focus = Focus::Text;
        Ok(area)
    }

    /// Takes an edited text. The area stays open if it does not fit.
    pub(super) fn finish_area(&mut self, area: &Area) -> Result<()> {
        let text = area.text();
        match &area.target {
            Some(target) => {
                let checked = self.checked.as_ref().filter(|outline| outline.text == text);
                if let Some(problem) = checked.and_then(|outline| outline.problem.clone()) {
                    return Err(in_file(problem, area.place.first));
                }
                self.replace_part(target, text)
            }
            None => {
                let text = if self.outline.text.is_empty() && text == "\n" {
                    String::new()
                } else {
                    text
                };
                let is_new = self.commit_text(text)?;
                self.say_state(is_new);
                Ok(())
            }
        }
    }

    pub(super) fn replace_part(&mut self, target: &Change, after: String) -> Result<()> {
        let Action::Edit { before, .. } = &target.action else {
            return Ok(());
        };
        if *before == after || before.is_empty() && after.trim().is_empty() {
            self.say(Tone::Information, "nothing changed");
            return Ok(());
        }
        let change = Change {
            action: Action::Edit {
                before: before.clone(),
                after,
            },
            ..target.clone()
        };
        let name = change.path.to_string();
        if self.commit(change)? {
            let name = if name.is_empty() { "the document".into() } else { name };
            self.say_done(format!("{name} is changed"));
        } else {
            self.say(Tone::Information, "nothing changed");
        }
        Ok(())
    }

    /// Says whether a text that was edited as a whole can be read now.
    pub(super) fn say_state(&mut self, is_new: bool) {
        match self.outline.problem.clone() {
            Some(problem) => {
                let line = problem.place.map_or(1, |place| place.line);
                self.say(
                    Tone::Bad,
                    format!("line {line} still cannot be read: {}", problem.message),
                );
            }
            None if is_new => self.say(Tone::Good, "the file can be read"),
            None => self.say(Tone::Information, "nothing changed"),
        }
    }

    pub(super) fn undo(&mut self) -> Result<()> {
        let Some(step) = self.done.pop() else {
            self.say(Tone::Information, "there is nothing to take back");
            return Ok(());
        };
        let text = exchange(&self.outline.text, step.at, &step.new, &step.old);
        self.go_to_text(text, &step)?;
        let name = name_of(&step);
        self.undone.push(step);
        let end = if self.done.is_empty() && self.is_changed() {
            ", but different from the saved file, s writes it".into()
        } else {
            left(self.done.len())
        };
        self.say(Tone::Information, format!("{name} is as it was before{end}"));
        Ok(())
    }

    pub(super) fn redo(&mut self) -> Result<()> {
        let Some(step) = self.undone.pop() else {
            self.say(Tone::Information, "there is nothing to make again");
            return Ok(());
        };
        let text = exchange(&self.outline.text, step.at, &step.old, &step.new);
        self.go_to_text(text, &step)?;
        let name = name_of(&step);
        self.done.push(step);
        self.say(
            Tone::Information,
            format!("{name} is changed again{}", left(self.done.len())),
        );
        Ok(())
    }

    fn go_to_text(&mut self, text: String, step: &Done) -> Result<()> {
        self.take_text(text)?;
        if !step.entry.is_some_and(|entry| self.choose_identity(entry)) {
            self.go_to_line(self.outline.line_of(step.at));
        }
        Ok(())
    }

    // ---- the same as commands

    /// The changes since the file was written, as commands for a script. `None` if a command cannot do the same.
    pub(super) fn commands(&mut self) -> Option<Vec<String>> {
        if self.is_gone() {
            return None;
        }
        let steps = self.done.get(self.written?..)?;
        let mut changes: Vec<Change> = steps.iter().map(|step| step.change.clone()).collect::<Option<_>>()?;
        if let Some(short) = without_repeats(&changes) {
            self.engine.ask(Question::Repeat(self.saved.clone(), short.clone()));
            let is_same = self.wait_for(|answer| match answer {
                Answer::Repeat(is_same) => Ok(is_same),
                other => Err(other),
            });
            if is_same == Ok(true) {
                changes = short;
            }
        }
        let has_documents = self.outline.has_several_documents();
        let name = self.can_save().then_some(self.name.as_str());
        let commands = super::commands::for_changes(name, &changes, has_documents);
        // standard input can only be read once, and no editor can open it
        let is_possible =
            self.can_save() || commands.len() == 1 && !commands.iter().any(|one| one.starts_with("ymlio edit"));
        is_possible.then_some(commands)
    }

    // ---- the file

    /// Writes the file, but never over a file that somebody else has changed.
    pub(super) fn save(&mut self) -> Result<Saved> {
        let Some(file) = self.file.clone() else {
            let hint = "y copies the command that makes the same change";
            return Err(Problem::new(
                "no-file",
                "this came from standard input, there is no file to write",
                hint,
            ));
        };
        let made_from = match files::read_file(&file) {
            Ok(content) if content != self.saved.as_bytes() => {
                self.is_changed_outside = true;
                return Ok(Saved::ChangedOutside);
            }
            Ok(content) => Some(content),
            // somebody has removed it, so nothing can be lost
            Err(problem) if problem.code == "no-file" => None,
            Err(problem) => return Err(problem),
        };
        let options = WriteOptions {
            wait: Duration::from_secs(5),
            ..WriteOptions::default()
        };
        let content = self.outline.text.clone().into_bytes();
        let outcome = undisturbed(|| files::write_file(&file, content, made_from, &options)).map_err(one_problem)?;
        let summary = std::mem::take(&mut self.difference.summary);
        self.gone = None;
        self.saved.clone_from(&self.outline.text);
        self.stamp = stamp_of(&file);
        self.written = Some(self.done.len());
        self.difference = Difference::default();
        self.is_changed_outside = false;
        let note = outcome
            .notes
            .first()
            .map(|note| format!(". {note}"))
            .unwrap_or_default();
        self.say(Tone::Good, format!("{} is written: {summary}{note}", self.name));
        Ok(Saved::Written)
    }

    /// Looks if another program has changed the file. True if there is something new to draw.
    pub(super) fn look_outside(&mut self, is_looking: bool) -> bool {
        let Some(file) = self.file.clone() else { return false };
        let stamp = stamp_of(&file);
        if stamp == self.stamp {
            return false;
        }
        self.stamp = stamp;
        if stamp.is_none() {
            self.gone.get_or_insert(std::mem::take(&mut self.saved));
            self.difference = difference(&self.saved, &self.outline.text);
            self.say(Tone::Warning, "the file is gone, s writes it again");
            return true;
        }
        let Some(text) = read_text(&file) else { return false };
        let was_gone = self.gone.is_some();
        if let Some(saved) = self.gone.take() {
            self.saved = saved;
            self.difference = difference(&self.saved, &self.outline.text);
        }
        if text == self.saved {
            self.is_changed_outside = false;
            if was_gone {
                self.say(Tone::Information, "the file is there again, and it is the same");
            }
            return was_gone;
        }
        if self.is_changed() || !is_looking {
            self.is_changed_outside = true;
            self.say(Tone::Warning, "another program has changed the file, s asks what to do");
            return true;
        }
        let here = self.here.map(|here| self.outline.entry(here).identity);
        self.saved.clone_from(&text);
        if let Err(problem) = self.take_text(text) {
            self.say_problem(&problem);
            return true;
        }
        self.forget_steps();
        if !here.is_some_and(|here| self.choose_identity(here)) {
            self.go_to_line(self.line);
        }
        self.say(
            Tone::Information,
            "another program has changed the file, here is the new one",
        );
        true
    }

    fn forget_steps(&mut self) {
        self.done.clear();
        self.undone.clear();
        self.written = Some(0);
        self.is_changed_outside = false;
    }

    /// Reads the file again and makes the own changes there, all of them or none.
    pub(super) fn repeat_on_new_file(&mut self) -> Result<()> {
        let Some(file) = self.file.clone() else { return Ok(()) };
        let text = String::from_utf8(files::read_file(&file)?)
            .map_err(|_| Problem::new("unreadable", "the new file is not UTF-8 text", ""))?;
        let steps = self.written.and_then(|written| self.done.get(written..));
        let steps = steps.filter(|steps| steps.iter().all(|step| step.change.is_some()));
        let Some(steps) = steps.map(<[Done]>::to_vec) else {
            let hint = "nothing is written, your text is still here";
            return Err(Problem::new(
                "whole-text",
                "a change of the whole text cannot be made again",
                hint,
            ));
        };
        let own = (std::mem::take(&mut self.saved), self.outline.text.clone());
        let (done, undone) = (std::mem::take(&mut self.done), std::mem::take(&mut self.undone));
        let written = self.written.replace(0);
        self.saved.clone_from(&text);
        let count = steps.len();
        match self.take_text(text).and_then(|()| self.make_again(&own.0, steps)) {
            Ok(both) => {
                self.is_changed_outside = false;
                self.stamp = stamp_of(&file);
                let own = match count {
                    1 => "1 own change is".to_string(),
                    count => format!("{count} own changes are"),
                };
                let (tone, both) = match both.first() {
                    Some(path) => (Tone::Warning, format!(", {path} was changed by both")),
                    None => (Tone::Good, String::new()),
                };
                self.say(tone, format!("read again, {own} made there{both}"));
                Ok(())
            }
            Err(problem) => {
                (self.done, self.undone, self.written) = (done, undone, written);
                self.saved = own.0;
                self.take_text(own.1)?;
                let hint = "nothing is written, your changes are still here".to_string();
                Err(Problem { hint, ..problem })
            }
        }
    }

    /// Makes the own steps in a text of somebody else. Returns the paths that somebody else has changed too.
    fn make_again(&mut self, saved: &str, steps: Vec<Done>) -> Result<Vec<String>> {
        let mut own = saved.to_string();
        let mut both = Vec::new();
        for step in steps {
            let Some(change) = step.change else { continue };
            let (place, is_changed_by_both) = {
                let (old, new) = (parse(&own), parse(&self.outline.text));
                let place = again::place_in_new(&old, &new, change.document, &change.path);
                let value = |tree: &Tree, document: usize, path: &Path| {
                    let found = tree.find(document, path).ok()?;
                    Some(tree.raw(tree.node(found.value).outer()).to_string())
                };
                let before = value(&old, change.document, &change.path);
                let now = place.as_ref().and_then(|(document, path)| value(&new, *document, path));
                (place, before != now)
            };
            let Some((document, path)) = place else {
                let message = format!("{} cannot be found for certain in the new file", change.path);
                return Err(Problem::new("unclear-place", message, ""));
            };
            if is_changed_by_both && !both.contains(&path.to_string()) {
                both.push(path.to_string());
            }
            if let Action::Edit { before, .. } = &change.action
                && self.edit_text(document, &path)? != *before
            {
                let message = format!("{path} was changed by both");
                return Err(Problem::new("changed-by-both", message, ""));
            }
            let action = change.action;
            self.commit(Change { document, path, action })?;
            own = exchange(&own, step.at, &step.old, &step.new);
        }
        Ok(both)
    }

    pub(super) fn file(&self) -> Option<&FilePath> {
        self.file.as_deref()
    }

    /// Starts at a line, or at a place in it. Both count from 1.
    pub(super) fn start_at(&mut self, line: usize, column: Option<usize>) {
        let line = line.saturating_sub(1).min(self.outline.line_count().saturating_sub(1));
        match column {
            Some(column) => {
                let letters = self.outline.line(line).char_indices().nth(column.saturating_sub(1));
                let at = letters.map_or(self.outline.line(line).len(), |(at, _)| at);
                self.go_to_place(self.outline.line_start(line) + at);
            }
            None => self.go_to_line(line),
        }
        if let Some(here) = self.here {
            self.choose(here);
            self.line = line;
        }
    }

    /// The text of a field for the value of an entry.
    pub(super) fn field_for(&self, entry: EntryId) -> Field {
        Field::new(&self.outline.entry(entry).text)
    }
}

/// A problem in a part, with the line that it has in the file. The column would be wrong.
fn in_file(problem: Problem, first: usize) -> Problem {
    let line = problem.place.map_or(1, |place| place.line) + first;
    Problem {
        message: format!("line {line}: {}", problem.message),
        place: None,
        ..problem
    }
}

fn is_worth_saying(note: &Note) -> bool {
    // the screen shows this in its own way
    note.advice.is_none() && !note.message.starts_with("the second parser") && !note.message.ends_with("is a new key")
}

fn name_of(step: &Done) -> String {
    match &step.change {
        Some(change) if !change.path.is_empty() => change.path.to_string(),
        _ => "the text".into(),
    }
}

fn left(count: usize) -> String {
    match count {
        0 => ", no change is left".into(),
        1 => ", 1 change is left".into(),
        count => format!(", {count} changes are left"),
    }
}

/// All problems of a plan as one.
pub(super) fn one_problem(problems: files::Problems) -> Problem {
    let count = problems.0.len();
    let first = problems.0.into_iter().next();
    let mut problem = first.unwrap_or_else(|| Problem::new("file-access", "nothing could be written", ""));
    if count > 1 {
        problem.message.push_str(&format!(" (and {} more problems)", count - 1));
    }
    problem
}

fn stamp_of(file: &FilePath) -> Option<Stamp> {
    let found = std::fs::metadata(file).ok()?;
    let time = found.modified().ok()?;
    let size = found.len();
    Some(Stamp { time, size })
}

fn read_text(file: &FilePath) -> Option<String> {
    String::from_utf8(std::fs::read(file).ok()?).ok()
}

fn exchange(text: &str, at: usize, old: &str, new: &str) -> String {
    let before = text.get(..at).unwrap_or_default();
    let behind = text.get(at + old.len()..).unwrap_or_default();
    [before, new, behind].concat()
}

/// Finds the piece that is different in two texts.
fn done(old: &str, new: &str, change: Option<Change>, entry: Option<u64>) -> Done {
    let (start, end) = super::engine::different(old, new);
    let old_end = old.len() - (new.len() - end);
    Done {
        change,
        entry,
        at: start,
        old: old.get(start..old_end).unwrap_or_default().into(),
        new: new.get(start..end).unwrap_or_default().into(),
    }
}

/// Leaves values out that were set again later. `None` if there are none.
fn without_repeats(changes: &[Change]) -> Option<Vec<Change>> {
    let is_set = |change: &Change| matches!(change.action, Action::Set { .. });
    let is_set_again = |(number, change): (usize, &Change)| {
        let later = changes.get(number + 1..).unwrap_or_default();
        let is_named = change.path.steps().last() != Some(&Step::NewItem);
        is_named
            && is_set(change)
            && later
                .iter()
                .any(|other| is_set(other) && (other.document, &other.path) == (change.document, &change.path))
    };
    let kept: Vec<Change> = changes
        .iter()
        .enumerate()
        .filter(|(number, change)| !is_set_again((*number, change)))
        .map(|(_, change)| change.clone())
        .collect();
    (kept.len() < changes.len()).then_some(kept)
}

/// Reads `key: value`. The value stays as it was typed.
fn key_and_value(typed: &str) -> Option<(String, String)> {
    let typed = typed.trim();
    let tree = parse(typed);
    if !tree.problems().is_empty() || tree.documents().len() != 1 {
        return None;
    }
    let root = tree.documents().first()?.root?;
    let mut entries = tree.entries(root);
    let (key, value) = entries.next()?;
    let is_single = entries.next().is_none() && tree.node(key).kind == Kind::Scalar;
    let value = tree.raw(tree.node(value).outer()).to_string();
    is_single.then(|| (tree.value(key).into_owned(), value))
}

/// The text of a map without one of its entries. `None` if that is not clear.
fn without_entry(text: &str, index: usize) -> Option<String> {
    let tree = parse(text);
    let root = tree.documents().first()?.root?;
    if tree.node(root).style != ymlio_core::Style::Block {
        return None;
    }
    let entries: Vec<_> = tree.entries(root).collect();
    let line_start = |at: u32| {
        let before = text.get(..at as usize).unwrap_or_default();
        before.rfind(['\n', '\r']).map_or(0, |at| at + 1)
    };
    let (key, _) = entries.get(index)?;
    let start = line_start(tree.node(*key).outer_start);
    let end = match entries.get(index + 1) {
        Some((next, _)) => line_start(tree.node(*next).outer_start),
        None => text.len(),
    };
    let after = exchange(text, start, text.get(start..end)?, "");
    let new_tree = parse(&after);
    let new_root = new_tree.documents().first()?.root?;
    let mut new_entries = new_tree.entries(new_root);
    for (number, (key, value)) in entries.iter().enumerate() {
        if number != index {
            let (new_key, new_value) = new_entries.next()?;
            same_value(&tree, *key, &new_tree, new_key).ok()?;
            same_value(&tree, *value, &new_tree, new_value).ok()?;
        }
    }
    let is_right = new_entries.next().is_none() && new_tree.problems().is_empty();
    drop(new_entries);
    is_right.then_some(after)
}

fn difference(old: &str, new: &str) -> Difference {
    let preview = Preview::new(old, new, 0);
    let mut marks = Vec::new();
    for hunk in &preview.hunks {
        let old_count = hunk.rows.iter().filter(|row| row.side == Side::Old).count();
        let new_lines: Vec<usize> = hunk
            .rows
            .iter()
            .filter(|row| row.side == Side::New)
            .filter_map(|row| row.new_line)
            .collect();
        for (number, line) in new_lines.iter().enumerate() {
            marks.push((line - 1, if number < old_count { '~' } else { '+' }));
        }
        if new_lines.is_empty() {
            marks.push((hunk.new.start.saturating_sub(1), '-'));
        }
    }
    marks.sort_unstable();
    marks.dedup_by_key(|(line, _)| *line);
    Difference {
        lines: preview.changed + preview.added + preview.removed,
        summary: preview.summary(),
        marks,
    }
}
