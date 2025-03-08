//! The changes of one file, alone or as one of several.

use super::changes::{
    ChangedValue, Changing, Deleted, Request, Work, already_there, check_value, close_key, leave_out, say_typed_break,
    there_is,
};
use super::questions::entries;
use super::targets::{Seen, Targets, several_documents};
use crate::command_line::Call;
use crate::conditions::{Condition, EmptyKeys, Fit};
use crate::failure::{Failure, Result};
use crate::input::shown_name;
use crate::output::{plural, say_note};
use crate::places::{Wanted, has_value, line_in_list};
use crate::spelling::{Spelling, Word};
use std::collections::HashSet;
use ymlio_core::{
    Action, Address, Change, Changed, Editor, Kind, Note, Path, Problem, SortOptions, Step, TokenKind, Tree, parse,
};

pub(super) struct FileChange {
    pub(super) place: String,
    pub(super) before: String,
    pub(super) after: Changed,
    pub(super) values: Vec<ChangedValue>,
}

/// A document or an entry that is meant and does not have the value.
pub(super) struct Lacking {
    pub(super) file: String,
    pub(super) document: usize,
    /// The line where the document starts, if the file has several.
    pub(super) line: Option<usize>,
    pub(super) entry: Option<Path>,
    /// The path that was asked for.
    pub(super) wanted: String,
}

/// What was found in all files together.
#[derive(Default)]
pub(super) struct Count {
    /// Files in which nothing is meant.
    pub(super) other_files: usize,
    /// Values that are already right.
    pub(super) same: usize,
    pub(super) lacking: Vec<Lacking>,
    pub(super) templates: Vec<String>,
    /// The command with a value for `--where` that one of the files has.
    pub(super) similar: Option<String>,
    /// One for each path.
    pub(super) seen: Vec<Seen>,
    pub(super) empty: EmptyKeys,
    /// One for each path, `None` without a star.
    paths: Vec<Option<Spelling>>,
    conditions: Vec<Spelling>,
}

const TAKE_AWAY: &str = "take this --without away if that is right";

impl Count {
    pub(super) fn new(request: &Request) -> Count {
        let paths = || request.steps.iter().map(|work| work.wanted().address());
        let with_star = |path: &&Address| path.count_stars() > 0;
        let entries = paths().flatten().find(with_star).cloned().unwrap_or_default();
        let path_of = |work: &Work| match work.wanted() {
            Wanted::Path { typed, address } if with_star(&address) => Some(Spelling::of_changed_path(typed, address)),
            _ => None,
        };
        let conditions = request.choice.conditions().iter();
        Count {
            seen: request.steps.iter().map(|_| Seen::default()).collect(),
            paths: request.steps.iter().map(path_of).collect(),
            conditions: conditions
                .map(|condition| Spelling::of_changed_places(condition, &entries))
                .collect(),
            ..Count::default()
        }
    }

    /// The failure if a key of a condition or a path is most likely a mistake.
    pub(super) fn mistake(&self, call: &Call, request: &Request) -> Option<Failure> {
        let idle = |spelling: &Spelling| {
            let (message, tip) = spelling.idle(call)?;
            let tip = Some(tip).filter(|tip| !tip.is_empty());
            Some(Failure::new(message).tip(tip.unwrap_or_else(|| TAKE_AWAY.into())))
        };
        let paths = request.steps.iter().filter_map(|work| match work.wanted() {
            Wanted::Path { typed, address } => Some((typed.as_str(), address, "")),
            Wanted::Line { .. } => None,
        });
        let words: Vec<Word> = paths.chain(self.conditions.iter().map(Spelling::word)).collect();
        let of_condition = |(spelling, condition): (&Spelling, &Condition)| {
            let mistake = spelling.mistake(call, &words);
            let mistake = mistake.or_else(|| only_deeper(call, request, spelling, condition));
            mistake.or_else(|| idle(spelling))
        };
        let mut conditions = self.conditions.iter().zip(request.choice.conditions().iter());
        let condition = conditions.find_map(of_condition);
        if condition.is_some() || request.options.creates_path {
            return condition;
        }
        let path = |(spelling, work): (&Option<Spelling>, &Work)| {
            let spelling = spelling.as_ref()?;
            if let Work::Rename { wanted, name } = work
                && spelling.means(|meant| wanted.address().and_then(|old| meant.key_beside(old)) == Some(name))
            {
                // an earlier call has renamed it
                return None;
            }
            let failure = spelling.mistake(call, &words)?;
            Some(if work.can_add() {
                failure.tip("--create adds it as a new key")
            } else {
                failure
            })
        };
        self.paths.iter().zip(&request.steps).find_map(path)
    }

    /// What to say about each `--without` with a key that is nowhere, unless it asks for the places that get this key.
    fn idle(&self, request: &Request) -> impl Iterator<Item = String> {
        let is_new = |address: &Address| {
            let mut paths = request.steps.iter().map(|work| work.wanted().address());
            paths.any(|path| path == Some(address))
        };
        let conditions = self.conditions.iter().zip(request.choice.conditions().iter());
        conditions.filter_map(move |(spelling, condition)| spelling.idle_key().filter(|_| !is_new(&condition.address)))
    }

    pub(super) fn say_idle(&self, request: &Request, place: &str) {
        for message in self.idle(request).chain(self.empty.notes()) {
            say_note(format!("{place}: {message}"));
        }
    }

    /// Counts the documents of one file that fit and stay without a value, for each path that `set` changes.
    pub(super) fn say_lacking_in_file(&self, request: &Request, place: &str) {
        for work in &request.steps {
            let path = work.wanted().address().map(ToString::to_string).unwrap_or_default();
            let count = self.lacking.iter().filter(|lacking| lacking.wanted == path).count();
            if count == 0 || !work.is_set() {
                continue;
            }
            let have = if count == 1 { "has" } else { "have" };
            // another path of the same call can change them
            let stay = match (request.steps.len(), count) {
                (1, 1) => " and stays as it is",
                (1, _) => " and stay as they are",
                _ => "",
            };
            let what = format!(
                "{} {}",
                plural(count, "document"),
                request.choice.conditions().in_words()
            );
            say_note(format!("{place}: {what} {have} no {path}{stay}"));
        }
    }

    /// Says that only `--without` is the reason why nothing changes.
    pub(super) fn say_left_out(&self, request: &Request, place: &str) {
        for (seen, work) in self.seen.iter().zip(&request.steps) {
            let count = seen.left_out;
            if seen.has_target || count == 0 {
                continue;
            }
            let (all, verb) = (count == seen.entries, if count == 1 { "is" } else { "are" });
            let what = match (work.has_star(), all) {
                (true, true) if count == 1 => "the only entry".to_string(),
                (true, true) => format!("all {}", entries(count)),
                (true, false) => entries(count),
                (false, _) => plural(count, "document"),
            };
            say_note(format!("{place}: {what} {verb} left out by --without"));
        }
    }

    /// Why nothing changes at one of the paths with a star. For `delete`, this is only a note.
    pub(super) fn failures(&self, call: &Call, request: &Request, place: (&str, Option<usize>)) -> Vec<Failure> {
        let (mut failures, mut gone) = (Vec::new(), Vec::new());
        let deeper: String = self.conditions.iter().map(Spelling::but_deeper).collect();
        let mut works = self.seen.iter().zip(&request.steps);
        if works.any(|(seen, work)| seen.has_target && !work.is_set()) {
            let stop = |message| Failure::new(message).in_file(shown_name(place.0)).tip(TAKE_AWAY);
            failures.extend(self.idle(request).map(stop));
        }
        for ((seen, spelling), work) in self.seen.iter().zip(&self.paths).zip(&request.steps) {
            let Some(spelling) = spelling else { continue };
            let similar = self.similar.clone().unwrap_or_default();
            let Some(failure) = seen.failure(call, request, work, place, spelling, similar) else {
                continue;
            };
            if seen.has_start && !work.is_set() {
                gone.extend(
                    failure
                        .messages
                        .into_iter()
                        .map(|message| message.text + &spelling.close() + &deeper),
                );
            } else {
                failures.push(failure);
            }
        }
        if failures.is_empty() {
            gone.iter().for_each(say_note);
        }
        failures
    }
}

/// The failure if a key is only deeper than its condition says. It can be meant that way, so the first tip asks the same.
fn only_deeper(call: &Call, request: &Request, spelling: &Spelling, condition: &Condition) -> Option<Failure> {
    let (message, deeper) = spelling.only_deeper(call)?;
    let failure = Failure::new(message);
    let only_takes = !request.steps.iter().any(Work::is_set);
    if !condition.is_without {
        // what no --where fits is not deleted, and a script can run it again
        return (!only_takes).then(|| failure.tip(deeper));
    }
    let same = || {
        let conditions = request.choice.conditions().iter();
        let has_other = conditions.filter(|one| one.address.count_stars() > 0).count() > 1;
        let [
            Work::Set {
                wanted: Wanted::Path { typed, .. },
                ..
            },
        ] = request.steps.as_slice()
        else {
            return None;
        };
        // [*] with --create adds the key everywhere, and with a value that is nowhere it stops again
        if has_other || condition.has_value() || request.options.creates_path {
            return None;
        }
        let (path, right) = spelling.with_star()?;
        let words = [
            (typed.as_str(), &*path.to_string()),
            (&condition.typed, &right.to_string()),
        ];
        let command = call.corrected_words(&words);
        Some(format!("if that is right: {command}"))
    };
    Some(failure.tip(same().unwrap_or_else(|| TAKE_AWAY.into())).tip(deeper))
}

impl Changing<'_> {
    /// The new text of the file, `None` if nothing in it changes.
    pub(super) fn prepare(&self, count: &mut Count) -> Result<Option<FileChange>> {
        let in_file = |problem: Problem| Failure::from(problem).in_file(self.source.shown_name());
        self.look_at_conditions(count)?;
        let conditions = self.request.choice.conditions();
        let others = conditions.documents(self.tree, &Address::default(), Fit::No);
        if count.similar.is_none() && others.map_err(in_file)?.len() == self.tree.documents().len() {
            count.similar = conditions.other_value(self.call, self.tree);
        }
        let mut editor = Editor::new(self.tree).map_err(in_file)?;
        let mut values = Vec::new();
        let (mut is_meant, mut deleted) = (false, Deleted::default());
        let mut sorted = Vec::new();
        for (number, work) in self.request.steps.iter().enumerate() {
            let is_set = work.is_set();
            // an earlier step may have added the place of this one, but paths to delete belong to the old text
            let text = editor.text().to_string();
            let again = (number > 0 && is_set).then(|| parse(&text));
            let mut seen = Seen::default();
            let found = self.find(number, work, again.as_ref(), &editor, &mut seen, count)?;
            is_meant |= seen.has_target || seen.lacking > 0;
            if is_set {
                values.extend(self.set(work, again.as_ref().unwrap_or(self.tree), found, &mut editor, count)?);
                continue;
            }
            if let Work::Rename { wanted, name } = work {
                values.extend(self.new_names(wanted, found, name, &mut editor)?);
                continue;
            }
            if let Work::Move { wanted, to } = work {
                values.extend(self.new_places(wanted, &found, to, &mut editor)?);
                continue;
            }
            if let Work::Sort { options, .. } = work {
                let count = found.len();
                let found = found.into_iter().filter(|place| self.can_sort(work, options, place));
                let found: Vec<_> = found.collect();
                if found.is_empty() && count > 0 && !self.is_one_of_several {
                    return Err(nothing_to_sort(work, count).in_file(self.source.shown_name()));
                }
                sorted.extend(found);
                continue;
            }
            for (document, path) in found {
                let (line, old) = old_value(self.tree, document, &path).unzip();
                let name = path.to_string();
                if deleted.add(self.tree, document, path, work.wanted()).map_err(in_file)? {
                    values.push(ChangedValue {
                        line: line.unwrap_or_else(|| typed_line(work.wanted())),
                        path: name,
                        // one of two equal keys has no path
                        old: Some(old.unwrap_or_default()),
                        new: None,
                        name: None,
                        to: None,
                    });
                }
            }
        }
        count.other_files += usize::from(!is_meant);
        self.sort(&sorted, &mut editor)?;
        if values.is_empty() && editor.text() == self.tree.text() {
            return Ok(None);
        }
        let has_star = self.request.has_star();
        deleted.delete(&mut editor, has_star).map_err(in_file)?;
        let mut after = editor.finish().map_err(in_file)?;
        values.extend(self.new_orders(&after.changes));
        // the list of all values shows the new ones
        let is_other = |note: &Note| !note.message.ends_with("is a new key");
        let mut seen = HashSet::new();
        let first = after.notes.into_iter().filter(is_other);
        let mut notes: Vec<Note> = first.filter(|note| seen.insert(note.clone())).collect();
        if !self.request.options.creates_path {
            let close = |work| self.close_to_new_key(work, &after.changes);
            notes.extend(self.request.steps.iter().filter_map(close));
        }
        if !self.is_one_of_several && !self.request.has_star() {
            for change in &after.changes {
                let note = already_there(self.tree, change, self.request.options.creates_path);
                notes.extend(note.filter(|note| seen.insert(note.clone())));
            }
        }
        after.notes = notes;
        Ok(Some(FileChange {
            place: self.source.shown_name().to_string(),
            before: self.source.text.clone(),
            after,
            values,
        }))
    }

    /// The maps and lists with another order, from the top of the file to its end.
    fn new_orders(&self, changes: &[Change]) -> Vec<ChangedValue> {
        let sorted = changes.iter().filter(|change| change.action == Action::Sort);
        let mut found: Vec<_> = sorted
            .filter_map(|change| Some((change, self.tree.find(change.document, &change.path).ok()?)))
            .collect();
        found.sort_by_key(|(_, found)| self.tree.node(found.value).span.start);
        let value = |(change, found): (&Change, ymlio_core::Found)| ChangedValue {
            line: line_in_list(self.tree, &found),
            path: change.path.to_string(),
            old: None,
            new: None,
            name: None,
            to: None,
        };
        found.into_iter().map(value).collect()
    }

    /// A star leads to single values too, and `[**]` to lists that nobody thought of.
    fn can_sort(&self, work: &Work, options: &SortOptions, (document, path): &(usize, Path)) -> bool {
        let kind = self
            .tree
            .find(*document, path)
            .map(|found| self.tree.node(found.value).kind);
        let is_deep = work.wanted().address().is_some_and(Address::is_only_for_existing);
        let takes_lists = !is_deep || options.values || options.by.is_some();
        !work.has_star() || kind.is_ok_and(|kind| kind == Kind::Map || kind == Kind::List && takes_lists)
    }

    /// Renames the keys, each one once however its path is written, and lists them.
    fn new_names(
        &self,
        wanted: &Wanted,
        found: Vec<(usize, Path)>,
        name: &str,
        editor: &mut Editor,
    ) -> Result<Vec<ChangedValue>> {
        self.rename(wanted, &found, name, editor)?;
        let is_new = |(_, path): &&(usize, Path)| path.steps().last().and_then(Step::as_key) != Some(name);
        let line = |(document, path): &(usize, Path)| match wanted {
            Wanted::Line { .. } => typed_line(wanted),
            Wanted::Path { .. } => old_value(self.tree, *document, path).unzip().0.unwrap_or_default(),
        };
        let value = |place: &(usize, Path)| ChangedValue {
            line: line(place),
            path: place.1.to_string(),
            old: None,
            new: None,
            name: Some(name.to_string()),
            to: None,
        };
        Ok(found.iter().filter(is_new).map(value).collect())
    }

    /// Moves the entries and lists the ones with another path.
    fn new_places(
        &self,
        wanted: &Wanted,
        found: &[(usize, Path)],
        to: &Address,
        editor: &mut Editor,
    ) -> Result<Vec<ChangedValue>> {
        let new = self.move_entries(wanted, found, to, editor)?;
        let changed = found.iter().zip(new).filter(|((_, path), new)| path != new);
        let value = |((document, path), new): (&(usize, Path), Path)| ChangedValue {
            line: old_value(self.tree, *document, path).unzip().0.unwrap_or_default(),
            path: path.to_string(),
            old: None,
            new: None,
            name: None,
            to: Some(new.to_string()),
        };
        Ok(changed.map(value).collect())
    }

    /// Names a key such as `services[*].image` if a path with a star adds `images` next to it.
    fn close_to_new_key(&self, work: &Work, changes: &[Change]) -> Option<Note> {
        let address = work.wanted().address().filter(|_| work.has_star())?;
        let (entries, rest) = address.split_at_star(address.count_stars());
        let rest: Path = rest.to_string().parse().ok()?;
        let (around, last) = rest.split_last()?;
        let mut new = changes
            .iter()
            .filter(|change| matches!(change.action, Action::Add(_)) && change.path.steps().last() == Some(last));
        let key = new.find_map(|change| close_key(self.tree, change.document, &change.path))?;
        let path = entries.join(&Address::from(around.join(Step::Key(key))));
        Some(there_is(&path.to_string()))
    }

    /// The places that change with this step. `again` is the text after the earlier ones.
    fn find(
        &self,
        number: usize,
        work: &Work,
        again: Option<&Tree>,
        editor: &Editor,
        seen: &mut Seen,
        count: &mut Count,
    ) -> Result<Vec<(usize, Path)>> {
        let now = again.unwrap_or(self.tree);
        if let Some(Some(spelling)) = count.paths.get_mut(number) {
            spelling.look(now);
            self.check_spelling(count)?;
        }
        let targets = if work.has_star() {
            self.targets(again, work, editor, seen, &mut count.empty)?
        } else if self.is_one_of_several {
            self.documents(now, work, seen)?
        } else {
            let (creates, choice) = (work.creates(self.request), &self.request.choice);
            let found = choice.several(self.call, self.source, (now, self.tree), work.wanted(), creates)?;
            seen.left_out = if found.is_empty() {
                self.count_left_out(now, work)?
            } else {
                0
            };
            let lacking = self.documents_without(work, &found)?;
            Targets { found, lacking }
        };
        if let Some(address) = work.wanted().address().filter(|_| !work.has_star()) {
            for document in self.documents_left_out(now, work, address)? {
                let conditions = self.request.choice.conditions();
                let file = (self.source.shown_name(), self.tree);
                conditions.add_empty(&mut count.empty, file, address, (document, None));
            }
        }
        seen.has_target |= !targets.found.is_empty();
        if let Some(all) = count.seen.get_mut(number) {
            all.add(seen);
        }
        if !work.has_star() || work.can_add() {
            let has_several = self.tree.documents().len() > 1;
            count
                .lacking
                .extend(targets.lacking.into_iter().map(|(document, entry)| Lacking {
                    file: self.source.shown_name().to_string(),
                    document,
                    line: has_several.then(|| self.tree.document_title(document).line),
                    entry: work.has_star().then_some(entry),
                    wanted: work.wanted().address().map(ToString::to_string).unwrap_or_default(),
                }));
        }
        Ok(targets.found)
    }

    /// Writes one value in all these places and lists what changed.
    fn set(
        &self,
        work: &Work,
        now: &Tree,
        places: Vec<(usize, Path)>,
        editor: &mut Editor,
        count: &mut Count,
    ) -> Result<Vec<ChangedValue>> {
        let Work::Set { wanted, value } = work else {
            return Ok(Vec::new());
        };
        let options = self.request.options;
        for (document, path) in &places {
            // whether a key of an entry is a mistake was already checked for all entries together
            if !work.has_star() || now.find(*document, path).is_ok() {
                check_value(self.call, self.source, now, (*document, path), wanted, value, options)?;
            }
        }
        say_typed_break(self.source, now, &places, value, options);
        let result = editor.set_in_documents(&places, value, options).map(drop);
        result.map_err(|(document, problem)| {
            let stopped = named_place(&places, document, &problem.message);
            let (is_missing, needs_steps) = (problem.is_missing(), problem.code == "missing-steps");
            let failure = self.cannot_set(now, work, &places, (document, problem));
            match wanted.address().filter(|_| work.has_star()) {
                Some(address) if is_missing => {
                    let tip = leave_out(self.call, now, address, &places, &stopped);
                    self.with_only_existing(failure, address).tip(tip)
                }
                Some(address) if needs_steps => self.with_only_existing(failure, address),
                _ => failure,
            }
        })?;
        let after = editor.text().to_string();
        let after = parse(&after);
        if after.text() == now.text() {
            count.same += places.len();
            return Ok(Vec::new());
        }
        let mut values = Vec::new();
        for (document, path) in places {
            if is_same(now, &after, document, &path) {
                count.same += 1;
                continue;
            }
            let (line, old) = old_value(now, document, &path).unzip();
            let path = new_path(&after, document, &path);
            let added = || after.find(document, &path).map(|found| line_in_list(&after, &found));
            values.push(ChangedValue {
                // a place such as `users[+].name` is not found again
                line: line.or_else(|| added().ok()).unwrap_or_else(|| "1".into()),
                path: path.to_string(),
                old,
                new: Some(text_of(&after, document, &path)),
                name: None,
                to: None,
            });
        }
        Ok(values)
    }

    pub(super) fn look_at_conditions(&self, count: &mut Count) -> Result<()> {
        count
            .conditions
            .iter_mut()
            .for_each(|condition| condition.look(self.tree));
        self.check_spelling(count)
    }

    /// In several files, a key is only a mistake if none of them has it.
    fn check_spelling(&self, count: &Count) -> Result<()> {
        if self.is_one_of_several {
            return Ok(());
        }
        match count.mistake(self.call, self.request) {
            Some(mistake) => Err(mistake.in_file(self.source.shown_name())),
            None => Ok(()),
        }
    }

    /// The documents of a single file that the conditions mean, but that do not have the value.
    fn documents_without(&self, work: &Work, found: &[(usize, Path)]) -> Result<Vec<(usize, Path)>> {
        let choice = &self.request.choice;
        let Some(address) = work.wanted().address().filter(|_| choice.has_conditions()) else {
            return Ok(Vec::new());
        };
        let meant = choice.conditions().documents(self.tree, address, Fit::Yes);
        let meant = meant.map_err(|problem| Failure::from(problem).in_file(self.source.shown_name()))?;
        Ok(not_among(meant, found))
    }

    /// How many documents `--without` leaves out, or only the ones with the value if there are some.
    fn count_left_out(&self, now: &Tree, work: &Work) -> Result<usize> {
        let Some(address) = work.wanted().address() else {
            return Ok(1);
        };
        let with_value = self.documents_left_out(now, work, address)?.len();
        if with_value > 0 {
            return Ok(with_value);
        }
        let all = self
            .request
            .choice
            .conditions()
            .documents(self.tree, address, Fit::LeftOut);
        let all = all.map_err(|problem| Failure::from(problem).in_file(self.source.shown_name()))?;
        Ok(all.len())
    }

    /// The documents that would change if `--without` did not leave them out.
    fn documents_left_out(&self, now: &Tree, work: &Work, address: &Address) -> Result<Vec<usize>> {
        let in_file = |problem: Problem| Failure::from(problem).in_file(self.source.shown_name());
        // a new item has no value yet, so its list is looked for
        let list = address.list_of_new_item();
        let creates = if self.is_one_of_several {
            self.request.options.creates_path
        } else {
            work.creates(self.request)
        };
        let conditions = self.request.choice.conditions();
        let mut found = Vec::new();
        for document in conditions
            .documents(self.tree, address, Fit::LeftOut)
            .map_err(in_file)?
        {
            if creates || has_value(now, document, list.as_ref().unwrap_or(address)).map_err(in_file)? {
                found.push(document);
            }
        }
        Ok(found)
    }

    /// The documents of one of several files that a path without a star means.
    fn documents(&self, now: &Tree, work: &Work, seen: &mut Seen) -> Result<Targets> {
        let Wanted::Path { address, .. } = work.wanted() else {
            return Ok(Targets::default());
        };
        let choice = &self.request.choice;
        let conditions = choice.conditions();
        let in_file = |problem: Problem| Failure::from(problem).in_file(self.source.shown_name());
        // a new item has no value yet, so its list is looked for
        let list = address.list_of_new_item();
        let looked_for = list.as_ref().unwrap_or(address);
        let creates = self.request.options.creates_path;
        let has = |document| has_value(now, document, looked_for).map_err(in_file);
        let mut targets = Targets::default();
        for document in conditions.documents(self.tree, address, Fit::Yes).map_err(in_file)? {
            let is_there = has(document)?;
            match now.locate(document, address) {
                Ok(path) if is_there || creates && choice.has_conditions() => targets.found.push((document, path)),
                _ if choice.has_conditions() => targets.lacking.push((document, Path::default())),
                _ => {}
            }
        }
        seen.left_out = self.documents_left_out(now, work, address)?.len();
        seen.lacking = targets.lacking.len();
        if targets.found.len() > 1 && !choice.has_conditions() && !choice.has_all() {
            return Err(several_documents(targets.found.len(), work).in_file(self.source.shown_name()));
        }
        Ok(targets)
    }
}

/// The failure if a path with a star leads only to values that are not sorted.
fn nothing_to_sort(work: &Work, count: usize) -> Failure {
    let path = work.wanted().address().map(ToString::to_string).unwrap_or_default();
    let failure = Failure::new(format!(
        "{} at {path}, but no map that can be sorted",
        plural(count, "value")
    ));
    if work.wanted().address().is_some_and(Address::is_only_for_existing) {
        failure.tip("--by or --values also sorts lists")
    } else {
        failure
    }
}

fn typed_line(wanted: &Wanted) -> String {
    match wanted {
        Wanted::Line { line, .. } => line.to_string(),
        Wanted::Path { .. } => String::new(),
    }
}

fn old_value(tree: &Tree, document: usize, path: &Path) -> Option<(String, String)> {
    let found = tree.find(document, path).ok()?;
    Some((line_in_list(tree, &found), text_of(tree, document, path)))
}

/// The place of a new item is only known after it is there.
fn new_path(after: &Tree, document: usize, path: &Path) -> Path {
    let Some((list, Step::NewItem)) = path.split_last() else {
        return path.clone();
    };
    let found = after.find(document, &list).and_then(|found| after.resolve(found.value));
    let count = found.map(|list| after.children(list).count()).unwrap_or_default();
    list.join(Step::Index(count.saturating_sub(1)))
}

fn text_of(tree: &Tree, document: usize, path: &Path) -> String {
    tree.get(document, path).map(|shown| shown.text).unwrap_or_default()
}

/// True if a value is written as before, with the comment behind it.
fn is_same(before: &Tree, after: &Tree, document: usize, path: &Path) -> bool {
    let written = |tree: &Tree| {
        let found = tree.find(document, path).ok()?;
        let value = tree.node(found.value);
        let start = found.key.map_or(value.outer_start, |key| tree.node(key).outer_start);
        let end = value.span.end as usize;
        let text = tree.text().get(start as usize..end)?.to_string();
        Some((text, comment_behind(tree, end).map(str::to_string)))
    };
    written(before).is_some_and(|text| written(after) == Some(text))
}

/// The comment on the rest of this line.
fn comment_behind<'text>(tree: &Tree<'text>, at: usize) -> Option<&'text str> {
    let first = tree.tokens().partition_point(|token| (token.span.start as usize) < at);
    let line = tree.tokens().get(first..)?.iter();
    let mut line = line.take_while(|token| token.kind != TokenKind::Break);
    let comment = line.find(|token| token.kind == TokenKind::Comment)?;
    tree.text().get(comment.span.range())
}

/// The one of these places that a message names, or whose first steps it names.
fn named_place(places: &[(usize, Path)], document: usize, message: &str) -> (usize, Path) {
    let named = |path: &Path| {
        let mut here = Some(path.clone());
        while let Some(path) = here.filter(|path| !path.is_empty()) {
            if [":", " "].iter().any(|end| message.contains(&format!("{path}{end}"))) {
                return path.steps().len();
            }
            here = path.split_last().map(|(around, _)| around);
        }
        0
    };
    let in_document = places.iter().filter(|(number, _)| *number == document);
    let found = in_document.max_by_key(|(_, path)| named(path));
    found.cloned().unwrap_or((document, Path::default()))
}

fn not_among(documents: Vec<usize>, found: &[(usize, Path)]) -> Vec<(usize, Path)> {
    let found: HashSet<usize> = found.iter().map(|(document, _)| *document).collect();
    let others = documents.into_iter().filter(|number| !found.contains(number));
    others.map(|number| (number, Path::default())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_other_ones_of_many_documents_are_found_quickly() {
        let start = std::time::Instant::now();
        let found: Vec<_> = (0..120_000)
            .step_by(2)
            .map(|number| (number, Path::default()))
            .collect();
        let others = not_among((0..120_000).collect(), &found);
        assert!(others.len() == 60_000 && others.iter().all(|(number, _)| number % 2 == 1));
        let seconds = start.elapsed().as_secs_f32();
        assert!(seconds < 5.0, "{seconds} seconds");
    }
}
