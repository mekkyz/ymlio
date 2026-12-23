//! The changes of one file, alone or as one of several.

use super::changes::{
    After, ChangedValue, Changing, Deleted, Form, Request, Work, already_there, check_value, close_key, leave_out,
    say_typed_break, there_is,
};
use super::image_tag::{self, NewTag};
use super::json_values::without_pointer;
use super::library::{as_written, written};
use super::questions::entries;
use super::targets::{Seen, Targets, several_documents};
use crate::command_line::{Call, example, shell_word};
use crate::conditions::{Condition, EmptyKeys, Fit};
use crate::failure::{Failure, Result};
use crate::input::{STANDARD_INPUT, shown_name};
use crate::output::{plural, say_note};
use crate::places::{Choice, Named, Wanted, has_value, line_in_list};
use crate::spelling::{Spelling, Word};
use confq_core::program::PROGRAM;
use confq_core::{
    Action, Address, Change, Editor, Kind, NodeId, Note, Path, Position, Problem, ReadAs, SetOptions, SortOptions,
    Step, Style, Tree, with_same_sign,
};
use std::collections::HashSet;

pub(super) struct FileChange {
    pub(super) place: String,
    /// The whole file.
    pub(super) before: String,
    /// See [`Source::yaml_end`](crate::input::Source).
    pub(super) yaml_end: Option<usize>,
    pub(super) after: After,
    pub(super) values: Vec<ChangedValue>,
    /// For a `.env` file, and for a value from `--stdin`.
    pub(super) hides_values: bool,
}

impl FileChange {
    /// The old and the new text, for a Markdown file without the page below.
    pub(super) fn yaml(&self) -> (&str, &str) {
        let below = self.yaml_end.map_or(0, |end| self.before.len() - end);
        let [before, after] = [&self.before, &self.after.text].map(|text| {
            let end = text.len().saturating_sub(below);
            text.get(..end).unwrap_or(text)
        });
        (before, after)
    }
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
    /// Markdown files that are left out.
    pub(super) without_yaml: Vec<String>,
    /// The command with a value for `--where` that one of the files has.
    pub(super) similar: Option<String>,
    /// True if a file has the keys of all `--where`, which counts if nothing fits.
    pub(super) has_other_value: bool,
    /// One for each path.
    pub(super) seen: Vec<Seen>,
    /// About the only file, if nothing changes in it.
    pub(super) notes: Vec<Note>,
    pub(super) empty: EmptyKeys,
    /// For `set --tag`.
    images: Images,
    /// One for each path, `None` without a star.
    paths: Vec<Option<Spelling>>,
    conditions: Vec<Spelling>,
}

/// An image that several places have through an alias counts once.
#[derive(Default)]
struct Images {
    has_fitting: bool,
    lost_digests: usize,
    with_variables: usize,
    tags_beside: usize,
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

    /// The paths and the conditions of the call.
    fn words<'count>(&'count self, request: &'count Request) -> Vec<Word<'count>> {
        let paths = request.steps.iter().filter_map(|work| match work.wanted() {
            Wanted::Path { typed, address } => Some((typed.as_str(), address, "")),
            Wanted::Line { .. } => None,
        });
        paths.chain(self.conditions.iter().map(Spelling::word)).collect()
    }

    /// The command with the closest key in the first `--where` with a key that is nowhere.
    pub(super) fn close_condition(&self, call: &Call, request: &Request) -> Option<String> {
        let words = self.words(request);
        self.conditions
            .iter()
            .find_map(|spelling| spelling.close_where(call, &words))
    }

    /// The failure if a key of a condition or a path is most likely a mistake.
    pub(super) fn mistake(&self, call: &Call, request: &Request) -> Option<Failure> {
        let idle = |spelling: &Spelling| {
            let (message, tip) = spelling.idle(call)?;
            let tip = Some(tip).filter(|tip| !tip.is_empty());
            Some(Failure::new(message).tip(tip.unwrap_or_else(|| TAKE_AWAY.into())))
        };
        let words = self.words(request);
        let paths: Vec<&Address> = request
            .steps
            .iter()
            .filter_map(|work| work.wanted().address())
            .collect();
        let of_condition = |(spelling, condition): (&Spelling, &Condition)| {
            let mistake = spelling.mistake(call, &words, &paths);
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
            let failure = spelling.mistake(call, &words, &paths)?;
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

    /// Stops if `set --tag` finds no image, and says what is special about the others.
    pub(super) fn check_images(&self, call: &Call, request: &Request, place: &str) -> Result<()> {
        let [Work::Tag { wanted, tag }] = request.steps.as_slice() else {
            return Ok(());
        };
        let place = shown_name(place);
        let images = &self.images;
        let count = images.with_variables;
        if count > 0 {
            let what = plural(count, "image");
            let stay = if count == 1 { "it is" } else { "they are" };
            say_note(format!("{place}: {what} with the tag in a variable, left as {stay}"));
        }
        if images.tags_beside > 0 {
            let what = plural(images.tags_beside, "image");
            let tag = if images.tags_beside == 1 { "its tag" } else { "the tag" };
            say_note(format!(
                "{place}: {what} not changed, because {tag} is in the key beside it"
            ));
        }
        let is_left_out = |seen: &Seen| !seen.has_target && seen.left_out > 0;
        if !images.has_fitting && !self.seen.iter().any(is_left_out) {
            let none_at = |typed: &str| Failure::new(format!("no image at {typed} has the name {}", tag.name()));
            let failure = match wanted {
                Wanted::Path { typed, .. } => none_at(typed).in_file(place),
                // it names the file already
                Wanted::Line { typed, .. } => none_at(typed),
            };
            return Err(failure.tip(lists_values(call, &request.choice, wanted).unwrap_or_default()));
        }
        if images.lost_digests > 0 {
            let what = plural(images.lost_digests, "digest");
            say_note(format!(
                "{place}: {what} (@sha256:…) removed, because the new tag has another one"
            ));
        }
        Ok(())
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
            let similar = self.close_condition(call, request).or_else(|| self.similar.clone());
            let similar = (similar.unwrap_or_default(), self.has_other_value);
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
            } else if !failures.contains(&failure) {
                failures.push(failure);
            }
        }
        if failures.is_empty() {
            // a path without a star brings the tip with its own failure
            let has_all_stars = self.paths.iter().all(Option::is_some);
            let tip = self
                .close_condition(call, request)
                .filter(|_| has_all_stars && !gone.is_empty());
            gone.extend(tip.map(|tip| match place.1 {
                None => format!("{}: {tip}", shown_name(place.0)),
                Some(_) => tip,
            }));
            let mut seen = HashSet::new();
            gone.iter().filter(|line| seen.insert(*line)).for_each(say_note);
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
            }
            | Work::Tag {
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
        let command = call.corrected_words(&words)?;
        Some(example(format!("if that is right: {command}")))
    };
    Some(failure.tip(same().unwrap_or_else(|| TAKE_AWAY.into())).tip(deeper))
}

/// Cargo takes only texts in the `[env]` of its own settings. Other programs also take `true` in a table with this name.
fn is_variable_of_cargo(file: &str, path: &Path) -> bool {
    let keys: Option<Vec<&str>> = path.steps().iter().map(Step::as_key).collect();
    let is_variable = matches!(keys.as_deref(), Some(["env", _] | ["env", _, "value"]));
    is_variable && std::path::absolute(file).is_ok_and(|place| place.ends_with(".cargo/config.toml"))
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
        count.has_other_value |= conditions.has_other_value(self.tree);
        let mut editor = Editor::new(self.tree).map_err(in_file)?;
        let mut values = Vec::new();
        let (mut is_meant, mut deleted) = (false, Deleted::default());
        let mut sorted = Vec::new();
        for (number, work) in self.request.steps.iter().enumerate() {
            let is_set = work.is_set();
            // an earlier step may have added the place of this one, but paths to delete belong to the old text
            let text = editor.text().to_string();
            let again = (number > 0 && is_set).then(|| self.tree.read_again(&text));
            let mut seen = Seen::default();
            let found = self.find(number, work, again.as_ref(), &editor, &mut seen, count)?;
            is_meant |= seen.has_target || seen.lacking > 0;
            if let Work::Tag { tag, .. } = work {
                values.extend(self.set_tag(tag, work, found, &mut editor, count)?);
                continue;
            }
            if is_set {
                deleted.check_new(self.source.shown_name(), &found)?;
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
            let choice = &self.request.choice;
            let explain = |problem| choice.explain(self.call, self.source, self.tree, work.wanted(), problem);
            for (document, path) in found {
                let (line, old) = old_value(self.tree, document, &path).unzip();
                if deleted
                    .add(self.tree, document, path.clone(), work.wanted())
                    .map_err(explain)?
                {
                    values.push(ChangedValue {
                        document,
                        line: line.unwrap_or_else(|| typed_line(work.wanted())),
                        line_after: None,
                        place: path.clone(),
                        path,
                        // one of two equal keys has no path
                        old: Some(old.unwrap_or_default()),
                        new: None,
                        name: None,
                        to: None,
                    });
                }
            }
        }
        editor.keep_aliases();
        count.other_files += usize::from(!is_meant);
        self.sort(&sorted, &mut editor)?;
        if values.is_empty() && editor.text() == self.tree.text() {
            if !self.is_one_of_several {
                count.notes = editor.finish().map_err(in_file)?.notes;
            }
            return Ok(None);
        }
        let is_at_once = self.request.has_star() || self.tree.is_toml();
        deleted.delete(&mut editor, is_at_once).map_err(in_file)?;
        let mut after = editor.finish().map_err(in_file)?;
        values.extend(self.new_orders(&after.changes));
        let written = self.tree.read_again(&after.text);
        // a place such as `users[+].name` is not found again
        let has_place = |path: &Path| !path.steps().contains(&Step::NewItem);
        for value in values.iter_mut().filter(|value| !value.is_removed()) {
            let place = value.to.as_ref().unwrap_or(&value.path);
            if !has_place(place) {
                continue;
            }
            // a later step can have replaced all of the map around it
            let around = |path: &Path| path.split_last().map(|(around, _)| around);
            let mut ways = std::iter::successors(Some(place.clone()), around);
            let found = ways.find_map(|path| written.find(value.document, &path).ok());
            value.line_after = found.map(|found| line_in_list(&written, &found));
        }
        // the list of all values shows the new ones
        let is_other = |note: &Note| !note.names_new_key();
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
        notes.extend(deleted.still_there(self.tree, &after.text));
        notes.extend(self.packages_twice(&written, &after.changes));
        after.notes = notes;
        Ok(Some(FileChange {
            place: self.source.shown_name().to_string(),
            before: self.source.text.clone(),
            yaml_end: self.source.yaml_end,
            after: After::new(self.source, self.tree, after)?,
            values,
            hides_values: self.hides_values(),
        }))
    }

    /// The maps and lists with another order, from the top of the file to its end.
    fn new_orders(&self, changes: &[Change]) -> Vec<ChangedValue> {
        let sorted = changes.iter().filter(|change| change.action == Action::Sort);
        let mut found: Vec<_> = sorted
            .filter_map(|change| Some((change, self.tree.find(change.document, &change.path).ok()?)))
            .collect();
        found.sort_by_key(|(_, found)| self.tree.node(found.value).span.start);
        let value = |(change, found): (&Change, confq_core::Found)| ChangedValue {
            document: change.document,
            line: line_in_list(self.tree, &found),
            line_after: None,
            path: change.path.clone(),
            place: change.path.clone(),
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
        // a renamed key can be inside of another one
        let names: HashSet<_> = found.iter().collect();
        let renamed = |(document, path): &(usize, Path)| {
            let steps = path.steps().iter().enumerate().map(|(index, step)| {
                let start: Path = path.steps().iter().take(index + 1).cloned().collect();
                match names.contains(&(*document, start)) {
                    true => Step::Key(name.to_string()),
                    false => step.clone(),
                }
            });
            steps.collect()
        };
        let value = |place: &(usize, Path)| ChangedValue {
            document: place.0,
            line: line(place),
            line_after: None,
            path: place.1.clone(),
            place: place.1.clone(),
            old: None,
            new: None,
            name: Some(name.to_string()),
            to: Some(renamed(place)),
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
        // a and /a are the same place
        let is_moved = |((document, path), new): &(&(usize, Path), Path)| {
            let [old, new] = [path, new].map(|path| without_pointer(self.tree, *document, path));
            old != new
        };
        let changed = found.iter().zip(new).filter(is_moved);
        let value = |((document, path), new): (&(usize, Path), Path)| ChangedValue {
            document: *document,
            line: old_value(self.tree, *document, path).unzip().0.unwrap_or_default(),
            line_after: None,
            path: path.clone(),
            place: path.clone(),
            old: None,
            new: None,
            name: None,
            to: Some(new),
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

    /// Gives a new tag to the images that fit, each with its own name.
    fn set_tag(
        &self,
        tag: &NewTag,
        work: &Work,
        places: Vec<(usize, Path)>,
        editor: &mut Editor,
        count: &mut Count,
    ) -> Result<Vec<ChangedValue>> {
        let (mut known, mut new) = (HashSet::new(), Vec::new());
        for (document, path) in places {
            let found = self.tree.find(document, &path);
            let found = found.map_err(|problem| self.nothing_there(work, (document, &path), problem))?;
            let Ok(value) = self.tree.resolve(found.value) else {
                continue;
            };
            if self.tree.node(value).kind != Kind::Scalar || self.tree.type_name(value) != "str" {
                continue;
            }
            let is_first = usize::from(known.insert(value));
            match tag.fit(&self.tree.value(value)) {
                image_tag::Fit::No => continue,
                image_tag::Fit::HasVariable { fits } => {
                    count.images.with_variables += is_first;
                    count.images.has_fitting |= fits;
                    continue;
                }
                image_tag::Fit::Same => count.same += 1,
                image_tag::Fit::Yes { .. } if self.has_tag_beside(document, &path, value) => {
                    count.images.tags_beside += is_first;
                }
                image_tag::Fit::Yes { image, loses_digest } => {
                    if self.tree.is_template() {
                        // the template decides about a value with an action
                        let shown = self.tree.get(document, &path);
                        shown.map_err(|problem| Failure::from(problem).in_file(self.source.shown_name()))?;
                    }
                    count.images.lost_digests += if loses_digest { is_first } else { 0 };
                    new.push(((document, path), image));
                }
            }
            count.images.has_fitting = true;
        }
        // an image is a text, also if it looks like a number
        let options = SetOptions {
            read_as: ReadAs::Text,
            creates_path: false,
        };
        let places: Vec<(usize, Path)> = new.iter().map(|(place, _)| place.clone()).collect();
        let result = editor.set_each_in_documents(new, options).map(drop);
        result.map_err(|place| self.cannot_set(self.tree, work, &places, place))?;
        Ok(changed_values(self.tree, places, editor, count))
    }

    /// True for a name without a tag that has the key `tag` beside it, as in the values of Helm. A second one would be wrong.
    fn has_tag_beside(&self, document: usize, path: &Path, value: NodeId) -> bool {
        let beside = path.split_last().map(|(map, _)| map.join(Step::Key("tag".into())));
        let is_there = beside.is_some_and(|beside| self.tree.find(document, &beside).is_ok());
        is_there && !image_tag::has_tag(&self.tree.value(value))
    }

    /// The same as for a value that is not there without `--tag`, but nothing adds it.
    fn nothing_there(&self, work: &Work, place: (usize, &Path), problem: Problem) -> Failure {
        let (wanted, options) = (work.wanted(), self.request.options);
        match check_value(self.call, self.source, self.tree, place, wanted, "", options) {
            Err(mistake) => mistake,
            Ok(()) => {
                let choice = &self.request.choice;
                choice.explain(self.call, self.source, self.tree, wanted, problem)
            }
        }
    }

    /// How to read a value for these places. Every single one is a text where Cargo takes no other.
    pub(super) fn options_for(&self, places: &[(usize, Path)], value: &str) -> SetOptions {
        let mut options = self.request.options;
        let is_open = value.starts_with(['{', '[', '"', '\'']);
        let is_variable = |(_, path): &(usize, Path)| is_variable_of_cargo(&self.source.name, path);
        if options.read_as == ReadAs::LikeBefore && !is_open && places.iter().all(is_variable) {
            options.read_as = ReadAs::Text;
        }
        options
    }

    /// The value as this file writes it. A program often sends `"8080"` where the file has a number, and then it stays one.
    fn typed(&self, now: &Tree, places: &[(usize, Path)], value: &str, form: Form) -> Result<(String, SetOptions)> {
        let options = self.options_for(places, value);
        let read_as = |read_as| SetOptions { read_as, ..options };
        let in_file = |problem: Problem| Failure::from(problem).in_file(self.source.shown_name());
        let is_json = form == Form::Json;
        if let Some(settings) = now.settings().filter(|_| is_json) {
            let is_single = !value.starts_with(['{', '[']) && value != "null";
            let message = format!("{} holds only single texts", settings.language());
            let failure = || Failure::new(message).in_file(self.source.shown_name());
            return is_single
                .then(|| (value.to_string(), read_as(ReadAs::Text)))
                .ok_or_else(failure);
        }
        let is_other = |(document, path): &(usize, Path)| {
            let old = now.find(*document, path).and_then(|found| now.resolve(found.value));
            old.is_ok_and(|old| !matches!(&*now.type_name(old), "str" | "null"))
        };
        Ok(match form {
            Form::Json => {
                let path = places.first().map(|(_, path)| path.to_string()).unwrap_or_default();
                (written(now, &path, value).map_err(in_file)?, read_as(ReadAs::Yaml))
            }
            Form::Text if !places.iter().any(is_other) => {
                let (value, way) = as_written(now, value).map_err(in_file)?;
                (value, read_as(way))
            }
            Form::Asked | Form::Text => (value.to_string(), options),
        })
    }

    /// The value for each place. One version for many packages leaves the sign in front of each, such as `=`.
    fn values_with_signs(
        &self,
        work: &Work,
        now: &Tree,
        places: &[(usize, Path)],
        value: &str,
        options: SetOptions,
    ) -> Vec<((usize, Path), String)> {
        let is_for_many = now.is_toml() && work.has_star() && options.read_as == ReadAs::LikeBefore;
        let with_sign = |(document, path): &(usize, Path)| {
            let old = now.find(*document, path).ok()?.value;
            with_same_sign(path, &now.value(old), value)
        };
        let mut signs = Vec::new();
        let values = places.iter().map(|place| {
            let version = is_for_many.then_some(place).and_then(with_sign);
            signs.extend(version.as_ref().map(|_| &place.1));
            (place.clone(), version.unwrap_or_else(|| value.to_string()))
        });
        let values = values.collect();
        if let [first, ..] = signs.as_slice() {
            let (file, count) = (self.source.shown_name(), plural(signs.len(), "version"));
            let verb = if signs.len() == 1 { "keeps" } else { "keep" };
            say_note(format!("{file}: {count} {verb} the sign in front, as at {first}"));
        }
        values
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
        let Work::Set { wanted, value, form } = work else {
            return Ok(Vec::new());
        };
        let (value, options) = self.typed(now, &places, value, *form)?;
        let value = &value;
        for (document, path) in &places {
            // whether a key of an entry is a mistake was already checked for all entries together
            if !work.has_star() || now.find(*document, path).is_ok() {
                check_value(self.call, self.source, now, (*document, path), wanted, value, options)?;
            }
            self.check_secret(now, *document, path)?;
        }
        say_typed_break(self.source, now, &places, value, options);
        let values = self.values_with_signs(work, now, &places, value, options);
        let result = editor.set_each_in_documents(values, options).map(drop);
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
        Ok(changed_values(now, places, editor, count))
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

/// Lists what changed in these places, and counts the others.
fn changed_values(now: &Tree, places: Vec<(usize, Path)>, editor: &Editor, count: &mut Count) -> Vec<ChangedValue> {
    let after = now.read_again(editor.text());
    if after.text() == now.text() {
        count.same += places.len();
        return Vec::new();
    }
    let mut values = Vec::new();
    for (document, path) in places {
        if is_same((now, &path), (&after, &path), document) {
            count.same += 1;
            continue;
        }
        let (line, old) = old_value(now, document, &path).unzip();
        let place = place_of_new_item(&after, document, &path);
        let path = new_path(&after, document, &path);
        let added = || after.find(document, &path).map(|found| line_in_list(&after, &found));
        values.push(ChangedValue {
            document,
            // a place such as `users[+].name` is not found again
            line: line.or_else(|| added().ok()).unwrap_or_else(|| "1".into()),
            line_after: None,
            old,
            new: Some(text_of(&after, document, &path)),
            path,
            place,
            name: None,
            to: None,
        });
    }
    values
}

/// The command that lists what is at this place.
fn lists_values(call: &Call, choice: &Choice, wanted: &Wanted) -> Option<String> {
    let file = call.file().filter(|file| Named::read(file).file != STANDARD_INPUT)?;
    let mut command = format!("{PROGRAM} paths {}", shell_word(&file));
    if let Wanted::Path { address, .. } = wanted {
        command = format!("{command} {}", choice.as_words(address));
    }
    Some(format!("{command} lists what is there"))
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

/// The same with the number of every new item, also in front of a key and for the `-` of a JSON Pointer.
fn place_of_new_item(after: &Tree, document: usize, path: &Path) -> Path {
    let is_new = |step: &Step| step.as_position() == Some(Position::End);
    if !path.steps().iter().any(is_new) {
        return path.clone();
    }
    let mut place = Path::default();
    for step in path.steps() {
        let around = after
            .find(document, &place)
            .and_then(|found| after.resolve(found.value));
        let list = around.ok().filter(|around| after.node(*around).kind == Kind::List);
        place = place.join(match list.filter(|_| is_new(step)) {
            Some(list) => Step::Index(after.children(list).count().saturating_sub(1)),
            None => step.clone(),
        });
    }
    place
}

fn text_of(tree: &Tree, document: usize, path: &Path) -> String {
    tree.get(document, path).map(|shown| shown.text).unwrap_or_default()
}

/// True if a value is written as before, with the comment behind it.
pub(super) fn is_same((before, old): (&Tree, &Path), (after, new): (&Tree, &Path), document: usize) -> bool {
    let written = |tree: &Tree, path: &Path| {
        let found = tree.find(document, path).ok()?;
        let value = tree.node(found.value);
        if tree.is_toml() && value.is_collection() && value.style == Style::Block {
            // the lines of a table can stand apart
            return Some((text_of(tree, document, path), None));
        }
        let start = found.key.map_or(value.outer_start, |key| tree.node(key).outer_start);
        let end = value.span.end as usize;
        let text = tree.text().get(start as usize..end)?.to_string();
        Some((text, tree.comment_behind(end).map(str::to_string)))
    };
    written(before, old).is_some_and(|text| written(after, new) == Some(text))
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
