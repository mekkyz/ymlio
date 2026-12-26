//! Gives a block of HCL new contents. What stays the same keeps its lines and its comments.

use super::data::Data;
use super::delete::{delete_all, delete_one};
use super::edit::{self, change, new_value, root};
use super::{Dialect, Origin, hcl, hcl_add};
use crate::change::Action;
use crate::editor::{Done, ReadAs, SetOptions};
use crate::entries::Places;
use crate::expected::Checked;
use crate::find::plural;
use crate::path::{Path, Step};
use crate::problem::{Note, Problem, Result};
use crate::proof::mistake;
use crate::second_opinion;
use crate::suggest::path_of;
use crate::tree::{Kind, NodeId, Style, Tree};
use crate::write::is_json;
use std::collections::HashSet;

/// JSON in the dialect of Terraform, where `"${var.x}"` is the expression `var.x`, as `--format json` writes it.
pub(super) fn from_json(text: &str) -> Option<String> {
    let tree = crate::parse(text).valid().ok()?;
    let has_more = text.contains(':') || text.contains("${");
    let is_known = text.starts_with(['{', '[']) && has_more && is_json(&Places::new(&tree));
    is_known
        .then(|| tree.first_root().map(|root| of_json(&tree, root)))
        .flatten()
}

/// True for one value as it is written in HCL, such as `var.size` or `[1, 2]`.
pub fn is_hcl_value(text: &str) -> bool {
    let whole = format!("v={}\n", text.trim_matches([' ', '\t', '\r', '\n']));
    let tree = hcl::parse_hcl(&whole);
    let is_one = tree.first_root().is_some_and(|root| tree.entries(root).count() == 1);
    is_one && tree.problems().is_empty() && second_opinion::mistake(&tree).is_none()
}

pub(crate) fn of_json(tree: &Tree, id: NodeId) -> String {
    let text = tree.value(id);
    let inside = |id| {
        let text = of_json(tree, id);
        // nothing can follow on the line of an end mark
        if hcl::ends_with_mark(&text) { text + "\n" } else { text }
    };
    let list = |items: Vec<String>| items.join(", ");
    match tree.node(id).kind {
        Kind::Map if tree.node(id).first.is_none() => "{}".into(),
        Kind::Map => {
            let entry = |(key, value)| {
                let key = tree.value(key);
                // such as (var.name) = 1
                let is_calculated = |key: &&str| !hcl::is_name(key) && !hcl::is_reference(key);
                let key = match hcl::only_expression(&key).filter(is_calculated) {
                    Some(key) => key.to_string(),
                    // Terraform refuses { var.name = 1 }
                    None => hcl::written_key(&key),
                };
                format!("{key} = {}", inside(value))
            };
            format!("{{ {} }}", list(tree.entries(id).map(entry).collect()))
        }
        Kind::List => format!("[{}]", list(tree.children(id).map(inside).collect())),
        _ if tree.node(id).style != Style::Double => text.into_owned(),
        _ => hcl::only_expression(&text).map_or_else(|| hcl::written(&text, false), ToString::to_string),
    }
}

/// Goes from the old contents to the new ones in steps. Each step is proven like a change of its own.
struct Replacing<'new, 'text> {
    new: &'new Tree<'text>,
    text: String,
    dialect: Dialect,
}

pub(super) fn replace(tree: &Tree, path: &Path, old: NodeId, value: &str, read_as: ReadAs) -> Result<Done> {
    let dialect = tree.dialect().unwrap_or_default();
    let new = new_value(tree, path, None, value, read_as)?;
    let is_list = tree.is_list_of_blocks(old) || new.kind == "a list" && tree.is_only_block(old, path);
    if new.entries.is_none() && !(is_list && new.kind == "a list") {
        let what = if is_list { "a list of blocks" } else { "a block" };
        let message = format!("{} is {what}, and the new value is {}", path.name(), new.kind);
        let hint = "name a key in it, or write all of it as { key = \"value\" }";
        return Err(Problem::new("whole-table", message, hint).at(tree.place_of(old)));
    }
    if new.kind == "a list" && new.text.trim_start_matches('[').trim_start().starts_with(']') {
        return delete_one(dialect, tree.text(), path);
    }
    let place = path_of(tree, old);
    let whole = format!("v={}\n", new.text);
    let new_tree = dialect.parse(&whole).valid()?;
    let new_node = new_tree.entries(root(&new_tree)?).next().map(|(_, node)| node);
    let mut replacing = Replacing {
        new: &new_tree,
        text: tree.text().to_string(),
        dialect,
    };
    let Some(new_node) = new_node else {
        return Err(Problem::new("other-data", "the new value is empty", mistake()));
    };
    if let Some(key) = key_there_twice(&new_tree, new_node) {
        let message = format!("the new value has the key {} twice", new_tree.value(key));
        return Err(Problem::new("double-key", message, "remove one of them"));
    }
    if is_list {
        replacing.items(&place, new_node)?;
    } else {
        replacing.entries(&place, new_node)?;
    }
    let text = replacing.text;
    let after = dialect.parse(&text).valid()?;
    let found = after.find(0, &place).ok().map(|found| found.value);
    let mut expected = Data::of(tree, root(tree)?);
    let is_right = match found {
        Some(found) => expected.set(&place, Data::of(&after, found)) && is_same((&after, found), (&new_tree, new_node)),
        None => expected.delete(&place) && new_tree.children(new_node).next().is_none(),
    };
    let data = Data::of(&after, root(&after)?);
    if !is_right || data != expected {
        let message = "something outside of the change would be different";
        return Err(Problem::new("other-data", message, mistake()));
    }
    let comments = after.comments().count();
    let lost = tree.comments().count().saturating_sub(comments);
    let verb = if lost == 1 { "is" } else { "are" };
    let note = || Note::new(format!("{} in the old value {verb} gone", plural(lost, "comment")));
    let mut notes = edit::notes_on_words(tree, path, &new, read_as);
    notes.extend((lost > 0).then(note));
    Ok(Done {
        checked: Checked {
            nodes: data.count(),
            comments,
        },
        changes: vec![change(path, Action::Replace(new.text))],
        notes: if text == tree.text() { Vec::new() } else { notes },
        text,
    })
}

/// `f(x)` and `"f(x)"` cannot be told apart in a path.
fn key_there_twice(tree: &Tree, id: NodeId) -> Option<NodeId> {
    tree.below(id).find_map(|map| {
        let mut known = HashSet::new();
        let mut keys = tree.entries(map).map(|(key, _)| key);
        keys.find(|key| !known.insert(tree.value(*key)))
    })
}

/// True for a list that can stand for blocks.
fn is_blocks(tree: &Tree, id: NodeId) -> bool {
    let mut items = tree.children(id).peekable();
    let is_filled = tree.node(id).kind == Kind::List && items.peek().is_some();
    is_filled && items.all(|item| tree.node(item).kind == Kind::Map)
}

/// Adds a block with other blocks in it, which are lists in the new value. `None` for anything else.
pub(super) fn add_with_blocks(tree: &Tree, path: &Path, value: &str, options: SetOptions) -> Result<Option<Done>> {
    if !tree.is_hcl() {
        return Ok(None);
    }
    let new = new_value(tree, path, None, value, options.read_as)?;
    let dialect = tree.dialect().unwrap_or_default();
    let whole = format!("v={}\n", new.text);
    let new_tree = dialect.parse(&whole).valid()?;
    let new_node = new_tree.entries(root(&new_tree)?).next().map(|(_, node)| node);
    let has_blocks = |node: &NodeId| new_tree.below(*node).any(|id| is_blocks(&new_tree, id));
    let Some(new_node) = new_node.filter(has_blocks) else {
        return Ok(None);
    };
    // the lines of the block come together, so that they are aligned
    let block = if is_blocks(&new_tree, new_node) {
        new_tree.children(new_node).next().unwrap_or(new_node)
    } else {
        new_node
    };
    let raw = |id: NodeId| new_tree.raw(new_tree.node(id).span);
    let lines = new_tree.entries(block).filter(|(_, value)| !has_blocks(value));
    let lines = lines.map(|(key, value)| format!("{} = {}\n", raw(key), raw(value)));
    let options_for_steps = SetOptions {
        read_as: ReadAs::Yaml,
        ..options
    };
    let start = format!("{{\n{}}}", lines.collect::<String>());
    let first = edit::set_in_hcl(dialect, tree.text(), path, &start, options_for_steps)?;
    let Some(place) = first.changes.first().map(|change| change.path.clone()) else {
        return Ok(None);
    };
    let before = dialect.parse(&first.text).valid()?;
    if !before.is_block(before.find(0, &place)?.value) {
        return Ok(None);
    }
    let mut replacing = Replacing {
        new: &new_tree,
        text: first.text.clone(),
        dialect,
    };
    if before.is_only_block(before.find(0, &place)?.value, &place) {
        replacing.items(&place, new_node)?;
    } else {
        replacing.entries(&place, new_node)?;
    }
    let text = replacing.text;
    let after = dialect.parse(&text).valid()?;
    let found = after.find(0, &place)?.value;
    let mut expected = Data::of(&before, root(&before)?);
    let is_right = expected.set(&place, Data::of(&after, found)) && is_same((&after, found), (&new_tree, new_node));
    let data = Data::of(&after, root(&after)?);
    if !is_right || data != expected {
        let message = "something outside of the change would be different";
        return Err(Problem::new("other-data", message, mistake()));
    }
    let mut notes = first.notes;
    notes.extend(edit::notes_on_words(tree, &place, &new, options.read_as));
    Ok(Some(Done {
        checked: Checked {
            nodes: data.count(),
            comments: after.comments().count(),
        },
        changes: vec![change(&place, Action::Add(new.text))],
        notes,
        text,
    }))
}

/// The same data. An expression means the same with another layout, and one block is a list of one.
fn is_same((old, one): (&Tree, NodeId), (new, two): (&Tree, NodeId)) -> bool {
    let is_inside = |one, two| is_same((old, one), (new, two));
    match (old.node(one).kind, new.node(two).kind) {
        (Kind::Map, Kind::Map) => {
            let mut entries = old.entries(one);
            let other = |name: &str| new.entries(two).find(|(key, _)| new.value(*key) == name);
            old.entries(one).count() == new.entries(two).count()
                && entries.all(|(key, value)| other(&old.value(key)).is_some_and(|(_, other)| is_inside(value, other)))
        }
        (Kind::List, Kind::List) => {
            let count = old.children(one).count();
            count == new.children(two).count() && old.children(one).zip(new.children(two)).all(|(a, b)| is_inside(a, b))
        }
        (Kind::Map, Kind::List) if old.is_block(one) => {
            let mut items = new.children(two);
            matches!((items.next(), items.next()), (Some(only), None) if is_inside(one, only))
        }
        (Kind::Scalar, Kind::Scalar) => match (old.meaning_of_expression(one), new.meaning_of_expression(two)) {
            (None, None) => Data::of(old, one) == Data::of(new, two),
            (one, two) => one == two,
        },
        _ => false,
    }
}

impl Replacing<'_, '_> {
    /// Asks something about the text as it is now.
    fn now<Answer>(&self, ask: impl FnOnce(&Tree) -> Result<Answer>) -> Result<Answer> {
        ask(&self.dialect.parse(&self.text).valid()?)
    }

    fn delete(&mut self, path: &Path) -> Result<()> {
        self.text = delete_one(self.dialect, &self.text, path)?.text;
        Ok(())
    }

    fn set(&mut self, path: &Path, new: NodeId) -> Result<()> {
        let options = SetOptions {
            read_as: ReadAs::Yaml,
            creates_path: true,
        };
        let value = self.new.raw(self.new.node(new).span);
        self.text = edit::set_in_hcl(self.dialect, &self.text, path, value, options)?.text;
        Ok(())
    }

    /// The entries of a block or of a map in braces.
    fn entries(&mut self, path: &Path, new: NodeId) -> Result<()> {
        let names = |tree: &Tree, map| tree.entries(map).map(|(key, _)| tree.value(key).into_owned()).collect();
        let old: Vec<String> = self.now(|tree| Ok(names(tree, tree.find(0, path)?.value)))?;
        for (key, value) in self.new.entries(new) {
            let name = self.new.value(key);
            let is_there = old.iter().any(|old| *old == name);
            let here = path.join(Step::Key(name.to_string()));
            self.entry(&here, value, is_there)?;
            if !is_there {
                self.keep_form(&here, key)?;
            }
        }
        let kept: Vec<String> = names(self.new, new);
        let gone = old.into_iter().filter(|name| !kept.contains(name));
        let gone: Vec<Path> = gone.map(|name| path.join(Step::Key(name))).collect();
        self.text = delete_all(self.dialect, &self.text, &gone)?;
        Ok(())
    }

    /// A path does not tell the text `"f(x)"` from the expression `f(x)`.
    fn keep_form(&mut self, path: &Path, key: NodeId) -> Result<()> {
        let wanted = self.new.raw(self.new.node(key).span);
        let is_text = |raw: &str| raw.starts_with('"') || hcl::is_name(raw);
        let span = self.now(|tree| {
            let found = tree.find(0, path).ok().and_then(|found| found.key);
            let span = found.map(|key| tree.node(key).span);
            Ok(span.filter(|span| is_text(tree.raw(*span)) != is_text(wanted)))
        })?;
        if let Some(span) = span {
            // the = stays below the others
            let width = (span.end - span.start) as usize;
            self.text
                .replace_range(span.start as usize..span.end as usize, &format!("{wanted:<width$}"));
        }
        Ok(())
    }

    fn entry(&mut self, path: &Path, new: NodeId, is_there: bool) -> Result<()> {
        let kind = self.new.node(new).kind;
        if !is_there {
            return match self.now(|tree| hcl_add::count_labels(tree, path))? {
                Some(labels) => self.new_blocks(path, new, labels),
                None => self.set(path, new),
            };
        }
        enum Way {
            Nothing,
            Items,
            Entries,
            Whole,
        }
        let way = self.now(|tree| {
            let old = tree.find(0, path)?.value;
            let is_map = tree.node(old).kind == Kind::Map && tree.children(old).next().is_some();
            Ok(match tree.origin(old) {
                _ if is_same((tree, old), (self.new, new)) => Way::Nothing,
                Some(Origin::Header | Origin::Tables) => Way::Items,
                Some(Origin::Implied) if kind == Kind::Map => Way::Entries,
                Some(Origin::Inline) if kind == Kind::Map && is_map => Way::Entries,
                _ => Way::Whole,
            })
        })?;
        match way {
            Way::Nothing => Ok(()),
            Way::Items => self.items(path, new),
            Way::Entries => self.entries(path, new),
            Way::Whole => self.set(path, new),
        }
    }

    /// Blocks for a new name, each label is a step on the way to them.
    fn new_blocks(&mut self, path: &Path, new: NodeId, labels: usize) -> Result<()> {
        if labels > 0 && self.new.node(new).kind == Kind::Map {
            let entries: Vec<(NodeId, NodeId)> = self.new.entries(new).collect();
            return entries.into_iter().try_for_each(|(key, value)| {
                let label = Step::Key(self.new.value(key).into_owned());
                self.new_blocks(&path.join(label), value, labels - 1)
            });
        }
        if is_blocks(self.new, new) {
            self.add(path, new, 0)
        } else {
            self.set(path, new)
        }
    }

    /// All blocks with the same name. The new value is a list, or a map for a single one.
    fn items(&mut self, path: &Path, new: NodeId) -> Result<()> {
        let items: Vec<NodeId> = match self.new.node(new).kind {
            Kind::List => self.new.children(new).collect(),
            _ => vec![new],
        };
        if items.iter().any(|item| self.new.node(*item).kind != Kind::Map) {
            let message = format!("{path} is a block, so its new value has to be a map");
            return Err(Problem::new("not-a-map", message, "write it as { key = \"value\" }"));
        }
        if items.is_empty() {
            return self.delete(path);
        }
        // blocks that are only removed leave the others alone
        let (count, removed) = self.now(|tree| {
            let old = tree.find(0, path)?.value;
            let blocks: Vec<NodeId> = match tree.node(old).kind {
                Kind::List => tree.children(old).collect(),
                _ => vec![old],
            };
            let mut rest = items.iter().peekable();
            let is_gone = |block: &NodeId| {
                rest.next_if(|item| is_same((tree, *block), (self.new, **item)))
                    .is_none()
            };
            let gone: Vec<bool> = blocks.iter().map(is_gone).collect();
            let removed = rest.next().is_none().then_some(gone);
            Ok((blocks.len(), removed))
        })?;
        if let Some(removed) = removed {
            let gone = removed.iter().enumerate().rev().filter(|(_, is_gone)| **is_gone);
            return gone
                .map(|(number, _)| number)
                .try_for_each(|number| self.delete(&path.join(Step::Index(number))));
        }
        for (number, item) in items.iter().take(count).enumerate() {
            self.entries(&path.join(Step::Index(number)), *item)?;
        }
        for number in (items.len()..count).rev() {
            self.delete(&path.join(Step::Index(number)))?;
        }
        self.add(path, new, count)
    }

    /// Adds a block for each item after the first ones.
    fn add(&mut self, path: &Path, new: NodeId, first: usize) -> Result<()> {
        if self.new.node(new).kind != Kind::List {
            return Ok(());
        }
        let items: Vec<NodeId> = self.new.children(new).skip(first).collect();
        items
            .into_iter()
            .try_for_each(|item| self.set(&path.join(Step::NewItem), item))
    }
}
