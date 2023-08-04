//! Writing the file, and what happens if another program has changed it.

use super::changing::exchange;
use super::{Difference, Done, Saved, Session, Stamp, Tone, difference, one_problem};
use crate::files::{self, Options as WriteOptions};
use crate::view::engine::{Action, Answer, Change, Question};
use crate::view::terminal::undisturbed;
use crate::view::{again, plural_is};
use std::path::Path as FilePath;
use std::time::Duration;
use ymlio_core::{Path, Problem, Result, Step, Tree, parse};

impl Session {
    /// `None` if a command cannot do the same.
    pub(crate) fn commands(&mut self) -> Option<Vec<String>> {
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
        let commands = crate::view::commands::for_changes(name, &changes, has_documents);
        // standard input can only be read once, and no editor can open it
        let is_possible =
            self.can_save() || commands.len() == 1 && !commands.iter().any(|one| one.starts_with("ymlio edit"));
        is_possible.then_some(commands)
    }

    /// A file that programs can read stays one.
    pub(crate) fn check_text(&self) -> Result<()> {
        let before = self.gone.as_ref().unwrap_or(&self.saved);
        let checked = parse(&self.outline.text).check_after(&parse(before));
        checked.map_err(|problem| Problem {
            message: format!("this cannot be written, no program can read it: {}", problem.message),
            ..problem
        })
    }

    /// Never writes over a file that another program has changed.
    pub(crate) fn save(&mut self) -> Result<Saved> {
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
            // the file is gone, so nothing can be lost
            Err(problem) if problem.code == "no-file" => None,
            Err(problem) => return Err(problem),
        };
        self.check_text()?;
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

    /// True if there is something new to draw.
    pub(crate) fn look_outside(&mut self, is_looking: bool) -> bool {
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
            let was_different = std::mem::take(&mut self.is_changed_outside);
            if was_gone {
                self.say(Tone::Information, "the file is there again, and it is the same");
            } else if was_different {
                self.say(Tone::Information, "the file is the same again");
            }
            return was_gone || was_different;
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
    pub(crate) fn repeat_on_new_file(&mut self) -> Result<()> {
        let Some(file) = self.file.clone() else { return Ok(()) };
        let text = String::from_utf8(files::read_file(&file)?)
            .map_err(|_| Problem::new("unreadable", "the new file is not UTF-8 text", ""))?;
        let steps = self.written.and_then(|written| self.done.get(written..));
        let steps = steps.filter(|steps| steps.iter().all(|step| step.change.is_some()));
        let Some(steps) = steps.map(<[Done]>::to_vec) else {
            let hint = "nothing is written, your text is still here";
            return Err(Problem::new(
                "whole-text",
                "a change of the whole text cannot be repeated there",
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
                let own = plural_is(count, "own change");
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

    /// Returns the paths that the other program has changed too.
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
}

pub(super) fn stamp_of(file: &FilePath) -> Option<Stamp> {
    let found = std::fs::metadata(file).ok()?;
    let time = found.modified().ok()?;
    let size = found.len();
    Some(Stamp { time, size })
}

fn read_text(file: &FilePath) -> Option<String> {
    String::from_utf8(std::fs::read(file).ok()?).ok()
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
