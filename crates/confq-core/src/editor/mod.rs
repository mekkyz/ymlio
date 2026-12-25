//! Sets values and adds entries.

mod hidden;
mod kept_aliases;
mod new_entry;
mod new_value;
mod same_comments;
mod same_form;
#[cfg(test)]
mod tests;
mod together;
pub(crate) mod unsaid;
mod words;

pub(crate) use new_entry::{
    NewEntry, comma_after, common_break, entry_text, flow_pieces, has_blank_lines, insert, json_text,
    pieces_in_brackets,
};
pub use new_value::is_text_with_lines;
pub(crate) use new_value::{adapted_breaks, as_json, check_value, in_file_form, other_number_note};
pub(crate) use together::{Moves, TruePath};

use crate::anchors::Unreadable;
use crate::change::{Action, Change, Changed, Edit};
use crate::delete;
use crate::edit_text;
use crate::entries::Places;
use crate::expected::{Checked, Expected, Item, OTHER_ALIAS};
use crate::find::Found;
use crate::json_comments;
use crate::lines::{line_end, slice};
use crate::parser::{Json, Options, Templates, parse_json, parse_with};
use crate::path::{Path, Position, Step};
use crate::problem::{Advice, Note, Problem, Result};
use crate::program::PROGRAM;
use crate::proof::Proof;
use crate::put::{Put, Value, Way, first_possible, with_value};
use crate::put_back::document::{own_lines, remove_lines};
use crate::second_opinion::SecondOpinion;
use crate::settings::{self, Settings};
use crate::template::{self, has_helm_action};
use crate::text::{Lines, Span, shown_name};
use crate::toml;
use crate::tree::{Comment, Kind, NodeId, Syntax, Tree};
use crate::write::parse_value;
use hidden::hidden_notes;
use new_entry::{first_in_document, wrapped};
use new_value::{Given, is_given_as_text, new_value, quoted_braces};
use same_comments::with_same_comments;
use same_form::in_same_form;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use unsaid::QuotedKeys;

/// How the text of a new value is read.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ReadAs {
    /// As text if the old value is text, otherwise as YAML. `!Ref b` in place of `!Ref a` is YAML too.
    #[default]
    LikeBefore,
    /// As text, every character counts.
    Text,
    /// As YAML, such as `8080`, `"8080"` or `[a, b]`.
    Yaml,
}

/// Options for [`Editor::set`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct SetOptions {
    /// How the new value is read.
    pub read_as: ReadAs,
    /// Also creates missing parents, not only the last key.
    pub creates_path: bool,
}

/// Changes a text in steps and proves the result. A step that fails changes nothing.
#[derive(Clone, Debug)]
pub struct Editor<'t> {
    original: &'t Tree<'t>,
    text: String,
    moves: Moves<'t>,
    changes: Vec<Change>,
    notes: Vec<Note>,
    checked: Checked,
    /// `None` after a step of another kind.
    sets: Option<Vec<SetStep>>,
}

/// A problem comes with the number of its document.
pub(crate) type InDocument<T> = std::result::Result<T, (usize, Problem)>;

#[derive(Clone, Debug)]
struct SetStep {
    places: Vec<(usize, Path)>,
    /// One for all places, or one for each.
    values: Vec<String>,
    options: SetOptions,
}

impl SetStep {
    fn without(&self, left_out: &HashSet<&(usize, Path)>) -> SetStep {
        let is_left = |place: &(usize, Path)| !left_out.contains(place);
        let values = self.values.iter().zip(&self.places);
        let values = values.filter(|(_, place)| self.values.len() == 1 || is_left(place));
        SetStep {
            values: values.map(|(value, _)| value.clone()).collect(),
            places: self.places.iter().filter(|place| is_left(place)).cloned().collect(),
            options: self.options,
        }
    }
}

pub(crate) struct Done {
    pub(crate) text: String,
    pub(crate) checked: Checked,
    pub(crate) changes: Vec<Change>,
    pub(crate) notes: Vec<Note>,
}

impl<'t> Editor<'t> {
    /// Fails if the text has mistakes.
    pub fn new(tree: &'t Tree<'t>) -> Result<Editor<'t>> {
        tree.check()?;
        Ok(Editor::of(tree))
    }

    fn of(original: &'t Tree<'t>) -> Editor<'t> {
        Editor {
            original,
            text: original.text().to_string(),
            moves: Moves::of(original.text()),
            changes: Vec::new(),
            notes: Vec::new(),
            checked: Checked::default(),
            sets: Some(Vec::new()),
        }
    }

    /// The text after all steps so far.
    pub fn text(&self) -> &str {
        &self.text
    }

    fn syntax(&self) -> Syntax {
        self.original.syntax
    }

    /// The tree of [`Editor::text`].
    fn tree(&self) -> Cow<'_, Tree<'_>> {
        read_if_new(&self.text, self.original)
    }

    /// Sets a value. A missing last key is added to its map, and `[+]` appends to a list.
    pub fn set(&mut self, document: usize, path: &Path, value: &str, options: SetOptions) -> Result<&mut Self> {
        self.set_in_documents(&[(document, path.clone())], value, options)
            .map_err(|(_, problem)| problem)
    }

    fn given<'v>(&self, value: &'v str) -> Given<'v> {
        let quoted =
            quoted_braces(value).filter(|_| !self.original.is_template() && !has_helm_action(self.original.text()));
        Given { text: value, quoted }
    }

    /// Deletes an entry with its adjacent comments. An emptied collection becomes `{}` or `[]`.
    pub fn delete(&mut self, document: usize, path: &Path) -> Result<&mut Self> {
        if self.original.dialect().is_some() || self.settings().is_some() {
            let done = self.delete_in_documents(&[(document, path.clone())]);
            return done.map_err(|(_, problem)| problem);
        }
        self.step(|places| delete::delete(places, document, path))
    }

    /// Deletes the entry on a line, also if its map has the same key twice. Lines and columns count from 1.
    pub fn delete_on_line(&mut self, line: usize, column: Option<usize>) -> Result<&mut Self> {
        if let Some(settings) = self.settings() {
            let delete = |text: &str, _, _: &Path| settings::delete_on_line(settings, text, line);
            let done = self.step_in_lines(&[(0, Path::default())], delete);
            return done.map_err(|(_, problem)| problem);
        }
        self.step(|places| delete::delete_on_line(places, line, column))
    }

    /// True if a comment had to go, because the text above would take it in. Another order of the steps can keep it.
    pub fn has_lost_comment(&self) -> bool {
        self.notes.iter().any(|note| note.message.contains(delete::TAKEN_IN))
    }

    /// Replaces a value by the edited text from [`Tree::edit_text`]. Lines that were not edited stay the same.
    pub fn replace(&mut self, document: usize, path: &Path, edited: &str) -> Result<&mut Self> {
        self.step(|places| edit_text::replace(places, document, path, edited))
    }

    pub(crate) fn step(&mut self, change: impl FnOnce(&Places) -> Result<Done>) -> Result<&mut Self> {
        self.step_in_documents(|places| change(places).map_err(|problem| (0, problem)))
            .map_err(|(_, problem)| problem)
    }

    pub(crate) fn is_toml(&self) -> bool {
        self.original.is_toml()
    }

    pub(crate) fn settings(&self) -> Option<Settings> {
        self.original.settings()
    }

    /// For all changes that only know YAML and JSON.
    pub(super) fn refuse_other_languages(&self) -> Result<()> {
        let language = match (self.original.dialect(), self.settings()) {
            (Some(dialect), _) => dialect.name(),
            (None, Some(settings)) => settings.language(),
            (None, None) => return Ok(()),
        };
        let message = format!("this change is only possible in YAML and JSON, and this is {language}");
        Err(Problem::new("only-yaml", message, ""))
    }

    /// The same if a problem comes with the number of its document.
    pub(crate) fn step_in_documents(
        &mut self,
        change: impl FnOnce(&Places) -> InDocument<Done>,
    ) -> InDocument<&mut Self> {
        self.refuse_other_languages().map_err(|problem| (0, problem))?;
        let tree = self.tree();
        let done = change(&Places::new(&tree).with_moves(&self.moves));
        let mut done = done.map_err(|(document, problem)| (document, self.moves.true_problem(problem)))?;
        self.write(&mut done);
        self.changes.extend(done.changes);
        self.notes.extend(done.notes);
        self.sets = None;
        Ok(self)
    }

    pub(crate) fn quoted_keys(&self) -> QuotedKeys {
        QuotedKeys::of(&self.tree())
    }

    /// The step of a patch. Whether its new keys `<<` stay is known only after the last one.
    pub(crate) fn step_with_keys(
        &mut self,
        keys: &mut QuotedKeys,
        brings_new: bool,
        change: impl FnOnce(&Places) -> Result<Done>,
    ) -> Result<()> {
        let (text, count) = (self.text.clone(), self.changes.len());
        self.step(change)?;
        let [before, after] = [&text, &self.text].map(|text| read_again(text, self.syntax()));
        keys.follow(
            &before,
            &after,
            self.changes.get(count..).unwrap_or_default(),
            brings_new,
        );
        Ok(())
    }

    pub(crate) fn name_quoted_keys(&mut self, keys: &QuotedKeys) {
        let notes = keys.notes(&self.tree(), &self.moves);
        self.notes.extend(notes);
    }

    /// One place after the other. After a problem, nothing is changed.
    pub(crate) fn step_in_lines(
        &mut self,
        places: &[(usize, Path)],
        change: impl Fn(&str, usize, &Path) -> Result<Done>,
    ) -> InDocument<&mut Self> {
        let before = self.clone();
        for (number, (document, path)) in places.iter().enumerate() {
            match change(&self.text, number, path) {
                Ok(mut done) => {
                    self.write(&mut done);
                    self.changes.extend(done.changes);
                    self.notes.extend(done.notes);
                }
                Err(problem) => {
                    let problem = self.moves.true_problem(problem);
                    *self = before;
                    return Err((*document, problem));
                }
            }
        }
        Ok(self)
    }

    /// Deletes a whole document with the comments in it. One at the top can be about the whole text and stays.
    pub fn delete_document(&mut self, document: usize) -> Result<&mut Self> {
        self.step(|places| {
            if places.tree.is_template() {
                let message = "a document of a template cannot be deleted, because its actions can lead out of it";
                return Err(Problem::new(
                    "template-action",
                    message,
                    "delete its lines in your editor",
                ));
            }
            let own = own_lines(places, document);
            let gone = |span: &Span| places.comments_between(span.start as usize, span.end as usize);
            let gone: Vec<Comment> = own.spans.iter().flat_map(gone).copied().collect();
            let top = own.keeps_top.then(delete::note_top);
            let around = delete::note_around(places, document, &gone, "the document");
            let (text, checked) = remove_lines(places, document, &own.spans)?;
            Ok(Done {
                text,
                checked,
                changes: vec![Change {
                    document,
                    path: Path::default(),
                    action: Action::Delete,
                }],
                notes: top.into_iter().chain(around).collect(),
            })
        })
    }

    /// Checks the result with the second parser.
    pub fn finish(self) -> Result<Changed> {
        if let Some(dialect) = self.original.dialect() {
            let before = self.original.text();
            return toml::finish(dialect, before, self.text, self.checked, self.changes, self.notes);
        }
        if self.settings().is_some() {
            return Ok(Changed {
                proof: Proof::known(self.checked, SecondOpinion::NotAsked),
                text: self.text,
                changes: self.changes,
                notes: self.notes,
            });
        }
        let (before, after) = (self.original, read_if_new(&self.text, self.original));
        self.check_lines(&after)?;
        json_comments::check(before, &self.text, &self.changes)?;
        let proof = Proof::of(self.checked, &[before], &after)?;
        let mut notes = self.notes;
        let replaced = self.changes.iter();
        let replaced = replaced.filter(|change| matches!(change.action, Action::Replace(_)));
        let replaced: HashSet<_> = replaced.map(|change| (change.document, change.path.clone())).collect();
        let spans = replaced.iter().filter_map(|(document, path)| {
            let found = before.find(*document, path).ok()?;
            Some(before.node(found.value).span.range())
        });
        let spans: Vec<_> = spans.collect();
        // it takes a moment to look for a place
        let can_be_lost = |note: &Note| {
            let place = note.place;
            place.is_some_and(|place| spans.iter().any(|span| span.contains(&place.offset)))
        };
        notes.retain(|note| !(can_be_lost(note) && is_about_lost_alias(note, before, &after, &replaced)));
        notes.extend(hidden_notes(before, &after));
        notes.extend(proof.note());
        notes.extend(unsaid::circle_notes(before, &after));
        Ok(Changed {
            text: self.text,
            changes: self.changes,
            notes,
            proof,
        })
    }
}

impl Editor<'_> {
    /// Without the ending `.jsonl`, only a map or a list on the first line says that the lines are documents.
    fn check_lines(&self, after: &Tree) -> Result<()> {
        if !self.original.is_json_lines() || self.original.json() == Json::Lines {
            return Ok(());
        }
        let again = self.original.read_again(&self.text);
        if again.problems().is_empty() && again.documents().len() == after.documents().len() {
            return Ok(());
        }
        let message =
            format!("{PROGRAM} could not read this file any more, because its first line would be no map and no list");
        Err(Problem::new(
            "not-json",
            message,
            "give the file the ending .jsonl first",
        ))
    }
}

/// True if a later step put a value of its own in place of the alias.
fn is_about_lost_alias(note: &Note, before: &Tree, after: &Tree, replaced: &HashSet<(usize, Path)>) -> bool {
    let Some(place) = note.place.filter(|_| note.message.ends_with(FOLLOWS_ANCHOR)) else {
        return false;
    };
    let is_alias = |tree: &Tree, document, path: &Path| {
        let found = tree.find(document, path);
        found.is_ok_and(|found| tree.node(found.value).kind == Kind::Alias)
    };
    let Ok((document, path)) = before.locate_line(place.line, Some(place.column)) else {
        return false;
    };
    let around = |path: &Path| path.split_last().map(|(around, _)| around);
    let is_replaced =
        || std::iter::successors(Some(path.clone()), around).any(|path| replaced.contains(&(document, path)));
    is_alias(before, document, &path) && !is_alias(after, document, &path) && is_replaced()
}

/// Reads the text only if it is not the one that this tree was read from.
fn read_if_new<'text>(text: &'text str, original: &'text Tree<'text>) -> Cow<'text, Tree<'text>> {
    if text == original.text() {
        return Cow::Borrowed(original);
    }
    let mut tree = read_again(text, original.syntax);
    tree.json = original.json;
    Cow::Owned(tree)
}

pub(crate) fn read_again(text: &str, syntax: Syntax) -> Tree<'_> {
    let templates = if syntax == Syntax::Template {
        Templates::Always
    } else {
        Templates::Never
    };
    let options = Options {
        templates,
        ..Options::default()
    };
    match syntax {
        Syntax::Yaml | Syntax::Template => parse_with(text, options),
        Syntax::Toml => toml::parse_toml(text),
        Syntax::Hcl(hcl) => toml::Dialect::Hcl(hcl).parse(text),
        Syntax::Settings(settings) => settings::parse_settings(text, settings),
        Syntax::Json | Syntax::Json5 | Syntax::JsonLines => parse_json(text, syntax, options),
    }
}

/// Returns the first way that changes nothing else.
pub(crate) fn first_proven(
    places: &Places,
    expected: &Expected,
    edits: impl Fn(Way) -> Result<Vec<Edit>>,
) -> Result<(String, Checked)> {
    first_possible(|way| expected.prove(places, &edits(way)?))
}

fn is_only_blanks(line: &str) -> bool {
    line.bytes().all(|byte| matches!(byte, b' ' | b'\t'))
}

/// Adds the line break that block text needs at the end of a file.
pub(crate) fn with_last_break(places: &Places, value: &str, mut edits: Vec<Edit>) -> Vec<Edit> {
    let tree = parse_value(value, places.tree.syntax);
    let value_places = Places::new(&tree);
    let ends_with_text = value_places
        .root(0)
        .is_some_and(|root| value_places.is_block_text(value_places.last_leaf(root)));
    if let Some(last) = edits.last_mut()
        && last.span.end as usize == places.text.len()
        && ends_with_text
        && is_only_blanks(value.rsplit(['\n', '\r']).next().unwrap_or_default())
    {
        last.text.push_str(places.newline);
    }
    edits
}

pub(crate) fn put_value(places: &Places, old: NodeId, value: &str) -> Result<(String, Checked)> {
    let tree = parse_value(value, places.tree.syntax);
    let new = Places::new(&tree);
    let expected = |replaced: &[Span]| {
        let mut expected = Expected::like(places);
        expected.replace(old, Item::whole(&tree));
        let inside = places.comments_between(places.start(old), places.end(old));
        let header = places.header_comments(old).len();
        let inside = inside.iter().skip(header).map(|comment| comment.span);
        expected.drop_comments(places, inside.chain(replaced.iter().copied()));
        expected.comments.extend(tree.comment_texts());
        expected
    };
    let has_comments = !new.comments.is_empty();
    let with_same = |also_below| {
        let root = new.root(0).filter(|_| has_comments);
        root.and_then(|root| with_same_comments(places, old, &new, root, also_below))
    };
    let plain = (Put::new(places, old), Vec::new());
    for (put, same) in [with_same(true), Some(plain)].into_iter().flatten() {
        if put.has_text(&Value::new(&new))
            && let Ok(done) = expected(&same).prove(places, &[])
        {
            return Ok(done);
        }
    }
    // a comment behind the new value takes the place of the one behind the old value
    let root = new.root(0).filter(|_| new.comments.len() == 1);
    let both = comment_behind(places, old).zip(root.and_then(|root| Some((root, comment_behind(&new, root)?))));
    if let Some((old_comment, (root, new_comment))) = both {
        let span = old_comment.span;
        let bare = slice(value, new.start(root), new.end(root));
        let done = first_proven(places, &expected(&[span]), |way| {
            let mut edits = Put::new(places, old).edits(bare, way)?;
            let text = tree.raw(new_comment.span).to_string();
            edits.push(Edit { span, text });
            Ok(edits)
        });
        if done.is_ok() {
            return done;
        }
    }
    for (put, same) in [with_same(true), with_same(false)].into_iter().flatten() {
        let rest = slice(
            places.text,
            line_end(places.text, places.end_without_break(old)),
            places.text.len(),
        );
        let done = first_proven(places, &expected(&same), |way| put_edits(&put, value, way));
        // the lines below stay as they are, also the comments that are the same
        if let Ok((text, checked)) = done
            && text.ends_with(rest)
        {
            return Ok((text, checked));
        }
    }
    first_proven(places, &expected(&[]), |way| {
        put_edits(&Put::new(places, old), value, way)
    })
}

fn prove_change(places: &Places, old: NodeId, value: &str, change: Edit) -> Result<(String, Checked)> {
    let tree = parse_value(value, places.tree.syntax);
    let mut expected = Expected::like(places);
    expected.replace(old, Item::whole(&tree));
    expected.prove(places, &[change])
}

/// The comment on the last line of a value outside of brackets.
fn comment_behind<'p>(places: &'p Places, id: NodeId) -> Option<&'p Comment> {
    let has_own_lines = places.is_block_collection(id) || places.is_block_text(id);
    if has_own_lines || places.is_absent(id) || places.is_in_brackets(id) {
        return None;
    }
    let end = places.end(id);
    places.comments_between(end, line_end(places.text, end)).first()
}

pub(crate) fn put_edits(put: &Put, value: &str, way: Way) -> Result<Vec<Edit>> {
    let edits = put.edits(value, way)?;
    with_value((value, put.places.tree.syntax), way, false, |value| {
        Ok(with_last_break(put.places, value.places.text, edits.clone()))
    })
    .or(Ok(edits))
}

pub(crate) fn set(places: &Places, document: usize, path: &Path, value: &Given, options: SetOptions) -> Result<Done> {
    let done = set_given(places, document, path, value, options);
    let loses_map = |done: &Done| {
        let after = read_again(&done.text, places.tree.syntax);
        after.lost_map(&Unreadable::of(&[places.tree])).is_some()
    };
    if value.quoted.is_some() && done.as_ref().map_or(true, loses_map) {
        // a merge key needs a map, and in brackets a text needs a blank behind the colon
        return set_given(places, document, path, &value.text.into(), options);
    }
    done
}

fn set_given(places: &Places, document: usize, path: &Path, value: &Given, options: SetOptions) -> Result<Done> {
    template::check_new_text(places, value.text)?;
    let gap = match places.tree.find(document, path) {
        Ok(_) => None,
        Err(problem) => Some(find_gap(places, document, path, problem)?),
    };
    let Some(gap) = gap else {
        let found = template::target(places, document, path)?;
        if has_text(places, found.value, value.text, options.read_as) {
            return keep_text(places, document, path, found.value, value, options.read_as);
        }
        return set_existing(places, document, path, &found, value, options.read_as);
    };
    let missing = path.steps().get(gap.depth..).unwrap_or_default();
    let here: Path = path.steps().iter().take(gap.depth + 1).cloned().collect();
    if missing.len() > 1 && !options.creates_path {
        let message = format!("{}. The rest of the path is missing too", gap.problem.message);
        return Err(Problem {
            code: "missing-steps",
            message,
            ..gap.problem
        });
    }
    let (mut content, mut notes) = new_value(places, None, gap.collection, value, options.read_as)?;
    if missing.iter().any(|step| step.as_key() == Some("<<")) {
        notes.push(unsaid::quoted_merge_key(places, gap.collection));
    }
    for step in missing.iter().skip(1).rev() {
        content = wrapped(places, document, step, &content).map_err(|problem| problem.during(path))?;
    }
    let Some(step) = missing.first() else {
        return Err(gap.problem);
    };
    let key = step_key(step, gap.collection.map(|id| places.node(id).kind))?;
    let new_key = key.clone();
    let entry = NewEntry { key, value: content };
    let written_value = entry.value.clone();
    let number = gap.collection.map_or(0, |id| places.tree.children(id).count());
    let (text, checked) = match gap.collection {
        Some(collection) => {
            template::check_collection(
                places,
                collection,
                &path.steps().iter().take(gap.depth).cloned().collect(),
            )?;
            insert(places, collection, &[entry], false)
        }
        None => {
            template::check_empty(places)?;
            first_in_document(places, &entry)
        }
    }
    .map_err(|problem| problem.during(format!("{path} cannot be added")))?;
    if new_key.is_some() {
        notes.insert(0, Note::new(format!("{} is a new key", places.true_path.of(&here))));
    }
    notes.extend(
        gap.collection
            .into_iter()
            .flat_map(|id| alias_notes(places, id, new_key.as_deref())),
    );
    let path = if new_key.is_some() {
        here
    } else {
        path.steps()
            .iter()
            .take(gap.depth)
            .cloned()
            .chain([Step::Index(number)])
            .collect()
    };
    let changes = vec![Change {
        document,
        path,
        action: Action::Add(written_value),
    }];
    Ok(Done {
        text,
        checked,
        changes,
        notes,
    })
}

/// The first step of a path that does not exist.
struct Gap {
    /// Where the entry can be added, `None` for a text without a document.
    collection: Option<NodeId>,
    depth: usize,
    problem: Problem,
}

fn find_gap(places: &Places, document: usize, path: &Path, problem: Problem) -> Result<Gap> {
    if problem.code == "no-such-document" {
        let is_empty = places.tree.documents().is_empty() && document == 0 && !path.is_empty();
        return if is_empty {
            Ok(Gap {
                collection: None,
                depth: 0,
                problem,
            })
        } else {
            Err(problem)
        };
    }
    let part = |depth: usize| -> Path { path.steps().iter().take(depth).cloned().collect() };
    for (depth, step) in path.steps().iter().enumerate() {
        let Err(problem) = places.tree.find(document, &part(depth + 1)) else {
            continue;
        };
        let around = places.tree.find(document, &part(depth))?;
        let collection = places.tree.resolve(around.value)?;
        let is_empty = places.tree.is_tagged(collection, "null") && !places.node(collection).has_action;
        let can_be_added = match problem.code {
            "no-such-key" => true,
            "no-such-item" => step.as_position() == Some(Position::End),
            "not-a-map" => is_empty && (step.as_key().is_some() || step.as_position() == Some(Position::End)),
            "not-a-list" => is_empty && step.as_position() == Some(Position::End),
            _ => false,
        };
        if !can_be_added {
            return Err(problem);
        }
        if let Some(alias) = around.alias.or((collection != around.value).then_some(around.value)) {
            return Err(template::comes_from_alias(places, alias, &part(depth)));
        }
        return Ok(Gap {
            collection: Some(collection),
            depth,
            problem,
        });
    }
    Err(problem)
}

/// `None` for a list item.
fn step_key(step: &Step, around: Option<Kind>) -> Result<Option<String>> {
    if around != Some(Kind::Map) && step.as_position() == Some(Position::End) {
        return Ok(None);
    }
    match (step, step.as_key()) {
        (_, Some(key)) => Ok(Some(key.to_string())),
        (Step::Index(index), _) => {
            let message = format!("a new list starts with [+] and not with [{index}]");
            Err(Problem::new("wrong-step", message, "write [+] for a new item"))
        }
        _ => Err(Problem::new(
            "wrong-step",
            "a map needs a key and not [+]",
            "name the new key",
        )),
    }
}

fn set_existing(
    places: &Places,
    document: usize,
    path: &Path,
    found: &Found,
    value: &Given,
    read_as: ReadAs,
) -> Result<Done> {
    let old = found.value;
    let is_text = is_given_as_text(places, old, value.text, read_as);
    let same_form = is_text.then(|| in_same_form(places, old, value.text)).flatten();
    let (value, notes) = new_value(places, Some(old), places.tree.parent(old), value, read_as)?;
    template::check_new_value(places, old, path, &value)?;
    let (text, checked) = same_form
        .and_then(|change| prove_change(places, old, &value, change).ok())
        .map_or_else(|| put_value(places, old, &value), Ok)
        .map_err(|problem| explain_anchor(places, old, problem).during(format!("{} cannot be set", path.name())))?;
    let place = places.tree.place_of(old);
    let mut all_notes = alias_notes(places, old, None);
    all_notes.extend(notes.into_iter().map(|note| note.at(place)));
    all_notes.extend(unsaid::replaced_note(places, old, &value, read_as).map(|note| note.at(place)));
    all_notes.extend(delete::note_replaced(places, old, &text));
    all_notes.extend(old_version_note(places, old, &value, &text).map(|note| note.at(place)));
    let changes = vec![Change {
        document,
        path: path.clone(),
        action: Action::Replace(value),
    }];
    Ok(Done {
        text,
        checked,
        changes,
        notes: all_notes,
    })
}

/// `uses: actions/checkout@1af3b93 # v6` gets a new value and still says v6.
fn old_version_note(places: &Places, old: NodeId, value: &str, text: &str) -> Option<Note> {
    let comment = places.comment_text(comment_behind(places, old)?);
    let word = comment.trim_start_matches('#').trim_start();
    let version = word.rsplit('@').next()?.trim_start_matches('v');
    let is_version = version.starts_with(|first: char| first.is_ascii_digit()) && !word.contains(char::is_whitespace);
    if !is_version || value.contains(" #") || text == places.text {
        return None;
    }
    let message = "the comment behind the value stays, so it can still be about the old one";
    Some(Note::new(message).advise(Advice::ChangeComment))
}

fn has_text(places: &Places, old: NodeId, text: &str, read_as: ReadAs) -> bool {
    let is_same = places.node(old).kind == Kind::Scalar && places.tree.value(old) == text;
    is_same && new_value::is_text(places, old) && is_given_as_text(places, old, text, read_as)
}

/// The same text keeps its form, such as `>` or `"\u00e4"`.
fn keep_text(
    places: &Places,
    document: usize,
    path: &Path,
    old: NodeId,
    value: &Given,
    read_as: ReadAs,
) -> Result<Done> {
    let (value, new_notes) = new_value(places, Some(old), places.tree.parent(old), value, read_as)?;
    let (text, checked) = Expected::like(places).prove(places, &[])?;
    let place = places.tree.place_of(old);
    let mut notes = alias_notes(places, old, None);
    notes.extend(new_notes.into_iter().map(|note| note.at(place)));
    let changes = vec![Change {
        document,
        path: path.clone(),
        action: Action::Replace(value),
    }];
    Ok(Done {
        text,
        checked,
        changes,
        notes,
    })
}

/// Names the line that still needs the anchor.
pub(crate) fn explain_anchor(places: &Places, old: NodeId, problem: Problem) -> Problem {
    let span = places.node(old).outer();
    let is_about = |id: NodeId| {
        let name = shown_name(places.tree.alias(id));
        problem.message.contains(&format!("*{name} {OTHER_ALIAS}"))
    };
    let users = places.tree.roots().flat_map(|root| places.tree.below(root));
    let is_alias = |id: &NodeId| places.node(*id).kind == Kind::Alias && is_about(*id);
    let used = users.filter(is_alias).find_map(|id| {
        let target = places.tree.anchors().target(id)?;
        let is_inside = span.contains(places.node(target).outer()) && !span.contains(places.node(id).outer());
        is_inside.then_some(id)
    });
    let Some(alias) = used else { return problem };
    let line = places.true_line(places.tree.node(alias).span.start);
    let name = shown_name(places.tree.alias(alias));
    Problem {
        code: "lost-anchor",
        message: format!(
            "{} (line {line} uses the anchor &{name}, keep it in the new value)",
            problem.message
        ),
        hint: "write the anchor into the new value, or change the line that uses it first".into(),
        ..problem
    }
}

pub(crate) const FOLLOWS_ANCHOR: &str = "gets the new value too";

/// A change inside an anchored value also affects its aliases, and the aliases of what they are in.
/// `key` is the one that comes or goes if `changed` is a map.
pub(crate) fn alias_notes(places: &Places, changed: NodeId, key: Option<&str>) -> Vec<Note> {
    notes_at_aliases(places, &[changed], key, FOLLOWS_ANCHOR)
}

/// `what` says what the aliases get.
pub(crate) fn notes_at_aliases(places: &Places, changed: &[NodeId], key: Option<&str>, what: &str) -> Vec<Note> {
    let tree = places.tree;
    if tree.anchors().are_unused() {
        return Vec::new();
    }
    let mut affected = Affected::default();
    for changed in changed {
        affected.add(places, *changed, key.map(str::to_string));
    }
    let documents: HashSet<_> = changed.iter().map(|id| tree.node(*id).document).collect();
    let roots = tree
        .roots()
        .filter(|root| documents.contains(&tree.node(*root).document));
    let mut notes = Vec::new();
    let lines = Lines::new(tree.text());
    let mut last = lines.place(tree.text(), 0);
    // an anchor comes before its aliases, so everything in it was already looked at
    for id in roots.flat_map(|root| tree.aliases_below(root)) {
        let Some(target) = tree.anchors().target(id) else {
            continue;
        };
        let Some(keys) = affected.0.get(&target).cloned() else {
            continue;
        };
        let message = format!("the alias *{} {what}", shown_name(tree.alias(id)));
        last = lines.place_behind(tree.text(), last, tree.node(id).span.start as usize);
        notes.push(Note::new(message).at(last));
        match merging_map(tree, id) {
            Some(map) => {
                for key in keys
                    .into_iter()
                    .filter(|key| takes_from(tree, map, target, key.as_deref()))
                {
                    affected.add(places, map, key);
                }
            }
            None => affected.add(places, id, None),
        }
    }
    notes
}

/// The nodes with an anchor in which something is new, with the key in them, or `None` for all of it.
#[derive(Default)]
struct Affected(HashMap<NodeId, HashSet<Option<String>>>);

impl Affected {
    fn add(&mut self, places: &Places, changed: NodeId, key: Option<String>) {
        let (mut here, mut key) = (changed, key);
        loop {
            if places.node(here).anchor.is_some() {
                self.0.entry(here).or_default().insert(key);
            }
            let Some(around) = places.tree.parent(here) else { return };
            let is_named = places.node(around).anchor.is_some();
            let entry = is_named.then(|| places.entry_of(here)).flatten();
            key = entry.and_then(|entry| Some(places.tree.value(entry.key?).into_owned()));
            here = around;
        }
    }
}

/// The map that takes in this alias with a merge key.
fn merging_map(tree: &Tree, alias: NodeId) -> Option<NodeId> {
    let around = tree.parent(alias)?;
    let value = if tree.node(around).kind == Kind::List {
        around
    } else {
        alias
    };
    let map = tree.parent(value)?;
    let mut merged = tree.entries(map).filter(|(key, _)| tree.is_merge_key(*key));
    merged.any(|(_, one)| one == value).then_some(map)
}

/// False if the map has the key itself, or takes it from another map before this one.
fn takes_from(tree: &Tree, map: NodeId, source: NodeId, key: Option<&str>) -> bool {
    let Some(key) = key else { return true };
    if !matches!(tree.entry(map, key), Ok(None)) {
        return false;
    }
    let step = Step::Key(key.to_string());
    let merged = tree.entries(map).filter(|(key, _)| tree.is_merge_key(*key));
    let mut sources = merged.flat_map(|(_, value)| tree.merged_maps(value));
    sources.find(|one| *one == source || tree.child(*one, &step).is_ok()) == Some(source)
}
