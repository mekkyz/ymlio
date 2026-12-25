//! Changing values, entries and whole texts, and undoing changes.

use super::{Done, Focus, Session, Tone};
use crate::commands::new_keys::first_message;
use crate::input::STANDARD_INPUT;
use crate::view::area::{Area, Place, find_place};
use crate::view::engine::{Action, Answer, Change, Question, Reading, different};
use crate::view::outline::{EntryId, Holds, first_line};
use crate::view::plural_is;
use confq_core::suggest::closest;
use confq_core::{Json, Kind, Note, Path, Problem, ReadAs, Result, Step, parse, parse_as};

impl Session {
    /// The place for a change, or why there can be none.
    pub(crate) fn check_can_change(&self, entry: EntryId) -> Result<(usize, Path)> {
        if self.outline.problem.is_some() {
            let hint = "i or e opens the line with the mistake";
            return Err(Problem::new("unreadable", "the file has to be readable first", hint));
        }
        let found = self.outline.entry(entry);
        if found.is_double {
            let message = format!("{} appears twice", self.outline.path_for_people(entry));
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

    /// Everything else in the file has to be read as before. False if nothing is different.
    pub(crate) fn commit(&mut self, change: Change) -> Result<bool> {
        let chosen = self.here.map(|here| self.outline.entry(here).identity);
        self.engine.ask(Question::Change(change.clone()));
        let reading = self.read()?;
        let Reading {
            outline,
            notes,
            changes,
        } = *reading;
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
        self.unknown_key = self.first_unknown_key(&old.text, &changes);
        Ok(is_different)
    }

    /// What `set` says about a new key that the program behind the file does not know.
    fn first_unknown_key(&self, before: &str, changes: &[confq_core::Change]) -> Option<String> {
        let place = self.file.as_ref().map(|file| file.to_string_lossy());
        let place = place.as_deref().unwrap_or(STANDARD_INPUT);
        first_message(place, (before, &self.outline.text), changes)
    }

    fn remember(&mut self, done: Done) {
        if self.written.is_some_and(|written| written > self.done.len()) {
            self.written = None;
        }
        self.undone.clear();
        self.done.push(done);
    }

    /// Keeps a note that came with the change.
    fn say_done(&mut self, text: String) {
        let unknown_key = self.unknown_key.take();
        let text = match self.message.take().map(|(_, note)| note).or(unknown_key) {
            Some(note) => format!("{text}. {note}"),
            None => text,
        };
        self.say(Tone::Good, text);
    }

    /// The text may still be broken. False if nothing is different.
    pub(crate) fn commit_text(&mut self, text: String) -> Result<bool> {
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

    /// The line is named only if it is not the one with the mistake.
    pub(crate) fn repair_in_words(&self) -> Option<String> {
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

    /// The repair that was made and undone is not offered again before all others.
    fn next_repair(&self) -> usize {
        let tried = self.tried.as_ref().filter(|(text, _)| *text == self.outline.text);
        tried.map_or(0, |(_, number)| (number + 1) % self.repairs.len().max(1))
    }

    /// It can be undone like every change, and only `s` writes it.
    pub(crate) fn repair(&mut self) -> Result<()> {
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

    pub(super) fn take_text(&mut self, text: String) -> Result<()> {
        self.engine.ask(Question::Read(text));
        self.outline = self.read()?.outline;
        self.after_reading();
        Ok(())
    }

    pub(crate) fn set(&mut self, entry: EntryId, value: &str, read_as: ReadAs) -> Result<()> {
        let (document, path) = self.check_can_change(entry)?;
        let old = self.written_value(entry);
        let name = self.outline.path_for_people(entry);
        let identity = self.outline.entry(entry).identity;
        let action = Action::Set {
            value: value.into(),
            read_as,
            is_odd_key: false,
        };
        if !self.commit(Change { document, path, action })? {
            self.say(Tone::Information, "nothing changed");
            return Ok(());
        }
        let new = self.outline.with_identity(identity).or(self.here);
        let new = new.map(|new| self.written_value(new)).unwrap_or_default();
        self.say_done(format!("{name}: {old} is now {new}"));
        Ok(())
    }

    fn written_value(&self, entry: EntryId) -> String {
        let raw = self.outline.text.get(self.outline.entry(entry).value.clone());
        match first_line(raw.unwrap_or_default().trim_end()) {
            empty if empty.is_empty() => "nothing".into(),
            value => value,
        }
    }

    pub(crate) fn make_text(&mut self, entry: EntryId) -> Result<()> {
        self.check_can_change(entry)?;
        let found = self.outline.entry(entry);
        if found.is_collection() || found.holds == Holds::Alias {
            self.say(Tone::Information, "only a single value can become a text");
            return Ok(());
        }
        if found.is_quoted || found.is_block_text || found.holds == Holds::Text && !self.needs_quotes(entry) {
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

    pub(crate) fn place_for_new_entry(&self) -> Result<EntryId> {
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

    /// `typed` is `key: value` in a map and a value in a list.
    pub(crate) fn new_entry(&self, around: EntryId, typed: &str) -> Result<Change> {
        let place = self.outline.entry(around);
        let is_empty_file = self.outline.entries.is_empty();
        let (document, path) = if is_empty_file {
            (0, Path::default())
        } else {
            self.check_can_change(around)?
        };
        let typed = if self.outline.is_json || self.outline.json == Json::Expected {
            without_comma(typed)
        } else {
            typed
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

    pub(crate) fn add(&mut self, around: EntryId, typed: &str) -> Result<()> {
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

    pub(crate) fn delete(&mut self, entry: EntryId) -> Result<()> {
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
            let action = if path.is_empty() && self.outline.has_several_documents() {
                Action::DeleteDocument
            } else {
                Action::Delete
            };
            Change { document, path, action }
        };
        let gone = (change.action == Action::DeleteDocument).then_some(change.document);
        self.commit(change)?;
        let lines = before.saturating_sub(self.outline.line_count());
        let is_next_item = is_item && next.is_some();
        match (stay, parent) {
            _ if let Some(gone) = gone => {
                let next = gone.min(self.outline.documents.saturating_sub(1));
                let next = self.outline.find(next, &Path::default()).unwrap_or(0);
                self.choose(self.outline.shown(next));
            }
            // the next item has the number of the old one now
            (_, Some(parent)) if is_next_item => {
                let item = self.outline.children(parent).nth(index);
                self.choose(item.unwrap_or(parent));
            }
            // the tree does not show the document around the last entry
            (_, Some(parent)) if next.is_none() && self.outline.is_hidden(parent) => {
                let above = self.outline.children(parent).last();
                self.choose(above.unwrap_or(parent));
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

    /// No path can name one of two equal keys, so the map around it is edited as a text.
    fn without_double(&mut self, entry: EntryId) -> Result<Change> {
        let found = self.outline.entry(entry).clone();
        let around = found.parent.unwrap_or(0);
        let (document, path) = self.check_can_change(around)?;
        let before = self.edit_text(document, &path)?;
        let key = found.key.unwrap_or_default();
        self.engine.ask(Question::WithoutDouble(document, path.clone(), key));
        let after = self.wait_for_text().map_err(|_| {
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

    pub(crate) fn edit_text(&mut self, document: usize, path: &Path) -> Result<String> {
        self.engine.ask(Question::EditText(document, path.clone()));
        self.wait_for_text()
    }

    fn wait_for_text(&mut self) -> Result<String> {
        self.wait_for(|answer| match answer {
            Answer::EditText(text) => Ok(text),
            other => Err(other),
        })?
    }

    /// Opens the chosen part for editing, or the whole text at the line with the mistake.
    pub(crate) fn start_area(&mut self) -> Result<Area> {
        let is_whole = self.outline.problem.is_some() || self.outline.entries.is_empty();
        let Some(here) = self.here.filter(|_| !is_whole) else {
            let line = self.problem_place().unwrap_or(self.line);
            let mut area = Area::new(&self.outline.text, Place::default(), None);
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

    /// If this fails, the area stays open.
    pub(crate) fn finish_area(&mut self, area: &Area) -> Result<()> {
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

    pub(crate) fn replace_part(&mut self, target: &Change, after: String) -> Result<()> {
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

    /// The first line that programs cannot read, also because of an alias without an anchor.
    pub(crate) fn what_is_unreadable(&self) -> Option<String> {
        let first_alias = || {
            self.outline
                .read(&self.outline.text)
                .unknown_aliases()
                .into_iter()
                .next()
        };
        let problem = self.outline.problem.clone().or_else(first_alias)?;
        let line = problem.place.map_or(1, |place| place.line);
        Some(format!("{line} still cannot be read: {}", problem.message))
    }

    pub(crate) fn say_state(&mut self, is_new: bool) {
        match self.what_is_unreadable() {
            Some(text) => self.say(Tone::Bad, format!("line {text}")),
            None if is_new => self.say(Tone::Good, "the file can be read"),
            None => self.say(Tone::Information, "nothing changed"),
        }
    }

    pub(crate) fn undo(&mut self) -> Result<()> {
        let Some(step) = self.done.pop() else {
            self.say(Tone::Information, "there is nothing to undo");
            return Ok(());
        };
        let text = exchange(&self.outline.text, step.at, &step.new, &step.old);
        self.go_to_text(text, &step)?;
        let name = name_of(&step);
        self.undone.push(step);
        self.say(Tone::Information, format!("{name} is as it was before{}", self.left()));
        Ok(())
    }

    pub(crate) fn redo(&mut self) -> Result<()> {
        let Some(step) = self.undone.pop() else {
            self.say(Tone::Information, "there is nothing to redo");
            return Ok(());
        };
        let text = exchange(&self.outline.text, step.at, &step.old, &step.new);
        self.go_to_text(text, &step)?;
        let name = name_of(&step);
        self.done.push(step);
        self.say(Tone::Information, format!("{name} is changed again{}", self.left()));
        Ok(())
    }

    fn left(&self) -> String {
        match self.done.len() {
            0 if self.is_changed() => ", but different from the saved file, s writes it".into(),
            0 => ", no change is left".into(),
            _ if !self.is_changed() => ", as in the saved file".into(),
            count => format!(", {} left", plural_is(count, "change")),
        }
    }

    fn go_to_text(&mut self, text: String, step: &Done) -> Result<()> {
        self.take_text(text)?;
        if !step.entry.is_some_and(|entry| self.choose_identity(entry)) {
            self.go_to_line(self.outline.line_of(step.at));
        }
        Ok(())
    }
}

fn done(old: &str, new: &str, change: Option<Change>, entry: Option<u64>) -> Done {
    let (start, end) = different(old, new);
    let old_end = old.len() - (new.len() - end);
    Done {
        change,
        entry,
        at: start,
        old: old.get(start..old_end).unwrap_or_default().into(),
        new: new.get(start..end).unwrap_or_default().into(),
    }
}

pub(super) fn exchange(text: &str, at: usize, old: &str, new: &str) -> String {
    let before = text.get(..at).unwrap_or_default();
    let behind = text.get(at + old.len()..).unwrap_or_default();
    [before, new, behind].concat()
}

/// With the line that it has in the file. The column would be wrong.
fn in_file(problem: Problem, first: usize) -> Problem {
    let line = problem.place.map_or(1, |place| place.line) + first;
    Problem {
        message: format!("line {line}: {}", problem.message),
        place: None,
        ..problem
    }
}

fn is_worth_saying(note: &Note) -> bool {
    if note.message.contains(" is written as the number ") {
        return true;
    }
    // the screen shows this in its own way
    note.advice.is_none() && !note.message.starts_with("the second parser") && !note.names_new_key()
}

pub(super) fn name_of(step: &Done) -> String {
    match &step.change {
        Some(change) if !change.path.is_empty() => change.path.to_string(),
        Some(change) if change.action == Action::DeleteDocument => format!("document {}", change.document + 1),
        _ => "the text".into(),
    }
}

/// In JSON, many people type the comma behind an entry too.
fn without_comma(typed: &str) -> &str {
    let Some(entry) = typed.trim_end().strip_suffix(',') else {
        return typed;
    };
    let value = key_and_value(entry).map_or(entry.trim().to_string(), |(_, value)| value);
    let tree = parse_as(&value, Json::Expected);
    if tree.is_json() && tree.problems().is_empty() {
        entry
    } else {
        typed
    }
}

/// Reads `key: value`. The value stays as it was typed, with the comment behind it.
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
    let place = tree.node(value).outer();
    let comment = tree.comments().find(|comment| comment.span.start >= place.end);
    let comment = comment.map(|comment| format!(" {}", tree.raw(comment.span)));
    let value = format!("{}{}", tree.raw(place), comment.unwrap_or_default());
    is_single.then(|| (tree.value(key).into_owned(), value))
}
