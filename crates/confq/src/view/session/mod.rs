//! What the view knows and can do, without drawing anything.

mod changing;
mod moving;
mod saving;

use super::area::Area;
use super::engine::{Answer, Change, Draft, Engine, Question, Reading};
use super::outline::{EntryId, Outline};
use super::search;
use crate::files;
use crate::input::{language_of, parts_of};
use crate::language::is_markdown_name;
use confq_core::lint::{Finding, Rule};
use confq_core::preview::{Preview, Side};
use confq_core::why::Why;
use confq_core::{Problem, Repair, Result, parse};
use saving::stamp_of;
use std::collections::HashSet;
use std::path::{Path as FilePath, PathBuf};
use std::time::SystemTime;

/// From this size on nobody waits for an answer that can come later.
const LONG: usize = if cfg!(test) { 20_000 } else { 300_000 };

/// Up to this size the first screen shows the possible repairs already.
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

/// A value that programs read differently than people.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Trap {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) entry: EntryId,
    pub(super) message: String,
    pub(super) fix: String,
    /// False if the trap is about the key, a comma or the shape of a text.
    needs_quotes: bool,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct Difference {
    pub(super) lines: usize,
    pub(super) summary: String,
    /// The changed lines of today with their signs: `~` for another line, `+` for a new one and `-` where one went.
    pub(super) marks: Vec<(usize, char)>,
}

/// An own change that has no place in the file of another program.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Misfit {
    /// Its path.
    pub(super) name: String,
    pub(super) reason: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Saved {
    Written,
    /// Nothing was written.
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
    /// What is below the YAML at the top of a Markdown file. It is only written back.
    page: String,
    pub(super) is_top_of_page: bool,
    /// What the file held before it was removed.
    gone: Option<String>,
    pub(super) outline: Outline,
    pub(super) difference: Difference,
    pub(super) engine: Engine,

    /// The entry that keys work on.
    pub(super) here: Option<EntryId>,
    open: HashSet<u64>,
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
    /// How many changes are in the file already. `None` if they were undone after that.
    written: Option<usize>,

    pub(super) traps: Vec<Trap>,
    /// The entries with a trap or with a key that appears twice.
    pub(super) trapped: Vec<EntryId>,
    /// The best one first.
    pub(super) repairs: Vec<Repair>,
    /// What a broken text looks like if it is not YAML.
    pub(super) looks_like: Option<&'static str>,
    /// The broken text that was repaired, and with which repair. The next time another one is made.
    tried: Option<(String, usize)>,
    pub(super) draft: Option<Result<Draft>>,
    pub(super) checked: Option<Box<Outline>>,
    pub(super) why: Option<Box<Why>>,
    why_entry: Option<EntryId>,
    /// The number of the last question.
    asked: u64,
    waits_for_draft: Option<u64>,
    waits_for_check: Option<u64>,
    waits_for_why: Option<u64>,
    waits_for_traps: bool,
    waits_for_repairs: bool,

    pub(super) message: Option<(Tone, String)>,
    /// About a new key of the last change, for the message that it is done.
    unknown_key: Option<String>,
    pub(super) is_changed_outside: bool,
}

impl Session {
    pub(super) fn new(file: Option<PathBuf>, name: String, text: String) -> Result<Session> {
        let json = language_of(&name).json();
        // a file that is YAML as a whole was opened before too
        let is_top_of_page = is_markdown_name(&name) && !parse(&text).problems().is_empty();
        let (text, page) = if is_top_of_page {
            let (yaml, page) = parts_of(&name, &text);
            (yaml.to_string(), page.to_string())
        } else {
            (text, String::new())
        };
        let mut session = Session {
            stamp: file.as_deref().and_then(stamp_of),
            file,
            name,
            saved: text.clone(),
            page,
            is_top_of_page,
            gone: None,
            outline: Outline::default(),
            difference: Difference::default(),
            engine: Engine::start(text, json),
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
            unknown_key: None,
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

    pub(super) fn is_long(&self) -> bool {
        self.outline.text.len() > LONG
    }

    /// Takes every other answer that comes meanwhile.
    fn read(&mut self) -> Result<Box<Reading>> {
        loop {
            match self.engine.wait()? {
                Answer::Read(reading) => return reading,
                other => self.take(other),
            }
        }
    }

    /// True if there is something new to draw.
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
            // the one who asks for these waits for them
            Answer::Read(_) | Answer::EditText(_) | Answer::Split(_) | Answer::Repeat(_) => {}
        }
    }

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

    pub(super) fn ask_for_check(&mut self, area: &Area) {
        let number = self.next_number();
        self.waits_for_check = Some(number);
        let place = area
            .target
            .as_ref()
            .map(|change| (change.document, change.path.clone()));
        self.engine.ask(Question::Check(number, area.text(), place));
        self.wait_until(|session| session.waits_for_check.is_none());
    }

    /// Only once for each entry.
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
        // the mistake itself is shown in another way, but not YAML in a JSON file, because confq can read that
        let has_mistake = self.outline.problem.is_some();
        let is_shown = |finding: &Finding| finding.rule != Rule::Syntax || !has_mistake;
        let traps = findings.into_iter().filter(is_shown);
        let trap = |finding: Finding| {
            let start = finding.place.offset;
            let id = self.outline.at_place(start).unwrap_or_default();
            let entry = self.outline.entry(id);
            Trap {
                start,
                end: finding.end.offset,
                entry: id,
                message: finding.message,
                fix: finding.fix,
                needs_quotes: can_have_quotes(finding.rule) && (entry.outer_start..entry.value.end).contains(&start),
            }
        };
        traps.map(trap).collect()
    }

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

    pub(super) fn is_changed(&self) -> bool {
        self.is_gone() || self.saved != self.outline.text
    }

    pub(super) fn is_gone(&self) -> bool {
        self.gone.is_some()
    }

    /// False for a text from standard input.
    pub(super) fn can_save(&self) -> bool {
        self.file.is_some()
    }

    /// For the plain way, where a trap that comes later is never read out.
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
        self.say(Tone::Bad, with_hint(problem));
    }

    /// The line of the first mistake, the first one is 0.
    pub(super) fn problem_place(&self) -> Option<usize> {
        let problem = self.outline.problem.as_ref()?;
        Some(problem.place.map_or(0, |place| place.line.saturating_sub(1)))
    }

    pub(super) fn trap(&self, entry: EntryId) -> Option<&Trap> {
        self.traps.iter().find(|trap| trap.entry == entry)
    }

    /// True if quotes around the value help against a trap.
    pub(super) fn needs_quotes(&self, entry: EntryId) -> bool {
        let mut traps = self.traps.iter().filter(|trap| trap.entry == entry);
        traps.any(|trap| trap.needs_quotes)
    }

    /// The sign of the first changed line between two lines.
    pub(super) fn mark(&self, first: usize, last: usize) -> Option<char> {
        let marks = &self.difference.marks;
        let next = marks.partition_point(|(line, _)| *line < first);
        marks.get(next).filter(|(line, _)| *line <= last).map(|(_, sign)| *sign)
    }

    pub(super) fn file(&self) -> Option<&FilePath> {
        self.file.as_deref()
    }
}

/// The other traps stay with quotes around the value.
fn can_have_quotes(rule: Rule) -> bool {
    use Rule::{Base60, BooleanWord, LeadingZero, LostZero, NumberOrText, RoundedNumber, Syntax};
    let is_about_words = matches!(rule, BooleanWord | LostZero | LeadingZero | Base60 | NumberOrText);
    is_about_words || matches!(rule, RoundedNumber | Syntax)
}

pub(super) fn with_hint(problem: &Problem) -> String {
    if problem.hint.is_empty() {
        problem.to_string()
    } else {
        format!("{problem}, {}", problem.hint)
    }
}

pub(super) fn one_problem(problems: files::Problems) -> Problem {
    let count = problems.0.len();
    let first = problems.0.into_iter().next();
    let mut problem = first.unwrap_or_else(|| Problem::new("file-access", "nothing could be written", ""));
    if count > 1 {
        problem.message.push_str(&format!(" (and {} more problems)", count - 1));
    }
    problem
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
