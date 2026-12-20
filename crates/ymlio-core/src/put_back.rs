//! The way back: putting the files of a split into the text where they come from.

use crate::change::{Action, Change, Changed, Edit};
use crate::combine::{File, in_file, push_document, raw_value, without_blank_ends};
use crate::cut::{Cut, Cutter, Pieces, short_list};
use crate::editor::{NewEntry, adapted_breaks, check_value, insert};
use crate::entries::{Entry, Places};
use crate::expected::{Checked, Expected, Item};
use crate::fold::{Folded, connect, fold};
use crate::lines::{count_breaks, is_blank_line, is_line_start, lines, next_line, slice, without_break};
use crate::merge::merge;
use crate::names::{clean, compare_names, folder_of, is_yaml_name, key_for, safe_in_name, short_key};
use crate::path::{Path, Step};
use crate::plan::{Mark, Origin, Plan, PlannedFile};
use crate::problem::{Advice, Note, Problem, Result};
use crate::proof::{Proof, same_value};
use crate::put::{Put, WAYS, comment_in_brackets, edit, no_way};
use crate::split::{Planned, SplitBy, SplitOptions, filled_documents, path_of_text, plan};
use crate::text::{BYTE_ORDER_MARK, Place, Span};
use crate::tree::{Kind, NodeId, Style, Tree};
use crate::write::{double_quoted, double_quoted_lines, literal, parse_plain, single_quoted};
use std::collections::{BTreeMap, HashMap, HashSet};

/// How a text was split, and what a missing file means.
#[derive(Clone, Copy, Debug, Default)]
pub struct PutBackOptions<'o> {
    /// The options of the split.
    pub split: SplitOptions<'o>,
    /// Removes the entries whose file or folder is missing. Without it they are an error.
    pub deletes_missing: bool,
    /// The folders that exist, only needed for keys that are folders without files.
    pub folders: &'o [String],
}

/// What happened to an entry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PartAction {
    /// It has the content of its file now.
    Replaced,
    /// It is new, because the file had no entry.
    Added,
    /// It is gone, because its file is.
    Removed,
}

/// An entry that is different now.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PartChange {
    /// The file, or the folder with a `/` at its end.
    pub name: String,
    /// What happened.
    pub action: PartAction,
    /// The number of the document, the first one is 0.
    pub document: usize,
    /// Empty for a whole document.
    pub path: Path,
    /// Where the entry was, `None` for a new one.
    pub place: Option<Place>,
}

/// A text with the parts in it.
#[derive(Clone, PartialEq, Debug)]
pub struct PutBack {
    /// The whole text with its proof.
    pub changed: Changed,
    /// The entries that are different, in the order in which they were changed.
    pub parts: Vec<PartChange>,
}

impl Plan {
    /// True if a file without an entry can become a part: YAML always, other files only if the text holds some.
    pub fn takes(&self, file: &File) -> bool {
        !file.is_text || self.origins().has_texts
    }
}

impl Tree<'_> {
    /// Puts the files of a split back into their places. The options have to be the ones of the split. What is the same in
    /// a file stays byte for byte as it is, and new files are added at the end.
    ///
    /// ```
    /// use ymlio_core::{File, PutBackOptions, parse};
    ///
    /// let tree = parse("a:   1 # one\nb: &x {c: 2}\nd: *x\n").valid()?;
    /// let files = [File::yaml("a.yml", "5 # one\n"), File::yaml("b.yml", "&x {c: 2}\n"), File::yaml("d.yml", "{c: 2}\n")];
    /// let back = tree.put_back(&files, &PutBackOptions::default())?;
    /// assert_eq!(back.changed.text, "a:   5 # one\nb: &x {c: 2}\nd: *x\n");
    /// # Ok::<(), ymlio_core::Problem>(())
    /// ```
    pub fn put_back(&self, files: &[File], options: &PutBackOptions) -> Result<PutBack> {
        let places = Places::new(self);
        let planned = plan(&places, &options.split)?;
        let mut given = BTreeMap::new();
        for file in files {
            let name = clean(&file.name);
            if given.insert(name.clone(), file).is_some() {
                return Err(Problem::new("same-file", format!("the file {name} is there twice"), ""));
            }
        }
        let mut work = Work {
            options,
            plan: &planned.plan,
            given,
            text: self.text().to_string(),
            checked: Checked::default(),
            parts: Vec::new(),
            changes: Vec::new(),
            notes: Vec::new(),
        };
        work.replace_parts(&places, &planned)?;
        work.remove_parts()?;
        work.add_parts()?;
        work.check_names()?;
        if work.parts.is_empty() {
            work.checked = Expected::like(&places).check(self)?;
        }
        let proof = Proof::of(work.checked, &[self, &parse_plain(&work.text)])?;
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

/// Brings a text step by step to the state of the files.
struct Work<'w> {
    options: &'w PutBackOptions<'w>,
    plan: &'w Plan,
    given: BTreeMap<String, &'w File>,
    text: String,
    checked: Checked,
    parts: Vec<PartChange>,
    changes: Vec<Change>,
    notes: Vec<Note>,
}

/// A part whose file has other content than the text.
struct ChangedPart<'p, 't> {
    /// Its number among the files of the plan.
    index: usize,
    file: &'p PlannedFile,
    old: NodeId,
    cut: Option<&'p Cut<'t>>,
    /// What the file says, in the form that a split would give it.
    wanted: String,
    /// The same with aliases, for YAML.
    folded: Folded,
    /// The file has the same data and comments as the text, only its layout is different.
    is_layout_only: bool,
}

impl Work<'_> {
    // ---- changed parts

    fn replace_parts(&mut self, places: &Places, planned: &Planned) -> Result<()> {
        let mut changed = Vec::new();
        for (index, (file, cut)) in planned.plan.files().iter().zip(&planned.cuts).enumerate() {
            let Some(given) = self.given.get(&file.name).filter(|given| given.text != file.part.text) else {
                continue;
            };
            let part = changed_part(places, index, file, cut.as_ref(), &given.text)
                .map_err(|problem| in_file(given, problem))?;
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
        if is_exact { Ok(()) } else { self.polish() }
    }

    /// Brings the layout closer to the files, so that a second run finds nothing to do.
    fn polish(&mut self) -> Result<()> {
        let tree = parse_plain(&self.text);
        let places = Places::new(&tree);
        let Ok(planned) = plan(&places, &self.options.split) else {
            return Ok(());
        };
        let mut changed = Vec::new();
        let replaced: HashSet<&str> = self.parts.iter().map(|part| part.name.as_str()).collect();
        for (index, (file, cut)) in planned.plan.files().iter().zip(&planned.cuts).enumerate() {
            let is_replaced = replaced.contains(file.name.as_str());
            let Some(given) = self.given.get(&file.name).filter(|_| is_replaced) else {
                continue;
            };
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

    // ---- missing parts

    fn remove_parts(&mut self) -> Result<()> {
        let gone = |file: &&PlannedFile| !self.given.contains_key(&file.name);
        let mut missing: Vec<_> = self.plan.files().iter().filter(gone).map(removed_file).collect();
        let tree = parse_plain(&self.text);
        missing.extend(self.missing_folders(self.plan, &Places::new(&tree)));
        if missing.is_empty() {
            return Ok(());
        }
        let has_none = missing.len() == self.plan.files().len() + self.plan.folders().len();
        if has_none || !self.options.deletes_missing {
            return Err(missing_parts(&missing, has_none));
        }
        self.remove_entries(missing)?;
        // a folder whose last file is gone
        while !self.plan.origins().is_by_document {
            let tree = parse_plain(&self.text);
            let places = Places::new(&tree);
            let Ok(planned) = plan(&places, &self.options.split) else {
                return Ok(());
            };
            let empty = self.missing_folders(&planned.plan, &places);
            if empty.is_empty() {
                return Ok(());
            }
            self.remove_entries(empty)?;
        }
        Ok(())
    }

    fn missing_folders(&self, plan: &Plan, places: &Places) -> Vec<PartChange> {
        let is_there = |folder: &String| self.options.folders.iter().any(|name| clean(name) == *folder);
        let missing = plan.folders().iter().filter(|folder| !is_there(folder));
        let origins = &plan.origins().folders;
        missing
            .filter_map(|folder| origins.get(folder).map(|origin| (folder, origin)))
            .map(|(folder, origin)| {
                let found = places.tree.find(origin.document, &origin.path).ok();
                let key = found.and_then(|found| found.key);
                PartChange {
                    name: format!("{folder}/"),
                    action: PartAction::Removed,
                    document: origin.document,
                    path: origin.path.clone(),
                    place: key.map(|key| places.tree.place(places.node(key).span.start)),
                }
            })
            .collect()
    }

    /// Goes from the end to the start, so that the numbers of list items and documents stay right.
    fn remove_entries(&mut self, missing: Vec<PartChange>) -> Result<()> {
        for change in missing.iter().rev() {
            let tree = parse_plain(&self.text);
            let places = Places::new(&tree);
            let removed = if change.path.is_empty() {
                remove_document(&places, change.document)
            } else {
                let found = crate::template::target(&places, change.document, &change.path);
                found.and_then(|found| {
                    let entry = places.entry_of(found.value).ok_or_else(no_way)?;
                    self.check_comments_of(&places, &entry, &change.name)?;
                    crate::delete::remove(&places, &entry, true)
                })
            };
            let (text, checked) = removed.map_err(|problem| Problem {
                message: format!("the entry of {} cannot be deleted: {}", change.name, problem.message),
                ..problem
            })?;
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

    /// A comment that another part brought next to a removed entry must not go with it.
    fn check_comments_of(&self, places: &Places, entry: &Entry, name: &str) -> Result<()> {
        let Some(file) = self.plan.files().iter().find(|file| file.name == name) else {
            return Ok(());
        };
        if file.mark.is_some() {
            return Ok(());
        }
        let before = parse_plain(&file.part.text);
        let mut known: Vec<&str> = before
            .comments()
            .map(|comment| before.raw(comment.span).trim_end())
            .collect();
        let range = places.comment_range(&places.entries(entry.owner), entry.index);
        for comment in places.comments_between(range.start as usize, range.end as usize) {
            let text = places.comment_text(comment).trim_end();
            let Some(at) = known.iter().position(|known| *known == text) else {
                let message = format!("the comment \"{text}\" of another part would go with it");
                let hint = "move this comment away from the end of its file";
                return Err(Problem::new("lost-comment", message, hint));
            };
            known.swap_remove(at);
        }
        Ok(())
    }

    // ---- new parts

    /// The files without an entry, `document-2.yml` before `document-10.yml`.
    fn add_parts(&mut self) -> Result<()> {
        let known: HashMap<&str, ()> = self.plan.files().iter().map(|file| (file.name.as_str(), ())).collect();
        let is_new = |(name, file): &(&String, &&File)| !known.contains_key(name.as_str()) && self.plan.takes(file);
        let mut new: Vec<_> = self
            .given
            .iter()
            .filter(is_new)
            .map(|(name, file)| (name.clone(), *file))
            .collect();
        new.sort_by(|one, two| compare_names(&one.0, &two.0));
        if self.add_together(&new).is_ok_and(|is_done| is_done) {
            return Ok(());
        }
        for (name, file) in new {
            self.add_part(&name, file).map_err(|problem| Problem {
                message: format!("the new file {name} cannot be added: {}", problem.message),
                ..problem
            })?;
        }
        Ok(())
    }

    /// Adds the new files of each folder in one step. False if they have to go one by one.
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
            let found = crate::template::target(&places, origin.document, &origin.path)?;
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
        let (document, path, text, checked) = if origins.is_by_document {
            if file.is_text {
                let message = "only YAML files can be documents of a stream";
                return Err(Problem::new("not-yaml", message, ""));
            }
            let (text, checked) = add_document(&places, &value)?;
            (tree.documents().len(), Path::default(), text, checked)
        } else {
            let (origin, key) = entry_for(self.plan, &self.given, name, file.is_text)?;
            let found = crate::template::target(&places, origin.document, &origin.path)?;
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
        Ok(())
    }

    // ---- the names afterwards

    /// Splits the new text once more and compares the files.
    fn check_names(&mut self) -> Result<()> {
        if self.parts.is_empty() {
            return Ok(());
        }
        let tree = parse_plain(&self.text);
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
        let was_deleted = self.parts.iter().any(|part| part.action == PartAction::Removed);
        let is_list = self.plan.origins().folders.get("").is_some_and(|origin| origin.is_list);
        if (is_by_document || is_list) && was_deleted && !others.is_empty() {
            let message = "the parts have other numbers in their names now, split again to get the new names";
            self.notes.push(Note::new(message));
            return Ok(());
        }
        let added = self.parts.iter().filter(|part| part.action == PartAction::Added);
        let added: HashSet<&str> = added.map(|part| part.name.as_str()).collect();
        let old: HashSet<&str> = self.plan.files().iter().map(|file| file.name.as_str()).collect();
        let is_added = |name: &str| added.contains(name);
        let was_there = |name: &str| old.contains(name);
        for (name, given) in &self.given {
            let message = match found.get(name.as_str()) {
                _ if !was_there(name) && !is_added(name) => continue,
                None if is_added(name) => {
                    let message = format!(
                        "the new file {name} would get the name {} from a split",
                        short_list(&others)
                    );
                    return Err(Problem::new("wrong-name", message, "rename it first"));
                }
                None => format!(
                    "{name} would get the name {} from a split now, rename it",
                    short_list(&others)
                ),
                Some(file) if has_same_data(&places, file, &given.text) => continue,
                Some(_) => format!(
                    "{name} still has an old value, because an alias in the text follows the change of another part, split again to renew it"
                ),
            };
            self.notes.push(Note::new(message));
        }
        Ok(())
    }
}

/// Names the aliases outside of all parts that have another value now, because it came with the change of a part.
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
        let message = format!("the alias *{} gets the new value too", before.tree.alias(alias));
        Note::new(message).at(before.tree.place(before.tree.node(alias).span.start))
    };
    followers.map(note).collect()
}

fn aliases_outside(tree: &Tree, plan: &Plan) -> Vec<NodeId> {
    let find = |file: &PlannedFile| tree.find(file.part.document, &file.part.path).ok();
    let parts: HashSet<NodeId> = plan.files().iter().filter_map(find).map(|found| found.value).collect();
    let is_outside = |id: NodeId| !std::iter::successors(Some(id), |id| tree.parent(*id)).any(|id| parts.contains(&id));
    let roots = tree.documents().iter().filter_map(|document| document.root);
    let aliases = roots
        .flat_map(|root| tree.below(root))
        .filter(|id| tree.node(*id).kind == Kind::Alias);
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
        let message = format!("not one of the parts is there, the first would be {first}");
        return Problem::new(
            "no-parts",
            message,
            "check the folder, and use the same options as for the split",
        );
    }
    let message = if names.len() == 1 {
        format!("the part {first} is missing")
    } else {
        format!("{} parts are missing: {}", names.len(), short_list(&names))
    };
    Problem::new(
        "missing-parts",
        message,
        "bring them back, or ask for their entries to be deleted",
    )
}

fn has_same_data(places: &Places, file: &PlannedFile, given: &str) -> bool {
    if file.mark.is_some() || file.part.text == given {
        return true;
    }
    let keeps_directives = file.part.path.is_empty() && places.has_directives(file.part.document);
    let Ok(wanted) = normal_part(places, given, file.part.path.is_empty(), keeps_directives) else {
        return false;
    };
    let (old, new) = (parse_plain(&wanted), parse_plain(&file.part.text));
    let mut expected = Expected::documents(vec![Item::whole(&old)]);
    expected.comments = new
        .comments()
        .map(|comment| new.raw(comment.span).trim_end_matches([' ', '\t']))
        .collect();
    old.documents().is_empty() && new.documents().is_empty() || expected.check(&new).is_ok()
}

/// Finds out where a new file belongs and which key leads to its name.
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
        return Ok((origin, Some(format!("/{}", rest.strip_suffix(".yml").unwrap_or(rest)))));
    }
    let full = origin.keys.iter().filter(|key| is_yaml_name(key)).count();
    let in_folder = |key: &str| folder.map_or(key.to_string(), |folder| format!("{folder}/{key}"));
    // the key of a text is its name, so Dockerfile.yml cannot have the short key beside a Dockerfile
    let is_taken = |key: &String| origin.keys.contains(key) || !is_text && given.contains_key(&in_folder(key));
    let short = Some(short_key(rest, is_text)).filter(|key| 2 * full <= origin.keys.len() && !is_taken(key));
    let key = short.unwrap_or_else(|| key_for(rest, is_text));
    if origin.keys.contains(&key) {
        let message = format!("the key {key} is there already");
        return Err(Problem::new("same-key", message, "rename the file"));
    }
    Ok((origin, Some(key)))
}

// ---- one part

/// Compares a file with the text. `None` if it says the same, also in its layout.
fn changed_part<'p, 't>(
    places: &Places<'t>,
    index: usize,
    file: &'p PlannedFile,
    cut: Option<&'p Cut<'t>>,
    given: &str,
) -> Result<Option<ChangedPart<'p, 't>>> {
    let source = &file.part;
    match file.mark {
        Some(Mark::Import) => {
            let message = "the file was changed, but its text comes from another file (__IMPORT)";
            return Err(Problem::new("import", message, "change that one"));
        }
        Some(Mark::Raw) => {
            let old = crate::template::target(places, source.document, &path_of_text(&source.path, Mark::Raw))?.value;
            let folded = Folded {
                text: given.to_string(),
                targets: Vec::new(),
            };
            return Ok(Some(ChangedPart {
                index,
                file,
                old,
                cut: None,
                wanted: given.into(),
                folded,
                is_layout_only: false,
            }));
        }
        None => {}
    }
    let keeps_directives = source.path.is_empty() && places.has_directives(source.document);
    let wanted = with_same_end(
        &source.text,
        normal_part(places, given, source.path.is_empty(), keeps_directives)?,
    );
    if wanted == source.text {
        return Ok(None);
    }
    let Some(old) = cut.and_then(|cut| cut.value) else {
        return Err(no_way());
    };
    let is_layout_only = {
        let (before, after) = (parse_plain(&source.text), parse_plain(&wanted));
        Expected::like(&Places::new(&before)).check(&after).is_ok()
    };
    let folded = match cut {
        Some(cut) => fold(places, old, cut, &wanted)?,
        None => return Err(no_way()),
    };
    Ok(Some(ChangedPart {
        index,
        file,
        old,
        cut,
        wanted,
        folded,
        is_layout_only,
    }))
}

/// Moves a value to the first column if all its lines are further to the right, and if that does not change it.
fn at_first_column(value: String) -> String {
    let full_lines = lines(&value).filter(|line| !crate::lines::is_blank_line(line, 0));
    let column = full_lines
        .map(|line| crate::lines::count_spaces(line, 0))
        .min()
        .unwrap_or(0);
    let moved = crate::lines::move_left(&value, column, true);
    if moved == value {
        return value;
    }
    let (before, after) = (parse_plain(&value), parse_plain(&moved));
    let is_same = Expected::like(&Places::new(&before)).check(&after).is_ok();
    if is_same { moved } else { value }
}

/// Takes the last line break away if the part has none, and if it does not count.
fn with_same_end(part: &str, wanted: String) -> String {
    if part.is_empty() || part.ends_with(['\n', '\r']) {
        return wanted;
    }
    let Some(short) = wanted.strip_suffix('\n') else {
        return wanted;
    };
    let short = short.strip_suffix('\r').unwrap_or(short);
    let (before, after) = (parse_plain(&wanted), parse_plain(short));
    let is_same = Expected::like(&Places::new(&before)).check(&after).is_ok();
    if is_same { short.to_string() } else { wanted }
}

/// Reads a file like the text around it: with its line breaks, and without `---` and empty lines around.
fn normal_part(places: &Places, text: &str, is_document: bool, keeps_directives: bool) -> Result<String> {
    let text = adapted_breaks(text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text), places.newline);
    let tree = parse_plain(&text);
    if let Some(problem) = tree.problems().first() {
        return Err(problem.clone());
    }
    let part = Places::new(&tree);
    let filled = filled_documents(&part);
    if filled.len() > 1 {
        let message = "the text has several documents, only one is possible here";
        return Err(Problem::new("several-documents", message, "remove the lines with ---"));
    }
    if let Some(problem) = tree.unknown_aliases().into_iter().next() {
        return Err(problem);
    }
    let has_marks = tree
        .documents()
        .iter()
        .any(|document| document.has_start_mark || document.has_end_mark);
    let is_plain = !has_marks && tree.documents().len() <= 1;
    let value = match filled.first() {
        Some(number) if !is_plain && !keeps_directives => Cutter::new(&part).value_of_document(*number)?.text,
        None if !is_plain => String::new(),
        _ => text.clone(),
    };
    let value = without_blank_ends(&value, places.newline);
    Ok(if is_document { value } else { at_first_column(value) })
}

/// Refuses parts of a map or a list behind an alias, because a change there would change its anchor.
fn check_aliases_around(places: &Places, changed: &[ChangedPart]) -> Result<()> {
    let mut known = HashSet::new();
    for part in changed {
        let source = &part.file.part;
        let Some((around, _)) = source.path.split_last() else {
            continue;
        };
        if !known.insert((source.document, around.clone())) {
            continue;
        }
        let found = crate::template::target(places, source.document, &around)?;
        if places.node(found.value).kind == Kind::Alias {
            return Err(crate::template::comes_from_alias(places, found.value, &source.path));
        }
    }
    Ok(())
}

/// Explains which anchor has to stay in a file.
fn check_lost_anchors(places: &Places, changed: &[ChangedPart]) -> Result<()> {
    let tree = places.tree;
    if tree.anchors().are_unused() {
        return Ok(());
    }
    // the parts stand in the order of the text
    let part_of = |id: NodeId| {
        let outer = tree.node(id).outer();
        let next = changed.partition_point(|part| places.node(part.old).outer().end < outer.end);
        let part = changed
            .get(next)
            .filter(|part| places.node(part.old).outer().contains(outer));
        part.filter(|part| part.file.mark.is_none())
    };
    let mut names: HashMap<NodeId, HashSet<String>> = HashMap::new();
    for root in tree.documents().iter().filter_map(|document| document.root) {
        for alias in tree.below(root) {
            let Some(part) = tree.anchors().target(alias).and_then(part_of) else {
                continue;
            };
            if part_of(alias).is_some_and(|other| other.old == part.old) {
                continue;
            }
            let name = tree.alias(alias);
            let names = names.entry(part.old).or_insert_with(|| {
                let new = parse_plain(&part.wanted);
                let nodes = new
                    .documents()
                    .iter()
                    .filter_map(|document| document.root)
                    .flat_map(|root| new.below(root));
                nodes.filter_map(|id| new.anchor(id).map(str::to_string)).collect()
            });
            if !names.contains(name) {
                let place = tree.place(tree.node(alias).span.start);
                let message = format!(
                    "{}: the anchor &{name} is gone, but line {} uses it",
                    part.file.name, place.line
                );
                return Err(Problem::new("lost-anchor", message, "put it back").at(place));
            }
        }
    }
    Ok(())
}

/// A text with all changed parts in it.
struct AllPut {
    text: String,
    checked: Checked,
    /// The edits for each part.
    edits: Vec<Vec<Edit>>,
    /// A split would give every file byte for byte.
    is_exact: bool,
}

/// Writes all changed parts into the text. First it tries the nicest way for all of them at once.
fn put_all(places: &Places, changed: &[ChangedPart], split: &SplitOptions) -> Result<AllPut> {
    let nicest: Vec<_> = changed
        .iter()
        .map(|part| {
            (0..WAY_COUNT)
                .find_map(|way| part.edits(places, way).ok())
                .unwrap_or_default()
        })
        .collect();
    let all: Vec<usize> = (0..changed.len()).collect();
    let first = prove_all(places, changed, &all, &nicest);
    let mut exact = vec![false; changed.len()];
    if let Ok((text, checked)) = &first {
        let tree = parse_plain(text);
        let after = Places::new(&tree);
        if let Ok(planned) = plan(&after, split) {
            let files = planned.plan.files();
            let is_exact = |part: &ChangedPart| files.get(part.index).is_some_and(|file| file.part.text == part.wanted);
            exact = changed.iter().map(is_exact).collect();
        }
        if exact.iter().all(|is_exact| *is_exact) {
            return Ok(AllPut {
                text: text.clone(),
                checked: *checked,
                edits: nicest,
                is_exact: true,
            });
        }
    }
    let mut chosen = Vec::new();
    for (index, part) in changed.iter().enumerate() {
        if exact.get(index) == Some(&true) {
            chosen.push(nicest.get(index).cloned().unwrap_or_default());
            continue;
        }
        chosen.push(best_way(places, changed, index).map_err(|problem| Problem {
            message: format!("{} cannot be put back: {}", part.file.name, problem.message),
            ..problem
        })?);
    }
    // each part is right alone, together an alias can follow the change of another one
    let (text, checked) = prove_all(places, changed, &all, &chosen)?;
    Ok(AllPut {
        text,
        checked,
        edits: chosen,
        is_exact: false,
    })
}

/// Prefers a text whose split gives the file byte for byte, then one that gives its data with all comments, and then one
/// that gives its data.
fn best_way(places: &Places, changed: &[ChangedPart], index: usize) -> Result<Vec<Edit>> {
    let Some(part) = changed.get(index) else {
        return Err(no_way());
    };
    let (mut whole, mut good, mut first_problem) = (None, None, None);
    for way in 0..2 * WAY_COUNT {
        let proven = part.edits(places, way).and_then(|edits| {
            let mut alone = vec![Vec::new(); changed.len()];
            if let Some(own) = alone.get_mut(index) {
                own.clone_from(&edits);
            }
            Ok((prove_all(places, changed, &[index], &alone)?.0, edits))
        });
        match proven {
            Ok((text, edits)) => {
                let tree = parse_plain(&text);
                let after = Places::new(&tree);
                let cut = part.cut_from(&after);
                if cut.as_ref() == Some(&part.wanted) {
                    return Ok(edits);
                }
                if whole.is_none() && cut.is_some_and(|cut| part.has_all_of(&cut)) {
                    whole = Some(edits.clone());
                }
                good = good.or(Some(edits));
            }
            Err(problem) if problem.code == "no-way" => {}
            Err(problem) => first_problem = first_problem.or(Some(problem)),
        }
    }
    if part.is_layout_only {
        return Ok(Vec::new());
    }
    whole.or(good).ok_or_else(|| first_problem.unwrap_or_else(no_way))
}

/// Checks that the changed parts hold what their files say, and that everything else is the same.
fn prove_all(
    places: &Places,
    changed: &[ChangedPart],
    wanted: &[usize],
    edits: &[Vec<Edit>],
) -> Result<(String, Checked)> {
    let trees: Vec<_> = changed.iter().map(ChangedPart::value_tree).collect();
    let trees: Vec<_> = trees.iter().map(|text| parse_plain(text)).collect();
    let mut expected = Expected::like(places);
    expected.inner_anchors_move = true;
    for index in wanted {
        let (Some(part), Some(tree)) = (changed.get(*index), trees.get(*index)) else {
            continue;
        };
        expected.replace(part.old, Item::whole(tree));
        if part.file.mark.is_some() {
            continue;
        }
        connect(&mut expected, tree, &part.folded.targets)?;
        let range = part.comment_range(places);
        let gone = places
            .comments_between(range.start as usize, range.end as usize)
            .iter()
            .map(|comment| comment.span);
        expected.drop_comments(places, gone);
        expected.areas.push(range);
        expected.comments.extend(
            tree.comments()
                .map(|comment| tree.raw(comment.span).trim_end_matches([' ', '\t'])),
        );
    }
    expected.prove(places, &edits.concat())
}

/// The ways to put a part back: line by line, or the whole value in one of its ways. Behind them come the same ways with
/// the last comments further to the right.
const WAY_COUNT: usize = 1 + WAYS.len();

impl ChangedPart<'_, '_> {
    /// The new value as a text of its own.
    fn value_tree(&self) -> String {
        if self.file.mark.is_none() {
            self.folded.text.clone()
        } else {
            double_quoted(&self.wanted)
        }
    }

    /// All comments that a part has in the text.
    fn comment_range(&self, places: &Places) -> Span {
        match places.entry_of(self.old) {
            Some(entry) => places.comment_range(&places.entries(entry.owner), entry.index),
            None => places.region(self.file.part.document).span,
        }
    }

    fn edits(&self, places: &Places, way: usize) -> Result<Vec<Edit>> {
        let Some(way) = way.checked_sub(1) else {
            return self.line_edits(places).ok_or_else(no_way);
        };
        if way + 1 >= WAY_COUNT {
            let text = with_deeper_end(&self.folded.text).filter(|_| self.file.mark.is_none());
            return self.whole_edits(places, text.ok_or_else(no_way)?, (way + 1) % WAY_COUNT);
        }
        if self.file.mark.is_some() {
            return self.text_edits(places, way);
        }
        let is_in_brackets = places.tree.parent(self.old).is_some_and(|owner| places.is_flow(owner));
        if is_in_brackets {
            self.flow_edits(places, way)
        } else {
            self.whole_edits(places, self.folded.text.clone(), way)
        }
    }

    fn line_edits(&self, places: &Places) -> Option<Vec<Edit>> {
        if self.file.mark.is_some() {
            return self.text_line_edits(places);
        }
        let cut = self.cut?;
        let tree = parse_plain(&self.folded.text);
        let root = tree.documents().first().and_then(|document| document.root);
        let is_block = root.is_some_and(|root| tree.node(root).style == Style::Block);
        if is_block != places.is_block_collection(self.old) {
            return None;
        }
        merge(places, &cut.pieces, &cut.with_aliases, &self.folded.text)
    }

    /// Changes a text below `|` line by line.
    fn text_line_edits(&self, places: &Places) -> Option<Vec<Edit>> {
        let (text, old) = (places.text, self.old);
        let header = slice(text, places.node(old).span.start as usize, places.header_end(old));
        let (start, end) = (next_line(text, places.header_end(old)), places.end(old));
        if places.node(old).style != Style::Literal
            || header.contains(|mark: char| mark.is_ascii_digit())
            || start >= end
        {
            return None;
        }
        let column = places.node(old).indent as usize;
        let mut pieces = Pieces {
            column,
            ..Pieces::default()
        };
        pieces.add_text_lines(places, start, end);
        merge(places, &pieces, &self.file.part.text, &self.wanted)
    }

    /// Writes a text below `__RAW` in one of the styles, the old one first.
    fn text_edits(&self, places: &Places, way: usize) -> Result<Vec<Edit>> {
        let old = places.node(self.old);
        let is_in_brackets = places.tree.parent(self.old).is_some_and(|owner| places.is_flow(owner));
        let mut styles = if count_breaks(&self.wanted) == 0 || is_in_brackets {
            let plain = crate::write::quoted_if_needed(&self.wanted, crate::write::Spot::Brackets);
            let first = if old.style == Style::Single {
                single_quoted(&self.wanted)
            } else {
                plain
            };
            vec![first, double_quoted(&self.wanted)]
        } else {
            vec![literal(&self.wanted), double_quoted_lines(&self.wanted)]
        };
        if old.style == Style::Double {
            styles.reverse();
        }
        let holds = |written: &&String| {
            let tree = parse_plain(written);
            let root = tree.documents().first().and_then(|document| document.root);
            tree.problems().is_empty() && root.is_some_and(|root| tree.value(root) == self.wanted)
        };
        let Some(written) = styles.iter().find(holds) else {
            let message = "this text has characters that YAML cannot hold";
            return Err(Problem::new("wrong-character", message, "leave them out"));
        };
        let value = adapted_breaks(written, places.newline);
        let way = WAYS.get(way).copied().ok_or_else(no_way)?;
        let mut edits = Put::new(places, self.old).edits(&value, way)?;
        self.end_the_file(places, &value, &mut edits);
        Ok(edits)
    }

    /// Changes a value inside `{ }` or `[ ]`. The comments around it have to be the same.
    fn flow_edits(&self, places: &Places, way: usize) -> Result<Vec<Edit>> {
        let tree = parse_plain(&self.folded.text);
        let value = Places::new(&tree);
        let range = self.comment_range(places);
        let old = places.comments_between(range.start as usize, range.end as usize).iter();
        let mut old: Vec<_> = old.map(|comment| places.comment_text(comment)).collect();
        let mut new: Vec<_> = value
            .comments
            .iter()
            .map(|comment| value.comment_text(comment))
            .collect();
        old.sort_unstable();
        new.sort_unstable();
        if old != new {
            return Err(comment_in_brackets());
        }
        let text = value
            .root(0)
            .map_or("", |root| slice(value.text, value.start(root), value.end(root)));
        let way = WAYS.get(way).copied().ok_or_else(no_way)?;
        Put::new(places, self.old).edits(text, way)
    }

    /// Replaces the value with all comments around it. Comments above the key stay if they are the same.
    fn whole_edits(&self, places: &Places, mut value: String, way: usize) -> Result<Vec<Edit>> {
        let pieces = &self.cut.ok_or_else(no_way)?.pieces;
        let head = pieces.list.get(..pieces.head).unwrap_or_default();
        let mut edits = Vec::new();
        let new_lines: Vec<_> = lines(&value).map(without_break).collect();
        let is_kept = head.len() <= new_lines.len()
            && head
                .iter()
                .zip(&new_lines)
                .all(|(piece, line)| !piece.is_loose && piece.line == *line);
        if is_kept {
            let length: usize = lines(&value).take(head.len()).map(str::len).sum();
            value = value.split_off(length);
        } else {
            for piece in head {
                let source = piece.source;
                edits.push(if piece.is_loose {
                    places.removal(source, 0)
                } else if is_line_start(places.text, source.end as usize) {
                    edit(source.start as usize, source.end as usize, "")
                } else {
                    return Err(no_way());
                });
            }
        }
        check_value(&parse_plain(&value), "")?;
        let range = self.comment_range(places);
        let is_document = places.tree.parent(self.old).is_none();
        let content_end = places.region(self.file.part.document).content_end;
        let mut area_end = places.end(self.old);
        for comment in places.comments_between(area_end, range.end as usize) {
            if is_document && comment.span.start as usize >= content_end {
                edits.push(places.removal(comment.span, 0));
            } else {
                area_end = comment.span.end as usize;
            }
        }
        let way = WAYS.get(way).copied().ok_or_else(no_way)?;
        let put = Put {
            area_end: Some(area_end),
            ..Put::new(places, self.old)
        };
        let mut written = put.edits(&value, way)?;
        self.end_the_file(places, &value, &mut written);
        edits.append(&mut written);
        Ok(edits)
    }

    /// Adds the line break that a block of text needs at the end of a file.
    fn end_the_file(&self, places: &Places, value: &str, edits: &mut [Edit]) {
        let tree = parse_plain(value);
        let value_places = Places::new(&tree);
        let ends_with_text = value_places.root(0).is_some_and(|root| {
            value_places.is_block_text(value_places.last_leaf(root)) && value.ends_with(['\n', '\r'])
        });
        if let Some(last) = edits
            .last_mut()
            .filter(|edit| ends_with_text && edit.span.end as usize == places.text.len())
        {
            last.text.push_str(places.newline);
        }
    }

    /// What a split of the new text gives for this file.
    fn cut_from(&self, after: &Places) -> Option<String> {
        let source = &self.file.part;
        if let Some(mark) = self.file.mark {
            let found = after.tree.find(source.document, &path_of_text(&source.path, mark));
            return found.ok().map(|found| after.tree.value(found.value).into_owned());
        }
        let found = after.tree.find(source.document, &source.path).ok()?;
        let cut = Cutter::new(after).found(source.document, &found);
        cut.ok().map(|cut| cut.text)
    }

    fn has_all_of(&self, cut: &str) -> bool {
        let (wanted, found) = (parse_plain(&self.wanted), parse_plain(cut));
        Expected::like(&Places::new(&wanted)).check(&found).is_ok()
    }
}

/// Moves the comments behind the last item of a list to the right. A list can stand below its key without indentation, and
/// then a comment in the same column would belong to the next key.
fn with_deeper_end(value: &str) -> Option<String> {
    let tree = parse_plain(value);
    let places = Places::new(&tree);
    let list = places.root(0).filter(|root| places.node(*root).kind == Kind::List)?;
    let end = next_line(value, places.end_without_break(list));
    let (before, behind) = value.split_at_checked(end)?;
    let moved: String = lines(behind)
        .map(|line| {
            if line.starts_with('#') {
                format!("  {line}")
            } else {
                line.to_string()
            }
        })
        .collect();
    (moved != behind).then(|| format!("{before}{moved}"))
}

// ---- documents

/// Writes a new document at the end of a stream.
fn add_document(places: &Places, value: &str) -> Result<(String, Checked)> {
    let (text, tree) = (places.text, places.tree);
    let value_tree = parse_plain(value);
    let last = tree.documents().len().saturating_sub(1);
    let is_filled = tree.documents().last().is_some_and(|document| {
        let is_empty = document.root.is_some_and(|root| places.is_absent(root));
        let region = places.region(last).span;
        let has_comment = !places
            .comments_between(region.start as usize, region.end as usize)
            .is_empty();
        is_empty && !has_comment && document.has_start_mark && !document.has_end_mark
    }) && !Places::new(&value_tree).has_directives(0);
    let mut edits: Vec<Edit> = places.closing(last).into_iter().collect();
    // something in front, so that the first line is ---
    let mut stream = String::from(if is_filled { "" } else { " " });
    push_document(&mut stream, value, places.newline)?;
    let start = if text.is_empty() || text.ends_with(['\n', '\r']) {
        ""
    } else {
        places.newline
    };
    let written = if is_filled {
        stream.as_str()
    } else {
        stream.strip_prefix(' ').unwrap_or(&stream)
    };
    edits.push(edit(text.len(), text.len(), format!("{start}{written}")));
    let mut expected = Expected::like(places);
    if is_filled {
        expected.documents.pop();
    }
    expected.documents.push(Item::whole(&value_tree));
    expected.comments.extend(
        value_tree
            .comments()
            .map(|comment| value_tree.raw(comment.span).trim_end_matches([' ', '\t'])),
    );
    expected.areas.push(Span::new(text.len(), text.len()));
    expected.prove(places, &edits)
}

/// Takes a document with its `---` and its comments away.
fn remove_document(places: &Places, number: usize) -> Result<(String, Checked)> {
    let (text, documents) = (places.text, places.tree.documents());
    let region = places.region(number).span;
    if documents.len() < 2 {
        let message = "this is the only document, so nothing would be left";
        return Err(Problem::new("only-document", message, "delete the file instead"));
    }
    let mut end = region.end as usize;
    if let (0, Some(gone), Some(next)) = (number, documents.first(), documents.get(1))
        && !gone.has_start_mark
        && !gone.has_end_mark
        && next.has_start_mark
        && !places.has_directives(1)
        && next.root.is_some_and(|root| !places.is_absent(root))
    {
        // the next document becomes the first one and needs no ---
        let after = places.after_start_mark(1);
        if is_blank_line(text, after) {
            end = next_line(text, after);
        }
    }
    if number == 0 && is_blank_line(text, end) {
        // the line with ... goes as a whole
        end = next_line(text, end);
    }
    let mut expected = Expected::like(places);
    if number < expected.documents.len() {
        expected.documents.remove(number);
    }
    let comments = places.comments_between(region.start as usize, region.end as usize);
    expected.drop_comments(places, comments.iter().map(|comment| comment.span));
    expected.areas.push(Span::new(region.start as usize, end));
    let start = region.start as usize;
    let is_open = start > 0 && !is_line_start(text, start);
    expected.prove(
        places,
        &[edit(
            start,
            end,
            if is_open && end < text.len() {
                places.newline
            } else {
                ""
            },
        )],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    const SITE: &str = "# file\nname: demo\n\nservices: # all\n  # the page\n  web:\n    image:   nginx:1.25   # pinned\n    ports: [\"80:80\", 443]\n\n  db:\n      image: postgres\n      # - below\n\n# end\nvolumes:\n  data:\n";

    /// Splits a text, changes some files, and puts them back. A file with the content `gone` is missing.
    fn back(text: &str, options: &PutBackOptions, changes: &[(&str, &str)]) -> Result<PutBack> {
        let tree = parse(text).valid()?;
        let plan = tree.plan_split(&options.split)?;
        let mut files: Vec<File> = plan
            .files()
            .iter()
            .map(|file| File {
                is_text: file.mark.is_some(),
                ..File::yaml(&file.name, &file.part.text)
            })
            .collect();
        for (name, content) in changes {
            files
                .iter_mut()
                .filter(|file| file.name == *name)
                .for_each(|file| file.text = content.to_string());
            if !files.iter().any(|file| file.name == *name) {
                files.push(File {
                    is_text: !is_yaml_name(name),
                    ..File::yaml(*name, *content)
                });
            }
        }
        files.retain(|file| file.text != "gone");
        tree.put_back(&files, options)
    }

    fn report(back: &PutBack) -> String {
        let parts = back
            .parts
            .iter()
            .map(|part| format!("{:?} {}", part.action, part.name).to_lowercase());
        let notes = back.changed.notes.iter().map(|note| format!("note: {}", note.message));
        parts.chain(notes).collect::<Vec<_>>().join("|")
    }

    #[test]
    fn nothing_is_left_of_the_first_document() {
        let options = PutBackOptions {
            split: SplitOptions {
                by: SplitBy::Document,
                ..Default::default()
            },
            deletes_missing: true,
            ..Default::default()
        };
        for (text, expected) in [
            ("a: 1\n---\nb: 1\n", "b: 1\n"),
            ("a: 1\n...\n---\nb: 1\n", "---\nb: 1\n"),
            ("a: 1\n... # one\n---\nb: 1\n", "---\nb: 1\n"),
            // libyaml refuses a text that starts with ...
            ("a: 1\n...\n...\n---\nb: 1\n", "---\nb: 1\n"),
            ("a: 1\n...\n# one\n...\n# two\nb: 1\n", "# two\nb: 1\n"),
        ] {
            let found = back(text, &options, &[("document-1.yml", "gone")]).unwrap();
            assert_eq!(found.changed.text, expected, "{text:?}");
        }
    }

    #[test]
    fn changed_parts_go_back_to_their_place() {
        let services: Path = "services".parse().unwrap();
        let volumes: Path = "volumes".parse().unwrap();
        let at = |at| PutBackOptions {
            split: SplitOptions {
                at: Some(at),
                ..SplitOptions::default()
            },
            ..Default::default()
        };
        let (services, volumes, whole) = (at(&services), at(&volumes), PutBackOptions::default());
        let folders = ["logs".to_string()];
        let with_folder = PutBackOptions {
            folders: &folders,
            ..whole
        };
        let pattern = PutBackOptions {
            split: SplitOptions {
                name_pattern: Some("x-{key}.yml"),
                ..Default::default()
            },
            ..whole
        };
        let follows = "still has an old value, because an alias in the text follows the change of another part, split again to renew it";
        for (name, text, options, changes, expected, expected_report) in [
            (
                "one value",
                SITE,
                services,
                vec![(
                    "web.yml",
                    "# all\n# the page\nimage:   nginx:1.29   # pinned\nports: [\"80:80\", 443]\n",
                )],
                SITE.replace("1.25", "1.29"),
                "replaced web.yml".to_string(),
            ),
            (
                "aliases outside of the parts",
                "services:\n  web: &w\n    p: 1\n    q: &q 1\n  db: {p: 2}\ncopy: *w\nsame: *q\n",
                services,
                vec![("web.yml", "&w\np: 9\nq: &q 1\n")],
                "services:\n  web: &w\n    p: 9\n    q: &q 1\n  db: {p: 2}\ncopy: *w\nsame: *q\n".to_string(),
                "replaced web.yml|note: the alias *w gets the new value too".to_string(),
            ),
            (
                "one line more",
                SITE,
                services,
                vec![(
                    "web.yml",
                    "# all\n# the page\nimage:   nginx:1.25   # pinned\nuser: 5\nports: [\"80:80\", 443]\n",
                )],
                SITE.replace("pinned\n", "pinned\n    user: 5\n"),
                "replaced web.yml".into(),
            ),
            (
                "one line less",
                SITE,
                services,
                vec![("web.yml", "# all\n# the page\nimage:   nginx:1.25   # pinned\n")],
                SITE.replace("    ports: [\"80:80\", 443]\n", ""),
                "replaced web.yml".into(),
            ),
            (
                "one line more at the end",
                SITE,
                services,
                vec![("db.yml", "image: postgres\n# - below\nuser: 5\n")],
                SITE.replace("# - below\n", "# - below\n      user: 5\n"),
                "replaced db.yml".into(),
            ),
            (
                "comment above the key and value below it",
                SITE,
                services,
                vec![(
                    "web.yml",
                    "# all\n# the site\nimage:   apache   # pinned\nports: [\"80:80\", 443]\n",
                )],
                SITE.replace("the page", "the site").replace("nginx:1.25", "apache"),
                "replaced web.yml".into(),
            ),
            (
                "second comment above the key",
                SITE,
                services,
                vec![(
                    "web.yml",
                    "# all\n# the page\n# of the shop\nimage:   nginx:1.25   # pinned\nports: [\"80:80\", 443]\n",
                )],
                SITE.replace("# the page\n", "# the page\n  # of the shop\n"),
                "replaced web.yml".into(),
            ),
            (
                "new comment above a map",
                SITE,
                services,
                vec![("db.yml", "# data\nimage: postgres\n# - below\n")],
                SITE.replace("  db:\n", "  db:\n      # data\n"),
                "replaced db.yml".into(),
            ),
            (
                "value in place of a map",
                SITE,
                services,
                vec![("db.yml", "none\n")],
                SITE.replace("db:\n      image: postgres\n      # - below\n", "db: none\n"),
                "replaced db.yml".into(),
            ),
            (
                "nothing in place of a map",
                SITE,
                services,
                vec![("db.yml", "")],
                SITE.replace("db:\n      image: postgres\n      # - below\n", "db:\n"),
                "replaced db.yml".into(),
            ),
            (
                "map in place of nothing",
                SITE,
                volumes,
                vec![("data.yml", "driver: local\n")],
                SITE.replace("  data:\n", "  data:\n    driver: local\n"),
                "replaced data.yml".into(),
            ),
            (
                "two parts",
                SITE,
                whole,
                vec![("name.yml", "# file\ntest\n"), ("volumes.yml", "# end\ndata:\nmore:\n")],
                SITE.replace("demo", "test") + "  more:\n",
                "replaced name.yml|replaced volumes.yml".into(),
            ),
            (
                "comment above a single value",
                "a: 1\nb: 2\n",
                whole,
                vec![("b.yml", "# two\n2\n")],
                "a: 1\n# two\nb: 2\n".into(),
                "replaced b.yml".into(),
            ),
            (
                "comment below a single value",
                "a: 1\nb: 2\n",
                whole,
                vec![("a.yml", "1\n# one\n")],
                "a: 1\n  # one\nb: 2\n".into(),
                "replaced a.yml".into(),
            ),
            (
                "blank lines at the ends of a file do not count",
                SITE,
                services,
                vec![("db.yml", "\n\nimage: postgres\n# - below\n\n\n")],
                SITE.into(),
                String::new(),
            ),
            (
                "line breaks of another system do not count",
                SITE,
                services,
                vec![("db.yml", "image: postgres\r\n# - below\r\n")],
                SITE.into(),
                String::new(),
            ),
            (
                "missing line break at the end does not count",
                SITE,
                services,
                vec![("db.yml", "image: postgres\n# - below")],
                SITE.into(),
                String::new(),
            ),
            (
                "mark of a document does not count",
                SITE,
                services,
                vec![("db.yml", "\u{FEFF}---\nimage: postgres\n# - below\n...\n")],
                SITE.into(),
                String::new(),
            ),
            (
                "file with windows line endings",
                "a:\r\n  b: 1\r\n  c: 2\r\n",
                whole,
                vec![("a.yml", "b: 1\nc: 3\n")],
                "a:\r\n  b: 1\r\n  c: 3\r\n".into(),
                "replaced a.yml".into(),
            ),
            (
                "no line break at the end",
                "a: 1\nb:\n  c: 2",
                whole,
                vec![("b.yml", "c: 3\nd: 4\n")],
                "a: 1\nb:\n  c: 3\n  d: 4".into(),
                "replaced b.yml".into(),
            ),
            (
                "lines without a break at the end",
                "a: 1\nb: |\n  x",
                whole,
                vec![("b.yml", "|\n  y\n")],
                "a: 1\nb: |\n  y\n".into(),
                "replaced b.yml".into(),
            ),
            (
                "open end that does not count",
                "a: 1\nb:\n  c: 2\n  d: >-\n    x",
                whole,
                vec![("b.yml", "c: 3\nd: >-\n  x\n")],
                "a: 1\nb:\n  c: 3\n  d: >-\n    x".into(),
                "replaced b.yml".into(),
            ),
            (
                "part that is indented as a whole",
                "a:\n  b: 1\nc: 2\n",
                whole,
                vec![("a.yml", "   b: 1\n   # new\n   d: 3\n"), ("c.yml", "  3\n")],
                "a:\n  b: 1\n  # new\n  d: 3\nc: 3\n".into(),
                "replaced a.yml|replaced c.yml".into(),
            ),
            (
                "odd indentation",
                "a:\n  b: 'x\n y\n   z'\n  c: [1,\n 2]\nd: 1\n",
                whole,
                vec![("a.yml", "b: 'x\ny\n z'\nc: [1,\n3]\n")],
                "a:\n  b: 'x\n y\n   z'\n  c: [1,\n 3]\nd: 1\n".into(),
                "replaced a.yml".into(),
            ),
            (
                "inside braces",
                "{\"a\": 1, \"b\": {\"c\": 2}}\n",
                whole,
                vec![("b.yml", "{\"c\": 3}\n")],
                "{\"a\": 1, \"b\": {\"c\": 3}}\n".into(),
                "replaced b.yml".into(),
            ),
            (
                "map over lines inside braces",
                "{a: 1, b: 2} # c\n",
                whole,
                vec![("a.yml", "x: 1\ny: 2\n")],
                "{a: {x: 1, y: 2}, b: 2} # c\n".into(),
                "replaced a.yml".into(),
            ),
            (
                "list",
                "- a: 1\n  b: 2\n- c # c\n",
                whole,
                vec![("item-1.yml", "a: 1\nb: 3\n"), ("item-2.yml", "# c\nd\n")],
                "- a: 1\n  b: 3\n# c\n- d\n".into(),
                "replaced item-1.yml|replaced item-2.yml".into(),
            ),
            (
                "document",
                "# one\na: 1\n---\nb:   2 # two\nc: 3\n",
                whole,
                vec![("document-2.yml", "b:   2 # two\nc: 4\n")],
                "# one\na: 1\n---\nb:   2 # two\nc: 4\n".into(),
                "replaced document-2.yml".into(),
            ),
            (
                "document on the line of its mark",
                "--- 1\n--- 2\n",
                whole,
                vec![("document-2.yml", "3\n")],
                "--- 1\n--- 3\n".into(),
                "replaced document-2.yml".into(),
            ),
            (
                "text",
                "a.txt:\n  __RAW: |\n    one\n    two\nb: 1\n",
                whole,
                vec![("a.txt", "one\nTWO\nthree\n")],
                "a.txt:\n  __RAW: |\n    one\n    TWO\n    three\nb: 1\n".into(),
                "replaced a.txt".into(),
            ),
            (
                "text with another indentation",
                "a.txt:\n  __RAW: |-\n        one\n        two\nb: 1\n",
                whole,
                vec![("a.txt", "one\nzwei")],
                "a.txt:\n  __RAW: |-\n        one\n        zwei\nb: 1\n".into(),
                "replaced a.txt".into(),
            ),
            (
                "text that ends in another way",
                "a.txt:\n  __RAW: |\n    one\nb: 1\n",
                whole,
                vec![("a.txt", "one")],
                "a.txt:\n  __RAW: one\nb: 1\n".into(),
                "replaced a.txt".into(),
            ),
            (
                "text inside braces",
                "a.txt: {__RAW: 'x'}\n",
                whole,
                vec![("a.txt", "on\n")],
                "a.txt: {__RAW: \"on\\n\"}\n".into(),
                "replaced a.txt".into(),
            ),
            (
                "text in windows line endings",
                "a.txt:\r\n  __RAW: |\r\n    one\r\n",
                whole,
                vec![("a.txt", "two\nthree\n")],
                "a.txt:\r\n  __RAW: |\r\n    two\r\n    three\r\n".into(),
                "replaced a.txt".into(),
            ),
            (
                "new part",
                SITE,
                services,
                vec![("cache.yml", "image: redis\n")],
                SITE.replace("# - below\n", "# - below\n\n  cache:\n    image: redis\n"),
                "added cache.yml".into(),
            ),
            (
                "new part at the end",
                "a:\n  x: 1\nb: 2 # two\n",
                whole,
                vec![("c.yml", "# three\ny:\n- 3\n")],
                "a:\n  x: 1\nb: 2 # two\nc:\n  # three\n  y:\n  - 3\n".into(),
                "added c.yml".into(),
            ),
            (
                "new part below a comment",
                "a: 1\n# - below\n",
                whole,
                vec![("b.yml", "2\n")],
                "a: 1\n# - below\n\nb: 2\n".into(),
                "added b.yml".into(),
            ),
            (
                "new part between file names",
                "a.yml: 1\nb.yml: 2\n",
                whole,
                vec![("c.yml", "3\n")],
                "a.yml: 1\nb.yml: 2\nc.yml: 3\n".into(),
                "added c.yml".into(),
            ),
            (
                "new text between texts",
                "a.txt: {__RAW: x}\n",
                whole,
                vec![("b.txt", "y\n")],
                "a.txt: {__RAW: x}\nb.txt:\n  __RAW: |\n    y\n".into(),
                "added b.txt".into(),
            ),
            (
                "text that is no part",
                "a: 1\n",
                whole,
                vec![("README.md", "y\n")],
                "a: 1\n".into(),
                String::new(),
            ),
            (
                "new part in a folder",
                "conf/:\n  a: 1\nlogs/:\nb: 1\n",
                with_folder,
                vec![("conf/c.yml", "2\n"), ("logs/d.yml", "3\n"), ("x/e.yml", "4\n")],
                "conf/:\n  a: 1\n  c: 2\nlogs/:\n  d: 3\nb: 1\nx/e: 4\n".into(),
                "added conf/c.yml|added logs/d.yml|added x/e.yml".into(),
            ),
            (
                "new part in an empty map",
                "services: {}\nb: 1\n",
                services,
                vec![("web.yml", "image: nginx\n")],
                "services:\n  web:\n    image: nginx\nb: 1\n".into(),
                "added web.yml".into(),
            ),
            (
                "new route",
                "/a: 1\n/a/{id}: 2\n",
                whole,
                vec![("b/{id}.yml", "3\n")],
                "/a: 1\n/a/{id}: 2\n/b/{id}: 3\n".into(),
                "added b/{id}.yml".into(),
            ),
            (
                "new part with a pattern",
                "a: 1\n",
                pattern,
                vec![("x-b.yml", "2\n")],
                "a: 1\nb: 2\n".into(),
                "added x-b.yml".into(),
            ),
            (
                "new items in their order",
                "- 1\n",
                whole,
                vec![
                    ("item-10.yml", "10\n"),
                    ("item-2.yml", "2\n"),
                    ("item-3.yml", "3\n"),
                    ("item-4.yml", "4\n"),
                    ("item-5.yml", "5\n"),
                    ("item-6.yml", "6\n"),
                    ("item-7.yml", "7\n"),
                    ("item-8.yml", "8\n"),
                    ("item-9.yml", "9\n"),
                ],
                "- 1\n- 2\n- 3\n- 4\n- 5\n- 6\n- 7\n- 8\n- 9\n- 10\n".into(),
                (2..=10)
                    .map(|number| format!("added item-{number}.yml"))
                    .collect::<Vec<_>>()
                    .join("|"),
            ),
            (
                "new document",
                "a: 1\n---\nb: |\n  x",
                whole,
                vec![("document-3.yml", "# c\nc: 1\n")],
                "a: 1\n---\nb: |-\n  x\n---\n# c\nc: 1\n".into(),
                "added document-3.yml".into(),
            ),
            (
                "new document in place of an empty one",
                "a: 1\n---\nb: 1\n---\n",
                whole,
                vec![("document-3.yml", "c: 1\n")],
                "a: 1\n---\nb: 1\n---\nc: 1\n".into(),
                "added document-3.yml".into(),
            ),
            (
                "part with another name now",
                "apiVersion: v1\nkind: Pod\nmetadata: {name: a}\n---\napiVersion: v1\nkind: Pod\nmetadata: {name: b}\n",
                whole,
                vec![("pod-a.yml", "apiVersion: v1\nkind: Pod\nmetadata: {name: c}\n")],
                "apiVersion: v1\nkind: Pod\nmetadata: {name: c}\n---\napiVersion: v1\nkind: Pod\nmetadata: {name: b}\n"
                    .into(),
                "replaced pod-a.yml|note: pod-a.yml would get the name pod-c.yml from a split now, rename it".into(),
            ),
            (
                "alias that follows",
                "a: &x\n  k: 1\nb: *x\n",
                whole,
                vec![("a.yml", "&x\nk: 2\n")],
                "a: &x\n  k: 2\nb: *x\n".into(),
                format!("replaced a.yml|note: b.yml {follows}"),
            ),
            (
                "alias that follows in a changed part",
                "a: &x\n  k: 1\nb:\n  m: *x\n  l: 2\n",
                whole,
                vec![("a.yml", "&x\nk: 2\n"), ("b.yml", "m:\n  k: 1\nl: 3\n")],
                "a: &x\n  k: 2\nb:\n  m: *x\n  l: 3\n".into(),
                format!("replaced a.yml|replaced b.yml|note: b.yml {follows}"),
            ),
        ] {
            let result = back(text, &options, &changes).unwrap_or_else(|problem| panic!("{name}: {problem}"));
            assert_eq!(result.changed.text, expected, "{name}");
            assert_eq!(report(&result), expected_report, "{name}");
            if expected_report.contains("note:") {
                continue;
            }
            let again = back(&result.changed.text, &options, &changes).unwrap();
            assert_eq!(
                (again.changed.text.as_str(), again.parts.len()),
                (expected.as_str(), 0),
                "{name}, a second time"
            );
        }
    }

    /// Only the alias whose value really changed is written out.
    #[test]
    fn untouched_aliases_stay() {
        let anchors = "s: &s one\ny: &y [a, b]\nx: &x\n  k: 1\n  m: *y\nz: &z {v: 1}\nt: &t |+\n  one\n\n";
        for (name, part, change, expected) in [
            (
                "a value next to a merge key",
                "<<: *x\nl: 2\n",
                vec![("l: 2", "l: 3")],
                "<<: *x\nl: 3\n",
            ),
            (
                "a value inside a merge key",
                "<<: *x\nl: 2\n",
                vec![("k: 1", "k: 7")],
                "<<:\n  k: 7\n  m: *y\nl: 2\n",
            ),
            (
                "one of two",
                "p: *x\nq: *x\n",
                vec![("q:\n  k: 1", "q:\n  k: 2")],
                "p: *x\nq:\n  k: 2\n  m: *y\n",
            ),
            (
                "one of two on a line",
                "p: [*z, *y]\n",
                vec![("{v: 1}", "{v: 2}")],
                "p: [{v: 2}, *y]\n",
            ),
            (
                "another one on that line",
                "p: [*z, *y]\n",
                vec![("[a, b]", "[a, c]")],
                "p: [*z, [a, c]]\n",
            ),
            (
                "an item in front",
                "- *x\n- *z\n",
                vec![("- k: 1", "- new\n- k: 1")],
                "- new\n- *x\n- *z\n",
            ),
            (
                "an item at the end",
                "- *x\n- *z\n",
                vec![("- {v: 1}\n", "- {v: 1}\n- 5\n")],
                "- *x\n- *z\n- 5\n",
            ),
            (
                "odd spaces stay",
                "p:   *x   # why\nq: 1\n",
                vec![("q: 1", "q: 2")],
                "p:   *x   # why\nq: 2\n",
            ),
            (
                "only the layout",
                "p: *z\nq: 1\n",
                vec![("{v: 1}", "{v:   1}")],
                "p: *z\nq: 1\n",
            ),
            (
                "blanks behind",
                "p: *x  \nq: *t \nr: 1\n",
                vec![("r: 1", "r: 2")],
                "p: *x  \nq: *t \nr: 2\n",
            ),
            (
                "blanks behind a word",
                "p: *s  \nq: 1\n",
                vec![("q: 1", "q: 2")],
                "p: *s  \nq: 2\n",
            ),
            (
                "a comment beside block text",
                "p: *t # why\nq: 1\n",
                vec![("q: 1", "q: 2")],
                "p: *t # why\nq: 2\n",
            ),
            (
                "a comment in it",
                "p: *x\n",
                vec![("k: 1", "k: 1 # new")],
                "p:\n  k: 1 # new\n  m: *y\n",
            ),
        ] {
            let indented = |text: &str| text.lines().map(|line| format!("  {line}\n")).collect::<String>();
            let text = format!("{anchors}part:\n{}", indented(part));
            let tree = parse(&text).valid().unwrap();
            let plan = tree.plan_split(&SplitOptions::default()).unwrap();
            let mut content = plan.files().last().unwrap().part.text.clone();
            for (old, new) in change {
                assert!(content.contains(old), "{name}: {content}");
                content = content.replacen(old, new, 1);
            }
            let result = back(&text, &PutBackOptions::default(), &[("part.yml", &content)])
                .unwrap_or_else(|problem| panic!("{name}: {problem}"));
            assert_eq!(
                result.changed.text,
                format!("{anchors}part:\n{}", indented(expected)),
                "{name}"
            );
            let again = parse(&result.changed.text).valid().unwrap();
            let again = again.plan_split(&SplitOptions::default()).unwrap();
            let (found, wanted) = (parse(&again.files().last().unwrap().part.text), parse(&content));
            Expected::like(&Places::new(&wanted)).check(&found).unwrap();
        }
    }

    /// A list can stand in the column of its key, and then a comment below it looks like one of the next key.
    #[test]
    fn a_comment_at_the_end_of_a_list_stays_with_it() {
        let pod = "spec:\n  containers:\n  - name: web\n  init:\n  - name: wait\n  volumes:\n  - name: data\n";
        let spec: Path = "spec".parse().unwrap();
        for deletes_missing in [false, true] {
            let options = PutBackOptions {
                split: SplitOptions {
                    at: Some(&spec),
                    ..SplitOptions::default()
                },
                deletes_missing,
                ..Default::default()
            };
            let wanted = "- name: web\n# ask Ada\n";
            let gone = if deletes_missing { "gone" } else { "- name: wait\n" };
            let changes = [("containers.yml", wanted), ("init.yml", gone)];
            let back = back(pod, &options, &changes).unwrap();
            let init = if deletes_missing {
                ""
            } else {
                "  init:\n  - name: wait\n"
            };
            let expected =
                format!("spec:\n  containers:\n  - name: web\n    # ask Ada\n{init}  volumes:\n  - name: data\n");
            assert_eq!(back.changed.text, expected);
            let tree = parse_plain(&expected);
            let again = tree.plan_split(&options.split).unwrap();
            assert_eq!(again.files()[0].part.text, "- name: web\n  # ask Ada\n");
            let files: Vec<_> = again
                .files()
                .iter()
                .map(|file| File::yaml(&file.name, file.part.text.replace("  # ask", "# ask")))
                .collect();
            let second = tree.put_back(&files, &options).unwrap();
            assert!(second.parts.is_empty() && second.changed.text == expected);
        }
    }

    #[test]
    fn missing_parts_are_deleted_if_somebody_asks_for_it() {
        let services: Path = "services".parse().unwrap();
        let services = SplitOptions {
            at: Some(&services),
            ..SplitOptions::default()
        };
        let whole = SplitOptions::default();
        let renumbered = "note: the parts have other numbers in their names now, split again to get the new names";
        let conf = ["conf/".to_string()];
        for (name, text, split, gone, folders, expected, expected_report) in [
            (
                "one part",
                SITE,
                services,
                vec!["db.yml"],
                &[][..],
                SITE.replace("\n  db:\n      image: postgres\n      # - below\n", ""),
                "removed db.yml".to_string(),
            ),
            (
                "part with the comment beside the key",
                SITE,
                services,
                vec!["web.yml"],
                &[],
                "# file\nname: demo\n\nservices:\n  db:\n      image: postgres\n      # - below\n\n# end\nvolumes:\n  data:\n".into(),
                "removed web.yml".into(),
            ),
            (
                "items",
                "- 1\n- 2\n- 3\n- 4\n",
                whole,
                vec!["item-1.yml", "item-3.yml"],
                &[],
                "- 2\n- 4\n".into(),
                format!("removed item-1.yml|removed item-3.yml|{renumbered}"),
            ),
            (
                "first document",
                "a: 1\n---\nb: 1\n",
                whole,
                vec!["document-1.yml"],
                &[],
                "b: 1\n".into(),
                format!("removed document-1.yml|note: only one document is left|{renumbered}"),
            ),
            (
                "last document",
                "a: 1\n---\n# c\nb: 1\n",
                whole,
                vec!["document-2.yml"],
                &[],
                "a: 1\n".into(),
                "removed document-2.yml|note: only one document is left".into(),
            ),
            (
                "document between others",
                "a: 1\n---\nb: 1\n---\nc: 1\n",
                whole,
                vec!["document-2.yml"],
                &[],
                "a: 1\n---\nc: 1\n".into(),
                format!("removed document-2.yml|{renumbered}"),
            ),
            ("folder", "a: 1\nlogs/:\n", whole, vec![], &[], "a: 1\n".into(), "removed logs/".into()),
            (
                "last file of a folder",
                "a: 1\nconf/:\n  b: 2\n",
                whole,
                vec!["conf/b.yml"],
                &[],
                "a: 1\n".into(),
                "removed conf/b.yml|removed conf/".into(),
            ),
            (
                "last file of a folder that stays",
                "a: 1\nconf/:\n  b: 2\n",
                whole,
                vec!["conf/b.yml"],
                &conf,
                "a: 1\nconf/: {}\n".into(),
                "removed conf/b.yml".into(),
            ),
        ] {
            let changes: Vec<_> = gone.iter().map(|name| (*name, "gone")).collect();
            let options = PutBackOptions { split, folders, deletes_missing: false };
            assert_eq!(back(text, &options, &changes).unwrap_err().code, "missing-parts", "{name}");
            let result = back(text, &PutBackOptions { deletes_missing: true, ..options }, &changes);
            let result = result.unwrap_or_else(|problem| panic!("{name}: {problem}"));
            assert_eq!((result.changed.text.as_str(), report(&result)), (expected.as_str(), expected_report), "{name}");
        }
    }

    #[test]
    fn a_text_and_a_new_part_never_share_a_key() {
        let options = PutBackOptions::default();
        for (text, changes, expected) in [
            (
                "a: 1\nrun:\n  __RAW: x\n",
                vec![("run.yml", "2\n")],
                "a: 1\nrun:\n  __RAW: x\nrun.yml: 2\n",
            ),
            (
                "a: 1\nb: 1\nc:\n  __RAW: x\n",
                vec![("d", "y"), ("d.yml", "2\n")],
                "a: 1\nb: 1\nc:\n  __RAW: x\nd:\n  __RAW: |-\n    y\nd.yml: 2\n",
            ),
        ] {
            assert_eq!(back(text, &options, &changes).unwrap().changed.text, expected);
        }
    }

    #[test]
    fn what_cannot_go_back_is_explained() {
        let import = |_: &str| Ok("content".to_string());
        let c: Path = "c".parse().unwrap();
        let whole = SplitOptions::default();
        for (name, text, split, changes, expected) in [
            (
                "missing part",
                "a: 1\nb: 2\n",
                whole,
                vec![("a.yml", "gone")],
                "the part a.yml is missing",
            ),
            (
                "missing parts",
                "a: 1\nb: 2\nc: 3\n",
                whole,
                vec![("a.yml", "gone"), ("c.yml", "gone")],
                "2 parts are missing: a.yml, c.yml",
            ),
            (
                "another folder",
                "a: 1\nb: 2\n",
                whole,
                vec![("a.yml", "gone"), ("b.yml", "gone"), ("c.yml", "1\n")],
                "not one of the parts is there, the first would be a.yml",
            ),
            ("no YAML", "a: 1\n", whole, vec![("a.yml", "b: c: d\n")], "a.yml: "),
            (
                "several documents",
                "a: 1\n",
                whole,
                vec![("a.yml", "1\n---\n2\n")],
                "a.yml: the text has several documents",
            ),
            (
                "lost anchor",
                "a: &x 1\nb: 2\nc: *x\n",
                whole,
                vec![("a.yml", "2\n")],
                "a.yml: the anchor &x is gone, but line 3 uses it",
            ),
            (
                "alias from another part",
                "a: &x 1\nb: 2\n",
                whole,
                vec![("b.yml", "*x\n")],
                "b.yml: the alias \"*x\" has no anchor before it",
            ),
            (
                "text of another file",
                "a: {__IMPORT: x}\n",
                SplitOptions {
                    import: Some(&import),
                    ..whole
                },
                vec![("a", "other")],
                "comes from another file (__IMPORT)",
            ),
            (
                "new object with another name",
                "apiVersion: v1\nkind: A\nmetadata: {name: x}\n---\na: 1\n",
                whole,
                vec![("new.yml", "apiVersion: v1\nkind: A\nmetadata: {name: y}\n")],
                "the new file new.yml would get the name a-y.yml from a split",
            ),
            (
                "new item with another name",
                "- 1\n",
                whole,
                vec![("new.yml", "2\n")],
                "would get the name item-2.yml",
            ),
            (
                "same name twice",
                "a: 1\n",
                whole,
                vec![("A.yml", "2\n")],
                "give the same file",
            ),
            (
                "pattern without the key",
                "a: {b: 1}\n",
                SplitOptions {
                    name_pattern: Some("{b}.yml"),
                    ..whole
                },
                vec![("2.yml", "b: 2\n")],
                "its key cannot be known from its name and the pattern {b}.yml",
            ),
            (
                "pattern that changed the keys",
                "/a: 1\n",
                SplitOptions {
                    name_pattern: Some("{key}.yml"),
                    ..whole
                },
                vec![("-b.yml", "2\n")],
                "its key cannot be known",
            ),
            (
                "through an alias",
                "a: &x {b: 1}\nc: *x\n",
                SplitOptions { at: Some(&c), ..whole },
                vec![("b.yml", "2\n")],
                "change it at the anchor &x on line 1",
            ),
            (
                "folder through an alias",
                "a: &x {b: 1}\nc/: *x\n",
                whole,
                vec![("c/b.yml", "2\n")],
                "change it at the anchor &x on line 1",
            ),
            (
                "comment inside braces",
                "{a: 1}\n",
                whole,
                vec![("a.yml", "# c\n1\n")],
                "a comment cannot stand around a value inside",
            ),
        ] {
            let problem = back(
                text,
                &PutBackOptions {
                    split,
                    ..Default::default()
                },
                &changes,
            )
            .unwrap_err()
            .to_string();
            assert!(problem.contains(expected), "{name}: {problem}");
        }
    }
}
