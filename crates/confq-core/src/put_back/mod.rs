//! Puts the files of a split back into the text that they came from.

pub(crate) mod document;
pub(crate) mod json;
mod part;
#[cfg(test)]
mod tests;

use crate::change::{Action, Change, Changed};
use crate::combine::{File, raw_value};
use crate::delete::{self, comments_of};
use crate::editor::{NewEntry, adapted_breaks, insert};
use crate::entries::{Entry, Places};
use crate::expected::{Checked, Expected, Item, without_margins};
use crate::json_comments;
use crate::names::{PartFormat, clean, compare_names, folder_of, safe_in_name};
use crate::path::{Path, Step};
use crate::plan::{Origin, Plan, PlannedFile};
use crate::problem::{Advice, Note, Problem, Result};
use crate::proof::{Proof, same_value};
use crate::put::no_way;
use crate::split::{Planned, SplitBy, SplitOptions, filled_documents, plan};
use crate::template;
use crate::text::{MOST_SHOWN, Place, listed, shown_name};
use crate::tree::{NodeId, Tree};
use crate::write::parse_plain;
use document::{add_document, end_of_removal, remove_document};
use part::{AllPut, changed_part, check_aliases_around, check_lost_anchors, empty_document, normal_part, put_all};
use std::collections::{BTreeMap, HashMap, HashSet};

/// How the text was split, and how to treat missing files.
#[derive(Clone, Copy, Debug, Default)]
pub struct PutBackOptions<'o> {
    /// The options of the split.
    pub split: SplitOptions<'o>,
    /// Deletes entries whose file or folder is missing. Otherwise that is an error.
    pub deletes_missing: bool,
    /// Existing folders, only needed for keys that are empty folders.
    pub folders: &'o [String],
}

/// What happened to an entry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PartAction {
    /// It has the content of its file now.
    Replaced,
    /// It was added for a new file.
    Added,
    /// It was deleted because its file is missing.
    Removed,
}

/// A changed entry.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PartChange {
    /// The file name, or the folder name with a trailing `/`.
    pub name: String,
    /// What happened to it.
    pub action: PartAction,
    /// The document, counted from 0.
    pub document: usize,
    /// Empty for a whole document.
    pub path: Path,
    /// Where the entry was, `None` for a new one.
    pub place: Option<Place>,
}

/// The result of [`Tree::put_back`].
#[derive(Clone, PartialEq, Debug)]
pub struct PutBack {
    /// The whole text with its proof.
    pub changed: Changed,
    /// The changed entries in the order of the changes.
    pub parts: Vec<PartChange>,
}

impl Plan {
    /// True if a new file can become a part. Files that are not YAML only count if the text has some already,
    /// and next to `.json` parts they never do.
    pub fn takes(&self, file: &File) -> bool {
        match self.origins().format {
            PartFormat::Yaml => !file.is_text || self.origins().has_texts,
            PartFormat::Json => PartFormat::Json.is_name(&file.name),
        }
    }
}

impl Tree<'_> {
    /// Puts split files back. Use the options of the split. Unchanged text stays the same, new files go to the end.
    pub fn put_back(&self, files: &[File], options: &PutBackOptions) -> Result<PutBack> {
        let places = Places::new(self);
        let planned = plan(&places, &options.split)?;
        let mut given = BTreeMap::new();
        for file in files {
            let name = clean(&file.name);
            if given.insert(name.clone(), file).is_some() {
                return Err(Problem::new("same-file", format!("the file {name} appears twice"), ""));
            }
        }
        let mut work = Work {
            source: self,
            options,
            plan: &planned.plan,
            given,
            text: self.text().to_string(),
            checked: Checked::default(),
            parts: Vec::new(),
            changes: Vec::new(),
            notes: Vec::new(),
            closed: HashSet::new(),
        };
        match options.split.format {
            PartFormat::Yaml => {
                work.replace_parts(&places, &planned)?;
                work.remove_parts(&places)?;
                work.add_parts()?;
            }
            PartFormat::Json => work.put_json_parts(&places)?,
        }
        work.check_names()?;
        if work.parts.is_empty() {
            work.checked = Expected::like(&places).check(self)?;
        }
        json_comments::check(self, &work.text, &work.changes)?;
        let proof = Proof::of(work.checked, &[self], &work.read(&work.text))?;
        let mut notes = work.notes;
        notes.extend(proof.note());
        let changed = Changed {
            text: work.text,
            changes: work.changes,
            notes,
            proof,
        };
        Ok(PutBack {
            changed,
            parts: work.parts,
        })
    }
}

struct Work<'w> {
    source: &'w Tree<'w>,
    options: &'w PutBackOptions<'w>,
    plan: &'w Plan,
    given: BTreeMap<String, &'w File>,
    text: String,
    checked: Checked,
    parts: Vec<PartChange>,
    changes: Vec<Change>,
    notes: Vec<Note>,
    /// Changed documents whose part ends with a `...` of its own.
    closed: HashSet<usize>,
}

impl<'w> Work<'w> {
    /// Reads the text again after a change, or a part of it.
    fn read<'text>(&self, text: &'text str) -> Tree<'text> {
        match self.options.split.format {
            PartFormat::Yaml => parse_plain(text),
            PartFormat::Json => self.source.read_part(text),
        }
    }

    fn replace_parts(&mut self, places: &Places, planned: &Planned) -> Result<()> {
        let mut changed = Vec::new();
        for (index, (file, cut)) in planned.plan.files().iter().zip(&planned.cuts).enumerate() {
            let Some(given) = self.given.get(&file.name).filter(|given| given.text != file.part.text) else {
                continue;
            };
            let part = changed_part(places, index, file, cut.as_ref(), &given.text)
                .map_err(|problem| problem.during(&given.name))?;
            changed.extend(part);
        }
        if changed.is_empty() {
            return Ok(());
        }
        check_aliases_around(places, &changed)?;
        check_lost_anchors(places, &changed)?;
        let AllPut {
            text,
            checked,
            edits: chosen,
            is_exact,
        } = put_all(places, &changed, &self.options.split)?;
        for (part, edits) in changed.iter().zip(&chosen) {
            let has_effect = edits
                .iter()
                .any(|edit| places.text.get(edit.span.range()) != Some(&edit.text));
            if !has_effect {
                continue;
            }
            let source = &part.file.part;
            if part.is_whole_document {
                self.closed.insert(source.document);
            }
            self.parts.push(PartChange {
                name: part.file.name.clone(),
                action: PartAction::Replaced,
                document: source.document,
                path: source.path.clone(),
                place: Some(source.place),
            });
            self.changes.push(Change {
                document: source.document,
                path: source.path.clone(),
                action: Action::Replace(part.wanted.clone()),
            });
        }
        self.notes.extend(followers(places, &planned.plan, &text));
        self.text = text;
        self.checked += checked;
        if is_exact { Ok(()) } else { self.polish(None) }
    }

    /// Adjusts the layout so that a second run finds nothing to do. `added` is the file of a new last document.
    fn polish(&mut self, added: Option<&File>) -> Result<()> {
        let tree = parse_plain(&self.text);
        let places = Places::new(&tree);
        let Ok(planned) = plan(&places, &self.options.split) else {
            return Ok(());
        };
        let mut changed = Vec::new();
        let replaced: HashSet<&str> = self.parts.iter().map(|part| part.name.as_str()).collect();
        for (index, (file, cut)) in planned.plan.files().iter().zip(&planned.cuts).enumerate() {
            let is_replaced = replaced.contains(file.name.as_str());
            let given = match added {
                Some(_) => added.filter(|_| index + 1 == planned.cuts.len()),
                None => self.given.get(&file.name).copied().filter(|_| is_replaced),
            };
            let Some(given) = given else { continue };
            let part = changed_part(&places, index, file, cut.as_ref(), &given.text)
                .ok()
                .flatten();
            changed.extend(part.filter(|part| part.is_layout_only));
        }
        if changed.is_empty() {
            return Ok(());
        }
        if let Ok(AllPut { text, checked, .. }) = put_all(&places, &changed, &self.options.split) {
            self.checked += checked;
            self.text = text;
        }
        Ok(())
    }

    fn remove_parts(&mut self, before: &Places) -> Result<()> {
        let gone = |file: &&PlannedFile| !self.given.contains_key(&file.name);
        let mut missing: Vec<_> = self.plan.files().iter().filter(gone).map(removed_file).collect();
        missing.extend(self.missing_folders(self.plan, before));
        if missing.is_empty() {
            return Ok(());
        }
        let has_none = missing.len() == self.plan.files().len() + self.plan.folders().len();
        if has_none || !self.options.deletes_missing {
            return Err(missing_parts(&missing, has_none));
        }
        self.note_lost_comments(before, &missing);
        self.remove_entries(missing)?;
        // a folder whose last file is gone
        while !self.plan.origins().is_by_document && self.options.split.format == PartFormat::Yaml {
            let tree = parse_plain(&self.text);
            let places = Places::new(&tree);
            let Ok(planned) = plan(&places, &self.options.split) else {
                return Ok(());
            };
            let empty = self.missing_folders(&planned.plan, before);
            if empty.is_empty() {
                return Ok(());
            }
            self.note_lost_comments(before, &empty);
            self.remove_entries(empty)?;
        }
        Ok(())
    }

    fn missing_folders(&self, plan: &Plan, before: &Places) -> Vec<PartChange> {
        let is_there = |folder: &String| {
            let start = format!("{folder}/");
            let has_folder = || {
                self.options
                    .folders
                    .iter()
                    .any(|name| (clean(name) + "/").starts_with(&start))
            };
            let files = self.given.range(start.clone()..);
            let mut files = files.take_while(|(name, _)| name.starts_with(&start));
            files.any(|(_, file)| self.plan.takes(file)) || has_folder()
        };
        let missing = plan.folders().iter().filter(|folder| !is_there(folder));
        let origins = &plan.origins().folders;
        missing
            .filter_map(|folder| origins.get(folder).map(|origin| (folder, origin)))
            .map(|(folder, origin)| {
                let found = before.tree.find(origin.document, &origin.path).ok();
                let key = found.and_then(|found| found.key);
                PartChange {
                    name: format!("{folder}/"),
                    action: PartAction::Removed,
                    document: origin.document,
                    path: origin.path.clone(),
                    place: key.map(|key| before.tree.place_of(key)),
                }
            })
            .collect()
    }

    /// Names the comments that go too, with their lines in the old text.
    fn note_lost_comments(&mut self, before: &Places, missing: &[PartChange]) {
        for change in missing {
            if change.path.is_empty() {
                let region = before.region(change.document).span;
                let end = if self.is_closed_above(change.document) {
                    region.end as usize
                } else {
                    end_of_removal(before, change.document)
                };
                let gone = before.comments_between(region.start as usize, end);
                let note = delete::note_around(before, change.document, gone, &change.name);
                self.notes.extend(note);
                continue;
            }
            let found = before.tree.find(change.document, &change.path).ok();
            let Some(entry) = found.and_then(|found| before.entry_of(found.value)) else {
                continue;
            };
            self.notes.extend(delete::note_between(before, &entry, &change.name));
            self.notes.extend(delete::note_below(before, &entry, &change.path));
        }
    }

    /// Works backwards, so that indexes of items and documents stay valid.
    fn remove_entries(&mut self, missing: Vec<PartChange>) -> Result<()> {
        for change in missing.iter().rev() {
            let text = self.text.clone();
            let tree = self.read(&text);
            let places = Places::new(&tree);
            let removed = if change.path.is_empty() {
                remove_document(&places, change.document, self.is_closed_above(change.document))
            } else {
                let found = template::target(&places, change.document, &change.path);
                found.and_then(|found| {
                    let entry = places.entry_of(found.value).ok_or_else(no_way)?;
                    self.check_comments_of(&places, &entry, &change.name)?;
                    delete::remove(
                        &places,
                        &entry,
                        comments_of(&places, &places.entries(entry.owner), entry.index, true),
                    )
                })
            };
            let (text, checked) =
                removed.map_err(|problem| problem.during(format!("the entry of {} cannot be deleted", change.name)))?;
            self.text = text;
            self.checked += checked;
            self.changes.push(Change {
                document: change.document,
                path: change.path.clone(),
                action: Action::Delete,
            });
        }
        self.parts.extend(missing);
        Ok(())
    }

    /// A comment from another part must not be deleted with the entry.
    fn check_comments_of(&self, places: &Places, entry: &Entry, name: &str) -> Result<()> {
        let Some(file) = self.plan.files().iter().find(|file| file.name == name) else {
            return Ok(());
        };
        if file.mark.is_some() {
            return Ok(());
        }
        let before = self.read(&file.part.text);
        let mut known: Vec<_> = before
            .comments()
            .map(|comment| without_margins(before.raw(comment.span).trim_end()))
            .collect();
        let range = places.comment_range(&places.entries(entry.owner), entry.index);
        for comment in places.comments_between(range.start as usize, range.end as usize) {
            let text = without_margins(places.comment_text(comment).trim_end());
            let Some(at) = known.iter().position(|known| *known == text) else {
                let message = format!("the comment \"{text}\" of another part would go with it");
                let hint = "move this comment away from the end of its file";
                return Err(Problem::new("lost-comment", message, hint));
            };
            known.swap_remove(at);
        }
        Ok(())
    }

    /// In natural order, so `document-2.yml` before `document-10.yml`.
    fn new_files(&self) -> Vec<(String, &'w File)> {
        let known: HashSet<&str> = self.plan.files().iter().map(|file| file.name.as_str()).collect();
        let is_new = |(name, file): &(&String, &&File)| !known.contains(name.as_str()) && self.plan.takes(file);
        let mut new: Vec<_> = self
            .given
            .iter()
            .filter(is_new)
            .map(|(name, file)| (name.clone(), *file))
            .collect();
        new.sort_by(|one, two| compare_names(&one.0, &two.0));
        new
    }

    fn add_parts(&mut self) -> Result<()> {
        let new = self.new_files();
        if self.add_together(&new).is_ok_and(|is_done| is_done) {
            return Ok(());
        }
        for (name, file) in new {
            self.add_part(&name, file)
                .map_err(|problem| problem.during(format!("the new file {name} cannot be added")))?;
        }
        Ok(())
    }

    /// One step per folder is faster. Returns false if the files have to be added one by one.
    fn add_together(&mut self, new: &[(String, &File)]) -> Result<bool> {
        if new.len() < 2 || self.plan.origins().is_by_document {
            return Ok(false);
        }
        let (mut text, mut checked) = (self.text.clone(), Checked::default());
        let mut folders: Vec<(&Origin, Vec<(usize, NewEntry)>)> = Vec::new();
        let tree = parse_plain(&self.text);
        let places = Places::new(&tree);
        for (index, (name, file)) in new.iter().enumerate() {
            let value = if file.is_text {
                raw_value(&file.text)?
            } else {
                normal_part(&places, &file.text, false, false)?
            };
            let (origin, key) = entry_for(self.plan, &self.given, name, file.is_text)?;
            let entry = (index, NewEntry { key, value });
            match folders.iter_mut().find(|(other, _)| std::ptr::eq(*other, origin)) {
                Some((_, entries)) => entries.push(entry),
                None => folders.push((origin, vec![entry])),
            }
        }
        let mut done = Vec::new();
        for (origin, entries) in folders {
            let tree = parse_plain(&text);
            let places = Places::new(&tree);
            let found = template::target(&places, origin.document, &origin.path)?;
            let count = tree.children(found.value).count();
            let (numbers, entries): (Vec<usize>, Vec<NewEntry>) = entries.into_iter().unzip();
            let (after, compared) = insert(&places, found.value, &entries, true)?;
            for (offset, (number, entry)) in numbers.into_iter().zip(entries).enumerate() {
                let step = entry.key.map_or(Step::Index(count + offset), Step::Key);
                done.push((number, origin.document, origin.path.join(step), entry.value));
            }
            text = after;
            checked += compared;
        }
        done.sort_by_key(|(number, ..)| *number);
        for ((name, _), (_, document, path, value)) in new.iter().zip(done) {
            self.note_added(name, document, path, value);
        }
        self.text = text;
        self.checked += checked;
        Ok(true)
    }

    fn note_added(&mut self, name: &str, document: usize, path: Path, value: String) {
        self.parts.push(PartChange {
            name: name.to_string(),
            action: PartAction::Added,
            document,
            path: path.clone(),
            place: None,
        });
        self.changes.push(Change {
            document,
            path,
            action: Action::Add(value),
        });
    }

    fn add_part(&mut self, name: &str, file: &File) -> Result<()> {
        let tree = parse_plain(&self.text);
        let places = Places::new(&tree);
        let value = if file.is_text {
            raw_value(&file.text)?
        } else {
            normal_part(&places, &file.text, self.plan.origins().is_by_document, false)?
        };
        let origins = self.plan.origins();
        let is_below_directives =
            origins.is_by_document && places.has_directives(tree.documents().len().saturating_sub(1));
        let (document, path, text, checked) = if origins.is_by_document {
            if file.is_text {
                let message = "only YAML files can be documents of a stream";
                return Err(Problem::new("not-yaml", message, ""));
            }
            if value.is_empty() && !self.has_removed() {
                return Err(empty_document("write null, or delete the file"));
            }
            let (text, checked) = add_document(&places, &value)?;
            (tree.documents().len(), Path::default(), text, checked)
        } else {
            let (origin, key) = entry_for(self.plan, &self.given, name, file.is_text)?;
            let found = template::target(&places, origin.document, &origin.path)?;
            let step = key
                .clone()
                .map_or(Step::Index(tree.children(found.value).count()), Step::Key);
            let entry = NewEntry {
                key,
                value: value.clone(),
            };
            let (text, checked) = insert(&places, found.value, &[entry], true)?;
            (origin.document, origin.path.join(step), text, checked)
        };
        self.note_added(name, document, path, value);
        self.text = text;
        self.checked += checked;
        // the part has lines with % of its own, or none
        if is_below_directives {
            self.polish(Some(file))
        } else {
            Ok(())
        }
    }

    fn is_closed_above(&self, document: usize) -> bool {
        document
            .checked_sub(1)
            .is_some_and(|above| self.closed.contains(&above))
    }

    /// The names of the parts lead to other entries then.
    fn has_removed(&self) -> bool {
        self.parts.iter().any(|part| part.action == PartAction::Removed)
    }

    /// Splits the result again and compares the names.
    fn check_names(&mut self) -> Result<()> {
        if self.parts.is_empty() {
            return Ok(());
        }
        let text = self.text.clone();
        let tree = self.read(&text);
        let places = Places::new(&tree);
        let mut options = self.options.split;
        let is_by_document = self.plan.origins().is_by_document;
        if is_by_document {
            options.by = SplitBy::Document;
            if self.options.split.by == SplitBy::Auto && filled_documents(&places).len() == 1 {
                self.notes
                    .push(Note::new("only one document is left").advise(Advice::SplitByDocument));
            }
        }
        let planned = plan(&places, &options)?;
        let found: HashMap<&str, &PlannedFile> = planned
            .plan
            .files()
            .iter()
            .map(|file| (file.name.as_str(), file))
            .collect();
        let others: Vec<String> = planned
            .plan
            .files()
            .iter()
            .map(|file| file.name.clone())
            .filter(|name| !self.given.contains_key(name))
            .collect();
        let is_list = self.plan.origins().folders.get("").is_some_and(|origin| origin.is_list);
        if (is_by_document || is_list) && self.has_removed() && !others.is_empty() {
            let message =
                "the parts have other numbers in their names now, split again and remove the old parts that it names";
            self.notes.push(Note::new(message));
            return Ok(());
        }
        let added = self.parts.iter().filter(|part| part.action == PartAction::Added);
        let added: HashSet<&str> = added.map(|part| part.name.as_str()).collect();
        let old: HashSet<&str> = self.plan.files().iter().map(|file| file.name.as_str()).collect();
        let is_added = |name: &str| added.contains(name);
        let was_there = |name: &str| old.contains(name);
        let texts = self.plan.files().iter().filter(|file| file.mark.is_some());
        let old_texts: HashSet<&str> = texts.map(|file| file.name.as_str()).collect();
        for (name, given) in &self.given {
            let is_text = found.get(name.as_str()).is_some_and(|file| file.mark.is_some());
            if is_text && !given.is_text && !old_texts.contains(name.as_str()) {
                let message = format!("{name} would be read as a text by the next split, because of its only key");
                return Err(Problem::new(
                    "wrong-mark",
                    message,
                    "__RAW and __IMPORT cannot be the only key",
                ));
            }
            let message = match found.get(name.as_str()) {
                _ if !was_there(name) && !is_added(name) => continue,
                None if is_added(name) => {
                    let message = format!(
                        "the new file {name} would get the name {} from a split",
                        listed(&others, MOST_SHOWN)
                    );
                    return Err(Problem::new("wrong-name", message, "rename it first"));
                }
                None => format!(
                    "{name} would get the name {} from a split now, rename it",
                    listed(&others, MOST_SHOWN)
                ),
                Some(file) if options.format == PartFormat::Json || has_same_data(&places, file, &given.text) => {
                    continue;
                }
                Some(_) => format!(
                    "{name} still has an old value, because an alias in the text follows the change of another part, split again to renew it"
                ),
            };
            self.notes.push(Note::new(message));
        }
        Ok(())
    }
}

/// Aliases outside of all parts that have a new value because their anchor changed.
fn followers(before: &Places, plan: &Plan, text: &str) -> Vec<Note> {
    if before.tree.anchors().are_unused() {
        return Vec::new();
    }
    let after = parse_plain(text);
    let (old, new) = (aliases_outside(before.tree, plan), aliases_outside(&after, plan));
    if old.len() != new.len() {
        return Vec::new();
    }
    let mut is_same: HashMap<NodeId, bool> = HashMap::new();
    let mut follows = |old: NodeId, new: NodeId| {
        let targets = before.tree.anchors().target(old).zip(after.anchors().target(new));
        targets.is_some_and(|(old, new)| {
            !*is_same
                .entry(old)
                .or_insert_with(|| same_value(before.tree, old, &after, new).is_ok())
        })
    };
    let pairs = old.into_iter().zip(new);
    let followers = pairs.filter_map(|(old, new)| follows(old, new).then_some(old));
    let note = |alias| {
        let message = format!(
            "the alias *{} gets the new value too",
            shown_name(before.tree.alias(alias))
        );
        Note::new(message).at(before.tree.place_of(alias))
    };
    followers.map(note).collect()
}

fn aliases_outside(tree: &Tree, plan: &Plan) -> Vec<NodeId> {
    let find = |file: &PlannedFile| tree.find(file.part.document, &file.part.path).ok();
    let parts: HashSet<NodeId> = plan.files().iter().filter_map(find).map(|found| found.value).collect();
    let is_outside = |id: NodeId| !std::iter::successors(Some(id), |id| tree.parent(*id)).any(|id| parts.contains(&id));
    let aliases = tree.roots().flat_map(|root| tree.aliases_below(root));
    aliases.filter(|id| is_outside(*id)).collect()
}

fn removed_file(file: &PlannedFile) -> PartChange {
    PartChange {
        name: file.name.clone(),
        action: PartAction::Removed,
        document: file.part.document,
        path: file.part.path.clone(),
        place: Some(file.part.place),
    }
}

fn missing_parts(missing: &[PartChange], has_none: bool) -> Problem {
    let names: Vec<_> = missing.iter().map(|change| change.name.clone()).collect();
    let first = names.first().cloned().unwrap_or_default();
    if has_none {
        let message = format!("none of the parts is there, the first would be {first}");
        return Problem::new(
            "no-parts",
            message,
            "check the folder, and use the same options as for the split",
        );
    }
    let message = if names.len() == 1 {
        format!("the part {first} is missing")
    } else {
        format!("{} parts are missing: {}", names.len(), listed(&names, MOST_SHOWN))
    };
    Problem::new(
        "missing-parts",
        message,
        "bring them back, or ask for their entries to be deleted",
    )
}

fn has_same_data(places: &Places, file: &PlannedFile, given: &str) -> bool {
    if file.mark.is_some() || file.part.text == given || adapted_breaks(given, places.newline) == file.part.text {
        return true;
    }
    let keeps_directives = file.part.path.is_empty() && places.has_directives(file.part.document);
    let Ok(wanted) = normal_part(places, given, file.part.path.is_empty(), keeps_directives) else {
        return false;
    };
    let (old, new) = (parse_plain(&wanted), parse_plain(&file.part.text));
    let mut expected = Expected::documents(vec![Item::whole(&old)]);
    expected.comments = new.comment_texts().collect();
    old.documents().is_empty() && new.documents().is_empty() || expected.check(&new).is_ok()
}

/// Finds the collection and the key for a new file.
fn entry_for<'p>(
    plan: &'p Plan,
    given: &BTreeMap<String, &File>,
    name: &str,
    is_text: bool,
) -> Result<(&'p Origin, Option<String>)> {
    let origins = plan.origins();
    let mut folder = folder_of(name);
    while let Some(parent) = folder.filter(|parent| !origins.folders.contains_key(*parent)) {
        folder = folder_of(parent);
    }
    let rest = folder
        .and_then(|folder| name.strip_prefix(folder)?.strip_prefix('/'))
        .unwrap_or(name);
    let origin = origins.folders.get(folder.unwrap_or_default()).ok_or_else(no_way)?;
    if origin.is_list {
        return Ok((origin, None));
    }
    if let Some(pattern) = &origins.pattern {
        let parts = pattern
            .split_once("{key}")
            .filter(|(before, after)| !format!("{before}{after}").contains(['{', '}']));
        let key = parts.and_then(|(before, after)| rest.strip_prefix(before)?.strip_suffix(after));
        let is_exact = origin.keys.iter().all(|key| safe_in_name(key) == *key);
        return match key.filter(|_| is_exact) {
            Some(key) => Ok((origin, Some(key.to_string()))),
            None => {
                let message = format!("its key cannot be known from its name and the pattern {pattern}");
                Err(Problem::new("unknown-key", message, "add the key to the text yourself"))
            }
        };
    }
    if origin.has_routes {
        let route = rest.strip_suffix(origins.format.ending()).unwrap_or(rest);
        return Ok((origin, Some(format!("/{route}"))));
    }
    let format = origins.format;
    let full = origin.keys.iter().filter(|key| format.is_name(key)).count();
    let in_folder = |key: &str| folder.map_or(key.to_string(), |folder| format!("{folder}/{key}"));
    // the key of plain text is its name, so next to a Dockerfile the file Dockerfile.yml keeps its ending
    let is_taken = |key: &String| origin.keys.contains(key) || !is_text && given.contains_key(&in_folder(key));
    let short = Some(format.short_key(rest, is_text)).filter(|key| 2 * full <= origin.keys.len() && !is_taken(key));
    let key = short.unwrap_or_else(|| format.key_for(rest, is_text));
    if origin.keys.contains(&key) {
        let message = format!("the key {key} is there already");
        return Err(Problem::new("same-key", message, "rename the file"));
    }
    Ok((origin, Some(key)))
}
