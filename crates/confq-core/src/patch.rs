//! JSON Patch (RFC 6902) for YAML that keeps comments and untouched lines.

use crate::change::{Action, Change};
use crate::cut::{Cutter, Piece, Pieces};
use crate::delete;
use crate::delete::{comments_of, end_of_top_comment};
use crate::editor::unsaid::QuotedKeys;
use crate::editor::{
    Done, Editor, Moves, NewEntry, SetOptions, adapted_breaks, alias_notes, comma_after, entry_text, explain_anchor,
    first_proven, flow_pieces, in_file_form, insert, json_text, other_number_note, put_value, read_again, set,
};
use crate::entries::{Entry, Places};
use crate::expected::{Checked, Expected, Item};
use crate::find::{Found, plural};
use crate::lines::{
    is_first_on_line, is_line_start, line_end, line_start_of_text, lines, skip_blanks, slice, spaces, without_margin,
};
use crate::parser::{Json, parse_as};
use crate::path::{Path, Position, Step};
use crate::problem::{Note, Problem, Result};
use crate::proof::mistake;
use crate::put::{Site, edit, no_way, with_value};
use crate::reader::Meaning;
use crate::template;
use crate::toml;
use crate::tree::{Kind, NodeId, Style, Tree};
use crate::write::{Braces, in_braces, in_lines, parse_plain, parse_value};

/// Limit for the new text, on top of ten times the size of the file and the patch.
const MOST_WRITTEN: usize = 1 << 20;

impl Editor<'_> {
    /// Applies a JSON Patch to a document, all of it or nothing.
    pub fn patch(&mut self, document: usize, patch: &str) -> Result<&mut Self> {
        let tree = match parse_as(patch, Json::IfClear) {
            tree if tree.is_json_lines() => parse_plain(patch),
            tree => tree,
        };
        tree.check()
            .map_err(|problem| problem.during("the patch cannot be read"))?;
        let root = tree.first_root();
        let Some(root) = root.filter(|root| tree.node(*root).kind == Kind::List) else {
            let message = "a JSON Patch is a list of operations";
            return Err(Problem::new("wrong-patch", message, "put the operation in [ ]"));
        };
        let is_flow = tree.node(root).style == Style::Flow;
        let before = self.clone();
        let mut keys = None;
        let most = MOST_WRITTEN + 10 * (self.text().len() + patch.len());
        for (number, operation) in tree.children(root).enumerate() {
            // every other patch needs no second look at the text
            if keys.is_none() && tree.raw(tree.node(operation).span).contains("<<") {
                keys = Some(self.quoted_keys());
            }
            let result = read_operation(&tree, operation);
            let result = result.and_then(|operation| {
                let change = |places: &Places| {
                    let mut done = operation.apply(places, document, most)?;
                    let new = operation.value.filter(|_| operation.name != "test");
                    let note = new.and_then(|value| other_number_note(places, &tree, value));
                    done.notes.extend(note);
                    if is_flow && new.is_some_and(|value| has_joined_lines(&tree, value)) {
                        let start = format!("operation {} of the patch has a text over several lines", number + 1);
                        let note = format!("{start}, and YAML joins them, \\n in quotes makes a line break");
                        done.notes.push(Note::new(note));
                    }
                    Ok(done)
                };
                match &mut keys {
                    Some(keys) => {
                        let brings_new = !matches!(operation.name.as_str(), "copy" | "move");
                        self.step_with_keys(keys, brings_new, change)
                    }
                    None => self.step(change).map(drop),
                }
            });
            if let Err(mut problem) = result {
                if problem.code == "test-failed" && self.text() != before.text() {
                    problem.message.push_str(", after the operations before it");
                }
                *self = before;
                return Err(problem.during(format!("operation {} of the patch", number + 1)));
            }
            keys = keys.filter(QuotedKeys::has_new);
        }
        if let Some(keys) = &keys {
            self.name_quoted_keys(keys);
        }
        Ok(self)
    }
}

impl Tree<'_> {
    /// Writes a JSON value as [`Editor::patch`] writes it into this text, or as TOML or HCL for such a text.
    pub fn write_json(&self, json: &Tree) -> Result<String> {
        let nothing = || Problem::new("no-value", "there is no value", "");
        let value = json.first_root().ok_or_else(nothing)?;
        if self.is_toml() {
            return toml::from_json(json, value);
        }
        if self.is_hcl() {
            return Ok(toml::json_as_hcl(json, value));
        }
        written(&Places::new(self), json, value).ok_or_else(nothing)
    }
}

/// In a patch on one line, `echo` of some shells makes a line break of `\n`.
fn has_joined_lines(tree: &Tree, value: NodeId) -> bool {
    let has_break = |id| tree.node(id).kind == Kind::Scalar && tree.raw(tree.node(id).span).contains('\n');
    tree.below(value).any(has_break)
}

struct Operation<'p> {
    tree: &'p Tree<'p>,
    name: String,
    path: Path,
    from: Option<Path>,
    value: Option<NodeId>,
}

const OPERATIONS: &str = "the names are add, remove, replace, move, copy and test";

fn read_operation<'p>(tree: &'p Tree<'p>, id: NodeId) -> Result<Operation<'p>> {
    let place = tree.place_of(id);
    let wrong = |message: String, hint: &str| Err(Problem::new("wrong-patch", message, hint).at(place));
    if tree.node(id).kind != Kind::Map {
        let message = format!("an operation is a map and not {}", tree.describe(id));
        return wrong(message, "write it as {op: replace, path: /a/b, value: 1}");
    }
    let field = |name: &str| -> Result<Option<NodeId>> {
        let mut found = tree
            .entries(id)
            .filter(|(key, _)| tree.value(*key) == name)
            .map(|(_, value)| value);
        match (found.next(), found.next()) {
            (first, None) => Ok(first),
            _ => Err(Problem::new("wrong-patch", format!("{name} appears twice"), "remove one of them").at(place)),
        }
    };
    let text = |name: &str| -> Result<Option<String>> {
        let Some(value) = field(name)? else { return Ok(None) };
        if tree.node(value).kind == Kind::Scalar && tree.is_tagged(value, "str") {
            return Ok(Some(tree.value(value).into_owned()));
        }
        Err(Problem::new("wrong-patch", format!("{name} has to be a text"), "put it in quotes").at(place))
    };
    let Some(name) = text("op")? else {
        return wrong("the operation has no op".into(), OPERATIONS);
    };
    let Some(path) = text("path")? else {
        return wrong(
            format!("the operation {name} has no path"),
            "add one such as path: /a/b",
        );
    };
    let from = text("from")?.map(|from| Path::from_pointer(&from)).transpose()?;
    let value = field("value")?;
    match name.as_str() {
        "add" | "replace" | "test" if value.is_none() => {
            return wrong(format!("the operation {name} has no value"), "add one such as value: 1");
        }
        "move" | "copy" if from.is_none() => {
            return wrong(
                format!("the operation {name} has no from"),
                "add the old place, such as from: /a/b",
            );
        }
        "add" | "replace" | "test" | "move" | "copy" | "remove" => {}
        _ => return wrong(format!("there is no operation {name}"), OPERATIONS),
    }
    Ok(Operation {
        tree,
        name,
        path: Path::from_pointer(&path)?,
        from,
        value,
    })
}

impl Operation<'_> {
    fn apply(&self, places: &Places, document: usize, most: usize) -> Result<Done> {
        let small = |value: String| {
            if places.text.len() + value.len() <= most {
                return Ok(value);
            }
            let message = format!(
                "the text would become larger than {} MiB, so nothing is written",
                most >> 20
            );
            Err(Problem::new("too-large", message, "apply the patch in several steps"))
        };
        match (self.name.as_str(), &self.from, self.value) {
            ("test", _, Some(value)) => self.test(places, document, value),
            ("remove", ..) => remove(places, document, &self.path),
            ("replace", _, Some(value)) => {
                // add needs the map around the key too
                let has_map = || {
                    let around = self.path.split_last().map(|(around, _)| around);
                    around.is_some_and(|around| places.tree.find(document, &around).is_ok())
                };
                places.tree.find(document, &self.path).map_err(|problem| Problem {
                    hint: if problem.code == "no-such-key" && problem.hint.is_empty() && has_map() {
                        "the operation add makes a new key".into()
                    } else {
                        problem.hint
                    },
                    ..problem
                })?;
                replace(places, document, &self.path, &small(self.written(places, value)?)?)
            }
            ("add", _, Some(value)) => add(places, document, &self.path, &small(self.written(places, value)?)?),
            ("copy", Some(from), _) => {
                let found = places.tree.find(document, from)?;
                let target = places.tree.resolve(found.value)?;
                let copy = Cutter::new(places).copy(target);
                let text = small(copy.map_err(|problem| because_of_action(places, target, from, problem))?)?;
                let added = add(places, document, &self.path, &adapted_breaks(&text, places.newline));
                added.map_err(|problem| {
                    if problem.hint == mistake() {
                        because_of_action(places, target, from, problem)
                    } else {
                        problem
                    }
                })
            }
            ("move", Some(from), _) => self.relocate(places, document, from),
            _ => Err(Problem::new("wrong-patch", "this operation is not complete", "")),
        }
    }

    fn written(&self, places: &Places, value: NodeId) -> Result<String> {
        let tree = self.tree;
        let span = tree.node(value).outer();
        if places.tree.is_json()
            && let Some(problem) = tree.unknown_aliases().into_iter().next()
        {
            return Err(problem);
        }
        let leads_out = |alias| {
            let target = tree.anchors().target(alias);
            target.is_some_and(|target| !span.contains(tree.node(target).outer()))
        };
        let written = if tree.aliases_below(value).any(leads_out) {
            // this anchor is in another operation and not in the file
            let copy = Cutter::new(&Places::new(tree)).copy(value)?;
            let copy = parse_plain(&copy);
            copy.first_root()
                .map_or(Some("null".into()), |root| written(places, &copy, root))
        } else {
            written(places, tree, value)
        };
        let written = written.ok_or_else(|| {
            let place = tree.place_of(value);
            Problem::new("wrong-patch", "this value is not JSON", "").at(place)
        })?;
        Ok(adapted_breaks(&written, places.newline))
    }

    fn test(&self, places: &Places, document: usize, value: NodeId) -> Result<Done> {
        let found = places.tree.find(document, &self.path)?;
        if !is_equal(places.tree, places.tree.resolve(found.value)?, self.tree, value) {
            // the value itself could be a password
            let message = format!("{} has another value than the test wants", self.path.name());
            let place = places.tree.place_of(found.value);
            return Err(Problem::new("test-failed", message, "nothing was changed").at(place));
        }
        Ok(unchanged(places))
    }

    fn relocate(&self, places: &Places, document: usize, from: &Path) -> Result<Done> {
        let found = places.tree.find(document, from)?;
        if *from == self.path {
            return Ok(unchanged(places));
        }
        if self.path.steps().starts_with(from.steps()) {
            let message = format!("{from} cannot be moved into itself");
            return Err(Problem::new("wrong-patch", message, ""));
        }
        if places.tree.is_json() {
            return self.relocate_in_json(places, document, from, &found);
        }
        // the comments move too, and aliases stay if they still resolve to the same anchors
        let cut = Cutter::new(places).found(document, &found);
        let cut = cut.map_err(|problem| because_of_action(places, found.value, from, problem))?;
        let [with_aliases, text] =
            [&cut.with_aliases, &cut.text].map(|text| with_own_comments(places, &found, &cut.pieces, text));
        let [with_aliases, text] = [with_aliases, text].map(|text| adapted_breaks(&text, places.newline));
        let removed = remove(places, document, from)?;
        Operation::add_after(places, removed, |after| {
            let added =
                add(after, document, &self.path, &with_aliases).or_else(|_| add(after, document, &self.path, &text));
            // a comment has no place in brackets
            match added {
                Err(problem) if problem.code == "comment-in-brackets" => {
                    let text = Cutter::new(places).copy(found.value)?;
                    add(after, document, &self.path, &adapted_breaks(&text, places.newline))
                }
                added => added,
            }
        })
    }

    /// Adds the value again to the text without it. The messages and notes have the lines of the text before.
    fn add_after(places: &Places, removed: Done, add: impl FnOnce(&Places) -> Result<Done>) -> Result<Done> {
        let tree = read_again(&removed.text, places.tree.syntax);
        // the caller leads the places back from the text before the removal, but not the lines in a message
        let back = Moves::of(places.text).and(places.text, &removed.text);
        let moves = places.moves.cloned().unwrap_or_else(|| Moves::of(places.text));
        let moves = moves.and(places.text, &removed.text);
        let after = Places::new(&tree).with_moves(&moves);
        let mut added = add(&after).map_err(|problem| back.true_problem(problem))?;
        for note in &mut added.notes {
            note.place = note.place.map(|place| back.true_place(place));
        }
        added.join(removed);
        Ok(added)
    }

    /// Only the comments inside of the value go with it, because those around it can be about its old place.
    fn relocate_in_json(&self, places: &Places, document: usize, from: &Path, found: &Found) -> Result<Done> {
        let (pieces, _) = places.pieces_to_edit(document, found);
        let text = without_margin(&pieces.text(places, false));
        let entry = places.entry_of(found.value);
        let gone = entry.map_or(0, |entry| {
            let around = comments_of(places, &places.entries(entry.owner), entry.index, false);
            let inside = places.node(found.value).span;
            around.iter().filter(|comment| !inside.contains(comment.span)).count()
        });
        let removed = remove(places, document, from)?;
        let mut added = Operation::add_after(places, removed, |after| add(after, document, &self.path, &text))?;
        if gone > 0 {
            let message = format!(
                "{} beside or above {from} did not move with it",
                plural(gone, "comment")
            );
            added
                .notes
                .push(Note::new(message).at(places.tree.place_of(found.value)));
        }
        Ok(added)
    }
}

impl Done {
    /// Adds what an earlier step has done.
    fn join(&mut self, earlier: Done) {
        self.checked += earlier.checked;
        self.changes.splice(0..0, earlier.changes);
        self.notes.splice(0..0, earlier.notes);
    }
}

/// A value with an action only means something at its place, so its copy is another value, or none.
fn because_of_action(places: &Places, value: NodeId, path: &Path, problem: Problem) -> Problem {
    let tree = places.tree;
    let has_action = tree.is_template() && tree.below(value).any(|id| tree.node(id).has_action);
    let reason = || template::check(places, value, path).err();
    has_action.then(reason).flatten().unwrap_or(problem)
}

fn written(places: &Places, tree: &Tree, value: NodeId) -> Option<String> {
    let braces = Braces::of(places, None);
    let written = if braces.is_json() {
        in_braces(tree, value, braces)
    } else {
        in_lines(tree, value)
    };
    written.or_else(|| in_braces(tree, value, Braces::Yaml))
}

/// Leaves out the comments that a deletion does not take.
fn with_own_comments(places: &Places, found: &Found, pieces: &Pieces, text: &str) -> String {
    let Some(entry) = places.entry_of(found.value) else {
        return text.into();
    };
    let comments = comments_of(places, &places.entries(entry.owner), entry.index, false);
    let start = comments
        .first()
        .map_or(entry.start, |first| entry.start.min(first.span.start as usize));
    let last = comments.last().map_or(0, |last| last.span.end as usize);
    let end = last.max(places.end(entry.value));
    let stays = |piece: &Piece| piece.source.end as usize <= start || piece.source.start as usize >= end;
    let (head, value) = pieces.list.split_at_checked(pieces.head).unwrap_or_default();
    let below = value.iter().rev().take_while(|piece| stays(piece)).count();
    let all: Vec<&str> = lines(text).collect();
    let all = all.get(..all.len().saturating_sub(below)).unwrap_or_default();
    let is_gone = |number: usize| head.get(number).is_some_and(stays);
    let kept = all.iter().enumerate().filter(|(number, _)| !is_gone(*number));
    kept.map(|(_, line)| *line).collect()
}

fn unchanged(places: &Places) -> Done {
    Done {
        text: places.text.to_string(),
        checked: Checked::default(),
        changes: Vec::new(),
        notes: Vec::new(),
    }
}

fn remove(places: &Places, document: usize, path: &Path) -> Result<Done> {
    if path.is_empty() {
        let message = "the whole document cannot be removed";
        return Err(Problem::new("wrong-path", message, "name a key or an item in it"));
    }
    let mut done = delete::delete(places, document, path)?;
    if let Some((around, step)) = path.split_last()
        && let Some(Position::At(index)) = step.as_position()
        && let Ok(found) = places.tree.find(document, &around)
        && places.node(places.tree.resolve(found.value)?).kind == Kind::List
    {
        // as for a new item, so that nobody takes it for a key
        for change in &mut done.changes {
            change.path = around.join(Step::Index(index));
        }
    }
    Ok(done)
}

fn replace(places: &Places, document: usize, path: &Path, value: &str) -> Result<Done> {
    let old = template::target(places, document, path)?.value;
    let mut done = replace_value(places, document, path, value)?;
    done.notes.extend(delete::note_replaced(places, old, &done.text));
    Ok(done)
}

fn replace_value(places: &Places, document: usize, path: &Path, value: &str) -> Result<Done> {
    let found = template::target(places, document, path)?;
    let old = found.value;
    let braces = Braces::of(places, places.tree.parent(old));
    let in_form = in_file_form(places, braces, &parse_plain(value)).filter(|_| !braces.is_json());
    let value = with_anchor(places, old, in_form.as_deref().unwrap_or(value));
    let (text, checked) = put_value(places, old, &value).map_err(|problem| explain_anchor(places, old, problem))?;
    let changes = vec![Change {
        document,
        path: path.clone(),
        action: Action::Replace(value),
    }];
    Ok(Done {
        text,
        checked,
        changes,
        notes: alias_notes(places, old, None),
    })
}

/// Aliases may need the anchor of the old value.
fn with_anchor(places: &Places, old: NodeId, value: &str) -> String {
    let tree = parse_value(value, places.tree.syntax);
    let root = tree.first_root();
    let Some(anchor) = places.node(old).anchor.filter(|_| {
        root.is_some_and(|root| tree.node(root).anchor.is_none()) && !tree.wants_anchor_of(places.tree, old)
    }) else {
        return value.to_string();
    };
    let is_block = root.is_some_and(|root| Places::new(&tree).is_block_collection(root));
    format!(
        "{}{}{value}",
        places.tree.raw(anchor),
        if is_block { places.newline } else { " " }
    )
}

/// Follows the `add` operation: replaces an existing key, otherwise inserts.
fn add(places: &Places, document: usize, path: &Path, value: &str) -> Result<Done> {
    let Some((around, step)) = path.split_last() else {
        return replace_document(places, document, value);
    };
    if places.tree.documents().is_empty() {
        return set(
            places,
            document,
            path,
            &value.into(),
            SetOptions {
                read_as: crate::ReadAs::Yaml,
                creates_path: false,
            },
        );
    }
    let found = places.tree.find(document, &around)?;
    let collection = places.tree.resolve(found.value)?;
    let position = match (places.node(collection).kind, step.as_position()) {
        (Kind::Map, _) => match places.tree.find(document, path) {
            Ok(found) if found.alias.is_none() => return replace(places, document, path, value),
            Err(problem) if problem.code == "double-key" => return Err(problem),
            _ => None,
        },
        (Kind::List, Some(position)) => Some(position),
        (Kind::List, None) => {
            let message = format!("there is nothing at {path}: an item of a list needs a number or -");
            let hint = "the first item is 0, and - adds one at the end";
            return Err(Problem::new("no-such-item", message, hint));
        }
        _ => {
            let message = format!(
                "there is nothing at {path}: this is {}",
                places.tree.describe(collection)
            );
            let place = places.tree.place_of(collection);
            return Err(Problem::new("not-a-map", message, "replace this one with a map or a list first").at(place));
        }
    };
    if let Some(alias) = found.alias.or((collection != found.value).then_some(found.value)) {
        return Err(template::comes_from_alias(places, alias, &around));
    }
    template::check_collection(places, collection, &around)?;
    let count = places.tree.children(collection).count();
    let key = position
        .is_none()
        .then(|| step.as_key().unwrap_or_default().to_string());
    let entry = NewEntry {
        key: key.clone(),
        value: value.to_string(),
    };
    let index = match position {
        Some(Position::At(index)) if index > count => {
            let message = format!("there is nothing at {path}: the list has {}", plural(count, "item"));
            return Err(Problem::new(
                "no-such-item",
                message,
                "write - in place of the number to add an item at the end",
            ));
        }
        Some(Position::At(index)) if index < count => Some(index),
        _ => None,
    };
    let (text, checked) = match index {
        Some(index) => insert_before(places, collection, index, value),
        None => insert(places, collection, &[entry], false),
    }
    .map_err(|problem| problem.during(format!("{path} cannot be added")))?;
    let step = if position.is_some() {
        Step::Index(index.unwrap_or(count))
    } else {
        step.clone()
    };
    let changes = vec![Change {
        document,
        path: around.join(step),
        action: Action::Add(value.to_string()),
    }];
    Ok(Done {
        text,
        checked,
        changes,
        notes: alias_notes(places, collection, key.as_deref()),
    })
}

fn replace_document(places: &Places, document: usize, value: &str) -> Result<Done> {
    if places.tree.documents().is_empty() {
        let message = "an empty text has no document to replace";
        return Err(Problem::new("no-such-document", message, "write the value into it"));
    }
    if parse_value(value, places.tree.syntax).first_root().is_none() {
        // without a word the document itself would be gone
        return replace(places, document, &Path::default(), format!("null {value}").trim_end());
    }
    replace(places, document, &Path::default(), value)
}

fn insert_before(places: &Places, collection: NodeId, index: usize, value: &str) -> Result<(String, Checked)> {
    let entries = places.entries(collection);
    let Some(next) = entries.get(index) else {
        return Err(no_way());
    };
    let value = &json_text(places, value);
    let tree = parse_value(value, places.tree.syntax);
    let mut expected = Expected::like(places);
    expected.insert_before(next.value, Item::whole(&tree));
    expected.comments.extend(tree.comment_texts());
    let entry = NewEntry {
        key: None,
        value: value.to_string(),
    };
    first_proven(places, &expected, |way| {
        let text = places.text;
        if places.is_flow(collection) {
            let mut at = next.start;
            if places.tree.is_json() {
                for comment in comments_of(places, &entries, index, false).iter().rev() {
                    let (start, end) = (comment.span.start as usize, comment.span.end as usize);
                    if end <= at && comma_after(places, end, at).is_none() {
                        at = start;
                    }
                }
            }
            let line = line_start_of_text(text, at);
            let margin = slice(text, line, skip_blanks(text, line));
            let written = flow_pieces(places, (collection, margin), std::slice::from_ref(&entry), way)?.concat();
            let has_own_line = is_first_on_line(text, at);
            let gap = if has_own_line {
                format!("{}{}", places.newline, slice(text, line, at))
            } else {
                " ".into()
            };
            return Ok(vec![edit(at, at, format!("{written},{gap}"))]);
        }
        let column = places.column(next.start);
        let site = Site {
            parent_column: Some(column),
            indent: column + 2,
            is_in_list: true,
            key_comment: String::new(),
            newline: places.newline,
        };
        let written = with_value((value, places.tree.syntax), way, false, |value| {
            Ok(entry_text(None, value, site))
        })?;
        let at = place_before(places, &entries, next);
        if is_line_start(text, at) || at == line_start_of_text(text, at) {
            return Ok(vec![edit(at, at, written + places.newline)]);
        }
        // the first item of a nested list is on the line of a dash
        let written = written.trim_start_matches(' ');
        Ok(vec![edit(
            at,
            at,
            format!("{written}{}{}", places.newline, spaces(column)),
        )])
    })
}

/// Above the item and the comments directly on top of it.
fn place_before(places: &Places, entries: &[Entry], next: &Entry) -> usize {
    let text = places.text;
    if !is_first_on_line(text, next.start) {
        return next.start;
    }
    let from = places.comment_range(entries, next.index).start as usize;
    let mut at = line_start_of_text(text, next.start);
    if end_of_top_comment(places, next).is_some() {
        return at;
    }
    for comment in places.comments_between(from, next.start).iter().rev() {
        let start = comment.span.start as usize;
        if !comment.has_own_line || places.has_blank_line(line_end(text, start), at.max(start)) {
            break;
        }
        at = line_start_of_text(text, start);
    }
    at
}

/// Equality as in JSON Patch: numbers by value, maps in any order.
fn is_equal(one: &Tree, first: NodeId, two: &Tree, second: NodeId) -> bool {
    let mut open = vec![(first, second)];
    while let Some((first, second)) = open.pop() {
        let Ok(first) = one.resolve(first) else { return false };
        let kinds = (one.node(first).kind, two.node(second).kind);
        match kinds {
            (Kind::Scalar, Kind::Scalar) if is_same_scalar(one, first, two, second) => {}
            (Kind::List, Kind::List) if one.children(first).count() == two.children(second).count() => {
                open.extend(one.children(first).zip(two.children(second)));
            }
            (Kind::Map, Kind::Map) if one.entries(first).count() == two.entries(second).count() => {
                for (key, value) in two.entries(second) {
                    let mut same = one
                        .entries(first)
                        .filter(|(other, _)| one.value(*other) == two.value(key));
                    match same.next() {
                        Some((_, other)) => open.push((other, value)),
                        None => return false,
                    }
                }
            }
            _ => return false,
        }
    }
    true
}

fn is_same_scalar(one: &Tree, first: NodeId, two: &Tree, second: NodeId) -> bool {
    let number = |meaning: Meaning| match meaning {
        #[expect(
            clippy::cast_precision_loss,
            reason = "only used to compare a whole number with a fraction"
        )]
        Meaning::Integer(Some(value)) => Some(value as f64),
        Meaning::Float(value) => Some(value),
        _ => None,
    };
    let (left, right) = (one.reading(first).yaml12, two.reading(second).yaml12);
    match (left, right) {
        (Meaning::Integer(Some(left)), Meaning::Integer(Some(right))) => left == right,
        (Meaning::Null, Meaning::Null) => true,
        (Meaning::Boolean(left), Meaning::Boolean(right)) => left == right,
        (Meaning::Text, Meaning::Text) => one.tag(first) == two.tag(second) && one.value(first) == two.value(second),
        _ => number(left)
            .zip(number(right))
            .is_some_and(|(left, right)| left == right),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn patch(text: &str, patch: &str) -> String {
        let tree = parse(text).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        match editor.patch(0, patch) {
            Err(problem) => {
                let problem = problem.to_string();
                assert_eq!(editor.text(), text, "a refused patch changes nothing");
                problem
            }
            Ok(_) => editor
                .finish()
                .map_or_else(|problem| problem.to_string(), |changed| changed.text),
        }
    }

    #[test]
    fn a_value_with_an_action_has_no_copy() {
        let text = "{{- if x }}\na: over.{{ x }}\n{{- end }}\nb: 1\nc: {q: {{ x }}Net}\nd: \"{{ x }}\"\n";
        for (operation, name, action) in [
            ("- {op: copy, from: /a, path: /b}", "a", "{{ x }} on line 2"),
            ("- {op: copy, from: /d, path: /b}", "d", "{{ x }} on line 6"),
            ("- {op: copy, from: /c, path: /b}", "c", "{{ x }} on line 5"),
            ("- {op: move, from: /a, path: /b}", "a", "{{ x }} on line 2"),
            ("- {op: move, from: /c, path: /b}", "c", "{{ x }} on line 5"),
        ] {
            let expected = format!(
                "operation 1 of the patch: /{name}: the template action {action} belongs to this value, so only the \
                 template decides what it is"
            );
            assert!(
                patch(text, operation).ends_with(&expected),
                "{}",
                patch(text, operation)
            );
        }
    }

    #[test]
    fn an_alias_in_a_patch_means_the_patch_or_the_file() {
        for (text, operations, expected) in [
            (
                "a: 1\n",
                "- {op: add, path: /b, value: *x}\n",
                "operation 1 of the patch: /b cannot be added: the alias \"*x\" has no anchor before it",
            ),
            (
                "a: 1\n",
                "- {op: replace, path: '', value: *x}\n",
                "operation 1 of the patch: the alias \"*x\" has no anchor before it",
            ),
            (
                "a: &x 1\n",
                "- {op: replace, path: /a, value: [*x]}\n",
                "operation 1 of the patch: the alias \"*x\" has no anchor before it",
            ),
            ("a: &x 1\n", "- {op: add, path: /b, value: *x}\n", "a: &x 1\nb: *x\n"),
            (
                "a: &x 1\n",
                "- {op: add, path: /b, value: &x 2}\n- {op: add, path: /c, value: [*x]}\n",
                "a: &x 1\nb: 2\nc:\n  - 2\n",
            ),
        ] {
            assert_eq!(patch(text, operations), expected, "{text:?} {operations}");
        }
    }

    #[test]
    fn types_and_keys_of_a_new_value_are_kept() {
        for (value, expected) in [
            ("!t [1]", "c: !t\n  - 1\n"),
            ("!t {}", "c: !t {}\n"),
            (
                "{x: !t [1], z: [!u {b: 1}, !v []]}",
                "c:\n  x: !t\n    - 1\n  z:\n    - !u\n      b: 1\n    - !v []\n",
            ),
            ("{1: a, ~: b, '2': c}", "c:\n  1: a\n  null: b\n  \"2\": c\n"),
            ("{{x: 1}: 2}", "c: { {x: 1}: 2}\n"),
            ("{!t k: 1}", "c: {!t k: 1}\n"),
        ] {
            let operation = format!("[{{op: add, path: /c, value: {value}}}]");
            assert_eq!(patch("a: 1\n", &operation), format!("a: 1\n{expected}"), "{value}");
        }
        let found = patch("a: 1\n", "[{op: add, path: /c, value: {*x : 1}}]");
        assert!(found.contains("the alias \"*x\" has no anchor"), "{found}");
        let with_short_name = "%TAG !e! t:e,1:\n--- [{op: add, path: /c, value: !e!b [1]}]\n";
        assert_eq!(patch("a: 1\n", with_short_name), "a: 1\nc: !<t:e,1:b>\n  - 1\n");
    }

    #[test]
    fn a_new_text_in_kyaml_gets_double_quotes() {
        for (operation, expected) in [
            ("{op: add, path: /c, value: z}", "{a: \"x\", l: [\"y\"], c: \"z\",}\n"),
            ("{op: add, path: /l/0, value: z}", "{a: \"x\", l: [\"z\", \"y\"],}\n"),
            ("{op: add, path: /l/-, value: z}", "{a: \"x\", l: [\"y\", \"z\"],}\n"),
            ("{op: replace, path: /a, value: z}", "{a: \"z\", l: [\"y\"],}\n"),
            ("{op: replace, path: /l, value: {b: z}}", "{a: \"x\", l: {b: \"z\"},}\n"),
            ("{op: copy, from: /a, path: /l/0}", "{a: \"x\", l: [\"x\", \"y\"],}\n"),
        ] {
            let found = patch("{a: \"x\", l: [\"y\"],}\n", &format!("[{operation}]"));
            assert_eq!(found, expected, "{operation}");
        }
        let text = "{\n  a: \"x\",\n  l: [{\n    b: \"y\",\n  }],\n}\n";
        for (operation, old, new) in [
            (
                "{op: add, path: /l/0, value: {b: z}}",
                "[{",
                "[{\n    b: \"z\",\n  }, {",
            ),
            (
                "{op: add, path: /l/-, value: {b: z}}",
                "}]",
                "}, {\n    b: \"z\",\n  }]",
            ),
            ("{op: replace, path: /a, value: [z]}", "\"x\"", "[\n    \"z\",\n  ]"),
            ("{op: replace, path: /l/0, value: {}}", "{\n    b: \"y\",\n  }", "{}"),
            ("{op: copy, from: /l, path: /a}", "\"x\"", "[{\n    b: \"y\",\n  }]"),
        ] {
            let found = patch(text, &format!("[{operation}]"));
            assert_eq!(found, text.replacen(old, new, 1), "{operation}");
        }
        // in JSON, a copied value keeps its lines
        let copied = patch(
            "{\n  \"a\": {\n    \"b\": 1\n  },\n  \"c\": 1\n}\n",
            "[{op: copy, from: /a, path: /c}]",
        );
        assert!(copied.contains("\"c\": {\n"), "{copied}");
    }

    #[test]
    fn new_lines_end_like_the_lines_of_the_file() {
        let text = "a: 1\r\nb:\r\n  c: |\r\n    x\r\n    y\r\nd: 2\r\n";
        for operation in [
            "{op: add, path: /e, value: {x: 1, y: [2]}}",
            "{op: replace, path: /a, value: {x: 1, y: [2]}}",
            "{op: add, path: '', value: {x: 1, y: [2]}}",
            "{op: copy, from: /b, path: /e}",
            "{op: move, from: /b, path: /e}",
            "{op: move, from: /b, path: /a}",
        ] {
            let found = patch(text, &format!("[{operation}]"));
            assert_eq!(found.matches('\n').count(), found.matches("\r\n").count(), "{found:?}");
            assert!(found.lines().count() > 2, "{found}");
        }
    }

    #[test]
    fn a_written_json_value_gives_the_same_text_as_a_patch() {
        let deep = format!("{}1{}", "[".repeat(500), "]".repeat(500));
        let values = [
            r#"{"x": "no", "y": [1, "3.10", null], "z": {}, "{{ a }}": "{{ b }}"}"#,
            r#"[[1, [2]], {"a": "b: c", "d": "one\ntwo\n"}]"#,
            "[]",
            "7",
            &deep,
        ];
        for text in [
            "a: 1 # one\nb:\n  - x\n",
            "a: {c: 1}\r\nb: 2\r\n",
            "l: {a: 1, b: [2]}\n",
            "{\"a\": {\"b\": 1}}",
        ] {
            for path in ["/a", "/b", "/new", "/l/a", "/l/new"] {
                for value in values {
                    let expected = patch(
                        text,
                        &format!(r#"[{{"op": "add", "path": "{path}", "value": {value}}}]"#),
                    );
                    let tree = parse(text).valid().unwrap();
                    let written = tree.write_json(&parse_plain(value)).unwrap();
                    let options = SetOptions {
                        read_as: crate::ReadAs::Yaml,
                        creates_path: false,
                    };
                    let mut editor = Editor::new(&tree).unwrap();
                    match editor.set(0, &path.parse().unwrap(), &written, options) {
                        Ok(_) => assert_eq!(editor.finish().unwrap().text, expected, "{path} {value}"),
                        Err(_) => assert!(
                            expected.contains("there is nothing at /l"),
                            "{path} {value}: {expected}"
                        ),
                    }
                }
            }
        }
    }

    #[test]
    fn a_line_break_in_a_patch_on_one_line_is_named() {
        let notes = |patch: &str| {
            let tree = parse("a: 1\n");
            let mut editor = Editor::new(&tree).unwrap();
            editor.patch(0, patch).unwrap();
            let notes = editor.finish().unwrap().notes;
            notes.into_iter().map(|note| note.message).collect::<Vec<_>>()
        };
        let note = "operation 2 of the patch has a text over several lines, and YAML joins them, \\n in quotes makes a \
                    line break";
        let start = "[{op: replace, path: /a, value: 2},";
        for value in ["\"one\ntwo\"", "{\"b\": \"one\ntwo\"}", "one\n  two"] {
            assert_eq!(
                notes(&format!("{start} {{op: add, path: /b, value: {value}}}]")),
                [note],
                "{value:?}"
            );
        }
        for value in [r#""one\ntwo""#, "{\"b\":\n\"one\",\n\"c\": 2}"] {
            assert_eq!(
                notes(&format!("{start} {{op: add, path: /b, value: {value}}}]")),
                [""; 0],
                "{value:?}"
            );
        }
        assert_eq!(notes("- op: add\n  path: /b\n  value: one\n    two\n"), [""; 0]);
    }

    #[test]
    fn a_key_that_is_there_twice_gets_no_third_one() {
        let found = patch("a: 1\na: 2\n", "[{op: add, path: /a, value: 3}]");
        assert!(found.contains("/a appears twice, on line 1 and on line 2"), "{found}");
    }

    #[test]
    fn an_empty_value_can_be_the_whole_document() {
        for operation in ["{op: copy, from: /a, path: ''}", "{op: move, from: /a, path: ''}"] {
            assert_eq!(patch("a:\nb: 1\n", &format!("[{operation}]")), "null\n", "{operation}");
        }
        assert_eq!(
            patch("a: # c\nb: 1\n", "[{op: move, from: /a, path: ''}]"),
            "null # c\n"
        );
    }

    #[test]
    fn every_operation_changes_only_its_place() {
        let text = "# top\na: 1 # one\nlist: # all\n  # first\n  - x\n  - z\nmap:\n  k: {v: 1}\n";
        for (operation, expected) in [
            (
                r#"{"op": "add", "path": "/b", "value": "no"}"#,
                format!("{text}b: \"no\"\n"),
            ),
            (
                r#"{"op": "add", "path": "/a", "value": [1]}"#,
                text.replace("a: 1", "a: # one\n  - 1").replace("1 # one\n", "1\n"),
            ),
            (
                r#"{"op": "replace", "path": "/a", "value": 2.50}"#,
                text.replace("a: 1", "a: 2.50"),
            ),
            (
                r#"{"op": "add", "path": "/list/1", "value": "new"}"#,
                text.replace("- z", "- new\n  - z"),
            ),
            (
                r#"{"op": "add", "path": "/list/0", "value": "w"}"#,
                text.replace("  # first", "  - w\n  # first"),
            ),
            (
                r#"{"op": "add", "path": "/list/-", "value": {"q": []}}"#,
                text.replace("- z", "- z\n  - q: []"),
            ),
            (
                r#"{"op": "remove", "path": "/list/0"}"#,
                text.replace("  # first\n  - x\n", ""),
            ),
            (
                r#"{"op": "move", "from": "/a", "path": "/map/a"}"#,
                text.replace("a: 1 # one\n", "") + "  a: 1 # one\n",
            ),
            (
                r#"{"op": "move", "from": "/list/1", "path": "/list/0"}"#,
                text.replace("  - z\n", "").replace("  # first", "  - z\n  # first"),
            ),
            (
                r#"{"op": "copy", "from": "/map/k", "path": "/map/l"}"#,
                format!("{text}  l: {{v: 1}}\n"),
            ),
            (
                r#"{"op": "test", "path": "/map", "value": {"k": {"v": 1.0}}}"#,
                text.to_string(),
            ),
        ] {
            assert_eq!(patch(text, &format!("[{operation}]")), expected, "{operation}");
        }
        assert_eq!(
            patch("a: [1, 3]\n", r#"[{"op": "add", "path": "/a/1", "value": 2}]"#),
            "a: [1, 2, 3]\n"
        );
        assert_eq!(
            patch("a: [\n  1,\n  3\n]\n", r#"[{"op": "add", "path": "/a/1", "value": 2}]"#),
            "a: [\n  1,\n  2,\n  3\n]\n"
        );
        assert_eq!(
            patch("{\"a\": 1}", r#"[{"op": "add", "path": "/b", "value": {"c": "d"}}]"#),
            "{\"a\": 1, \"b\": {\"c\": \"d\"}}"
        );
        for (text, moved) in [
            ("# top\n{a: 1} # side\n", "# top\nz: 1\n# side\n"),
            (
                "# top\n{a: 1, b: 2} # side\n# end\n",
                "# top\n{b: 2, z: 1} # side\n# end\n",
            ),
            ("a: 1 # x\n...\n# end\n", "z: 1 # x\n...\n# end\n"),
            ("# top\n\na: 1\n", "# top\n\nz: 1\n"),
            (
                "b: 1\n\n# apart\n\n# near\na: 1\n  # below\n",
                "b: 1\nz:\n  # near\n  1\n  # below\n\n# apart\n",
            ),
            ("a: |\n\n...\n# end\n", "z: |\n\n...\n# end\n"),
        ] {
            assert_eq!(patch(text, r#"[{"op": "move", "from": "/a", "path": "/z"}]"#), moved);
        }
        assert_eq!(
            patch("# top\n- a\n", r#"[{"op": "add", "path": "/0", "value": "b"}]"#),
            "# top\n- b\n- a\n"
        );
        assert_eq!(
            patch("- - 1\n  - 2\n", r#"[{"op": "add", "path": "/0/0", "value": 0}]"#),
            "- - 0\n  - 1\n  - 2\n"
        );
    }

    #[test]
    fn a_change_says_if_it_is_an_item_or_a_key() {
        let tree = parse("l: [1, 2]\nm: {0: x, 1: y}\n");
        let mut editor = Editor::new(&tree).unwrap();
        let operations = "[{op: remove, path: /l/0}, {op: add, path: /l/-, value: 3}, {op: remove, path: /m/0}]";
        editor.patch(0, operations).unwrap();
        let changes = editor.finish().unwrap().changes;
        let last: Vec<_> = changes
            .iter()
            .map(|change| change.path.steps().last().unwrap())
            .collect();
        assert_eq!(last, [&Step::Index(0), &Step::Index(1), &Step::Pointer("0".into())]);
    }

    #[test]
    fn a_wrong_patch_changes_nothing() {
        for (operations, expected) in [
            (r#"{"op": "add"}"#, "a list of operations"),
            (
                r#"[{"op": "replace", "path": "/a", "value": 5}, {"op": "test", "path": "/a", "value": 1}]"#,
                "operation 2 of the patch: /a has another value than the test wants, after the operations before it",
            ),
            (r#"[{"op": "test", "path": "/a", "value": "1"}]"#, "another value"),
            (r#"[{"op": "remove", "path": "/x"}]"#, "there is nothing at /x"),
            (
                r#"[{"op": "add", "path": "/x/y", "value": 1}]"#,
                "there is nothing at /x",
            ),
            (r#"[{"op": "add", "path": "/l/3", "value": 1}]"#, "the list has 2 items"),
            (r#"[{"op": "add", "path": "/l/x", "value": 1}]"#, "needs a number or -"),
            (
                r#"[{"op": "move", "from": "/l", "path": "/l/0"}]"#,
                "cannot be moved into itself",
            ),
            (r#"[{"op": "jump", "path": "/a"}]"#, "there is no operation jump"),
            (r#"[{"op": "add", "path": "/a"}]"#, "has no value"),
            (r#"[{"op": "copy", "path": "/a"}]"#, "has no from"),
            (r#"[{"op": "add", "op": "remove", "path": "/a"}]"#, "op appears twice"),
            (r#"[{"op": "remove", "path": "a"}]"#, "does not start with a /"),
            ("[{", "the patch cannot be read"),
        ] {
            let found = patch("a: 1\nl: [1, 2]\n", operations);
            assert!(found.contains(expected), "{operations}: {found}");
        }
    }

    #[test]
    fn a_small_patch_cannot_make_a_huge_text() {
        let long = "x".repeat(1000);
        let copies = "- {op: copy, from: /l, path: /l/-}\n".repeat(40);
        let mut aliases = format!("- {{op: test, path: /a, value: 1, a0: &a0 {long}}}\n");
        for level in 1..=9 {
            let below = level - 1;
            aliases.push_str(&format!(
                "- {{op: test, path: /a, value: 1, a{level}: &a{level} [*a{below}, *a{below}]}}\n"
            ));
        }
        aliases.push_str(&"- {op: add, path: /l/-, value: *a9}\n".repeat(40));
        for operations in [copies, aliases] {
            let found = patch(&format!("a: 1\nl: [{long}]\n"), &operations);
            assert!(found.contains("larger than 1 MiB, so nothing is written"), "{found}");
        }
    }

    #[test]
    fn numbers_are_equal_by_their_value() {
        let tree = parse("[1, 1.0, 1e0, '1', null, ~, true, {a: 1, b: 2}, {b: 2, a: 1}]")
            .valid()
            .unwrap();
        let items: Vec<_> = tree.children(tree.documents()[0].root.unwrap()).collect();
        let is_same = |one: usize, two: usize| is_equal(&tree, items[one], &tree, items[two]);
        assert!(is_same(0, 1) && is_same(1, 2) && is_same(4, 5) && is_same(7, 8));
        assert!(!is_same(0, 3) && !is_same(0, 6) && !is_same(4, 3));
    }
}
