//! Writing the file, and what happens if another program has changed it.

use super::changing::{exchange, name_of};
use super::{Difference, Done, Misfit, Saved, Session, Stamp, Tone, difference, one_problem};
use crate::files::{self, Options as WriteOptions};
use crate::input::parts_of;
use crate::view::engine::{Action, Answer, Change, Question};
use crate::view::terminal::undisturbed;
use crate::view::{again, plural_is};
use confq_core::markdown::{Top, top};
use confq_core::program::PROGRAM;
use confq_core::{Path, Problem, Result, Step, Tree, delete_order};
use std::path::Path as FilePath;
use std::time::Duration;

const NOTHING_LOST: &str = "nothing is written, your changes are still here";

impl Session {
    /// `None` if a command cannot do the same.
    pub(crate) fn commands(&mut self) -> Option<Vec<String>> {
        if self.is_gone() {
            return None;
        }
        let steps = self.done.get(self.written?..)?;
        let mut changes: Vec<Change> = steps.iter().map(|step| step.change.clone()).collect::<Option<_>>()?;
        if let Some(short) = without_repeats(&changes).filter(|short| self.leads_here(short)) {
            changes = short;
        }
        let joined = in_order_of_delete(&changes);
        let joins_deletes = joined == changes || self.leads_here(&joined);
        // the last document that is left had others beside it before
        let had_more = changes.iter().any(|change| change.action == Action::DeleteDocument);
        let has_documents = had_more || self.outline.has_several_documents();
        let name = self.can_save().then_some(self.name.as_str());
        let commands = crate::view::commands::for_changes(name, &changes, has_documents, joins_deletes);
        // standard input can only be read once, and no editor can open it
        let is_possible = self.can_save()
            || commands.len() == 1 && !commands.iter().any(|one| one.starts_with(&format!("{PROGRAM} edit")));
        is_possible.then_some(commands)
    }

    /// True if these changes make the text of today out of the saved one.
    fn leads_here(&mut self, changes: &[Change]) -> bool {
        self.engine.ask(Question::Repeat(self.saved.clone(), changes.to_vec()));
        let is_same = self.wait_for(|answer| match answer {
            Answer::Repeat(is_same) => Ok(is_same),
            other => Err(other),
        });
        is_same == Ok(true)
    }

    /// A file that programs can read stays one.
    pub(crate) fn check_text(&self) -> Result<()> {
        let before = self.gone.as_ref().unwrap_or(&self.saved);
        let checked = self
            .outline
            .read(&self.outline.text)
            .check_after(&self.outline.read(before));
        checked.map_err(|problem| Problem {
            message: format!("this cannot be written, no program can read it: {}", problem.message),
            ..problem
        })?;
        if self.is_top_of_page && top(&self.whole()) != Top::Yaml(self.outline.text.len()) {
            let message = "this cannot be written, the YAML at the top would end at another line then";
            return Err(Problem::new(
                "other-end",
                message,
                "look for a line with only --- or ...",
            ));
        }
        Ok(())
    }

    /// The text of today with the page of a Markdown file below it.
    fn whole(&self) -> String {
        format!("{}{}", self.outline.text, self.page)
    }

    /// Takes the page of a Markdown file away.
    fn without_page(&self, text: String) -> (String, String) {
        if !self.is_top_of_page {
            return (text, String::new());
        }
        let (yaml, page) = parts_of(&self.name, &text);
        (yaml.to_string(), page.to_string())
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
            Ok(content) if content != format!("{}{}", self.saved, self.page).as_bytes() => {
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
        let content = self.whole().into_bytes();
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
            self.is_changed_outside = false;
            self.difference = difference(&self.saved, &self.outline.text);
            self.say(Tone::Warning, "the file is gone, s writes it again");
            return true;
        }
        let Some(text) = read_text(&file) else { return false };
        let (text, page) = self.without_page(text);
        let was_gone = self.gone.is_some();
        if let Some(saved) = self.gone.take() {
            self.saved = saved;
            self.difference = difference(&self.saved, &self.outline.text);
        }
        if text == self.saved {
            self.page = page;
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
        self.page = page;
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

    /// Makes the own changes in the new file, but only returns them if others than `left_out` do not fit.
    pub(crate) fn repeat_on_new_file(&mut self, left_out: &[Misfit]) -> Result<Vec<Misfit>> {
        let Some(file) = self.file.clone() else {
            return Ok(Vec::new());
        };
        let text = String::from_utf8(files::read_file(&file)?)
            .map_err(|_| Problem::new("unreadable", "the new file is not UTF-8 text", ""))?;
        let (text, page) = self.without_page(text);
        let steps = self.written.and_then(|written| self.done.get(written..));
        let Some(steps) = steps.map(<[Done]>::to_vec) else {
            let message = "a saved change that was undone cannot be repeated there";
            return Err(Problem::new("undone", message, NOTHING_LOST));
        };
        let here = self.here.map(|here| self.outline.entry(here).identity);
        let own = (std::mem::take(&mut self.saved), self.outline.text.clone());
        let (done, undone) = (std::mem::take(&mut self.done), std::mem::take(&mut self.undone));
        let written = self.written.replace(0);
        self.saved.clone_from(&text);
        let again = self.take_text(text).and_then(|()| match &self.outline.problem {
            None => Ok(self.make_again(&own.0, &steps)),
            Some(problem) => {
                let message = format!("the new file cannot be read: {problem}");
                Err(Problem::new("unreadable", message, NOTHING_LOST))
            }
        });
        match again {
            Ok(again) if again.misfits == left_out => {
                self.is_changed_outside = false;
                self.stamp = stamp_of(&file);
                self.page = page;
                self.say_again(&again);
                Ok(Vec::new())
            }
            again => {
                (self.done, self.undone, self.written) = (done, undone, written);
                self.saved = own.0;
                self.take_text(own.1)?;
                here.map(|here| self.choose_identity(here));
                self.message = None;
                let again = again?;
                match again.misfits.first() {
                    Some(first) if again.made == 0 => Err(Problem::new("misfit", first.reason.clone(), NOTHING_LOST)),
                    _ => Ok(again.misfits),
                }
            }
        }
    }

    fn say_again(&mut self, again: &Again) {
        if again.made == 0 {
            return self.say(Tone::Information, "read again, here is the new file");
        }
        let mut text = format!("read again, {} made there", plural_is(again.made, "own change"));
        if let Some(path) = again.both.first() {
            text.push_str(&format!(", {path} was changed by both"));
        }
        if !again.misfits.is_empty() {
            text.push_str(&format!(", left out: {}", names(&again.misfits)));
        }
        let is_smooth = again.both.is_empty() && again.misfits.is_empty();
        self.say(if is_smooth { Tone::Good } else { Tone::Warning }, text);
    }

    fn make_again(&mut self, saved: &str, steps: &[Done]) -> Again {
        let mut own = saved.to_string();
        let mut again = Again::default();
        for step in steps {
            match self.make_step_again(&own, step) {
                Ok(both) => {
                    again.made += 1;
                    again.both.extend(both);
                }
                Err(reason) => again.misfits.push(Misfit {
                    name: name_of(step),
                    reason,
                }),
            }
            own = exchange(&own, step.at, &step.old, &step.new);
        }
        again
    }

    /// Returns the path if the other program has changed it too, or why the change does not fit.
    fn make_step_again(&mut self, own: &str, step: &Done) -> std::result::Result<Option<String>, String> {
        let Some(change) = step.change.clone() else {
            return Err("a change of the whole text cannot be repeated there".into());
        };
        let (place, is_changed_by_both) = {
            let (old, new) = (self.outline.read(own), self.outline.read(&self.outline.text));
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
            return Err(format!("{} cannot be found for certain in the new file", change.path));
        };
        let does_not_fit = |problem: Problem| {
            let reason = problem
                .message
                .trim_end_matches(". The rest of the path is missing too");
            format!("{} does not fit there: {reason}", change.path)
        };
        if let Action::Edit { before, .. } = &change.action
            && self.edit_text(document, &path).map_err(does_not_fit)? != *before
        {
            return Err(format!("{path} was changed by both"));
        }
        let name = path.to_string();
        let action = change.action.clone();
        self.commit(Change { document, path, action }).map_err(does_not_fit)?;
        Ok(is_changed_by_both.then_some(name))
    }
}

/// What came of the own changes in the file of another program.
#[derive(Default)]
struct Again {
    made: usize,
    /// The paths that the other program has changed too.
    both: Vec<String>,
    misfits: Vec<Misfit>,
}

/// Each path once.
fn names(misfits: &[Misfit]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for misfit in misfits {
        if !names.contains(&misfit.name.as_str()) {
            names.push(&misfit.name);
        }
    }
    names.join(", ")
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

/// One call of `delete` finds all its paths first and begins with the last one. So it can count other items than several
/// calls, and leave another comment.
fn in_order_of_delete(changes: &[Change]) -> Vec<Change> {
    let is_delete = |change: &Change| change.action == Action::Delete;
    let calls = changes.chunk_by(|one, two| is_delete(one) && is_delete(two) && one.document == two.document);
    let in_order = calls.map(|call| match call {
        [first, ..] if is_delete(first) => {
            let paths: Vec<Path> = call.iter().map(|change| change.path.clone()).collect();
            let paths = delete_order(&paths).into_iter();
            paths.map(|path| Change { path, ..first.clone() }).collect()
        }
        other => other.to_vec(),
    });
    in_order.collect::<Vec<_>>().concat()
}

/// Leaves values out that were set again later. `None` if there are none.
fn without_repeats(changes: &[Change]) -> Option<Vec<Change>> {
    let is_set = |change: &Change| matches!(change.action, Action::Set { .. });
    let is_same = |one: &Change, two: &Change| (one.document, &one.path) == (two.document, &two.path);
    let is_set_again = |(number, change): (usize, &Change)| {
        let later = changes.get(number + 1..).unwrap_or_default();
        let is_named = change.path.steps().last() != Some(&Step::NewItem);
        is_named && is_set(change) && later.iter().any(|other| is_set(other) && is_same(other, change))
    };
    let mut kept: Vec<Change> = changes
        .iter()
        .enumerate()
        .filter(|(number, change)| !is_set_again((*number, change)))
        .map(|(_, change)| change.clone())
        .collect();
    let is_odd = |change: &Change| matches!(change.action, Action::Set { is_odd_key: true, .. });
    for change in &mut kept {
        // the one that is left has to make the key
        let was_odd = changes.iter().any(|other| is_odd(other) && is_same(other, change));
        if let Action::Set { is_odd_key, .. } = &mut change.action {
            *is_odd_key |= was_odd;
        }
    }
    (kept.len() < changes.len()).then_some(kept)
}
