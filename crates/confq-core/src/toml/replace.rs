//! Gives a table or a list new contents. What stays the same keeps its lines and its comments.

use super::data::Data;
use super::delete::delete_one;
use super::edit::{self, Value, change, indent_of, root};
use super::form::is_tables;
use super::packages::{has_requirements, name_in};
use super::scalar::{Quotes, Type, type_of, written};
use super::{Dialect, Origin, parse_toml};
use crate::change::Action;
use crate::compare::decimal;
use crate::editor::Done;
use crate::expected::Checked;
use crate::find::plural;
use crate::lines::{first_break, with_breaks};
use crate::path::{Path, Step};
use crate::problem::{Note, Problem, Result};
use crate::proof::mistake;
use crate::sequence::common;
use crate::suggest::path_of;
use crate::tree::{Kind, NodeId, Tree};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// More changes than this in one list are written at once.
const MOST_STEPS: usize = 200;

/// Goes from the old contents to the new ones in steps. Each step is proven like a change of its own.
struct Replacing<'new, 'text> {
    new: &'new Tree<'text>,
    text: String,
    /// The place in this text, and the one in the whole file.
    places: (Path, Path),
    /// JSON has only texts for dates, and some programs write 1.0 as 1.
    is_from_json: bool,
    newline: &'text str,
}

/// A step that leads from an old list to a new one. The numbers are those of the old items.
enum ListStep {
    Change(usize, NodeId),
    Delete(usize),
    Insert(usize, NodeId),
}

pub(super) fn replace(tree: &Tree, path: &Path, old: NodeId, value: &Value) -> Result<Done> {
    replace_at(tree, path, (old, path_of(tree, old)), value)
}

/// The text, the data and the notes for a value in brackets. It changes in a small text of its own, so that many places can change in
/// one step. `None` if it needs the whole file.
pub(super) fn in_brackets(tree: &Tree, old: NodeId, value: &Value) -> Option<(String, Data, Vec<Note>)> {
    let (text, span) = (tree.text(), tree.node(old).span);
    let is_same_kind = matches!(value.data, Data::Map(_)) == (tree.node(old).kind == Kind::Map);
    let is_long = tree.below(old).count() + value.data.count() > MOST_STEPS;
    if tree.origin(old) != Some(Origin::Inline) || !is_same_kind || is_long {
        return None;
    }
    let before = format!("{}{}v = ", first_break(text), indent_of(text, span.start as usize));
    let small = format!("{before}{}", tree.raw(span));
    let small = parse_toml(&small).valid().ok()?;
    let (_, inside) = small.entries(small.first_root()?).next()?;
    let done = replace_at(&small, &Path::default(), (inside, path_of(tree, old)), value).ok()?;
    let after = parse_toml(&done.text);
    let (_, inside) = after.entries(after.first_root()?).next()?;
    let data = Data::of(&after, inside);
    Some((done.text.strip_prefix(&before)?.to_string(), data, done.notes))
}

/// `true_path` is the place of the old value in the whole file.
fn replace_at(tree: &Tree, path: &Path, (old, true_path): (NodeId, Path), value: &Value) -> Result<Done> {
    let whole = format!("v={}", value.text);
    let new_tree = parse_toml(&whole).valid()?;
    let new = new_tree.entries(root(&new_tree)?).next().map(|(_, node)| node);
    let new = new.ok_or_else(|| Problem::new("other-data", "the new value is empty", mistake()))?;
    check_kind(tree, path, old, &new_tree, new)?;
    let place = path_of(tree, old);
    let mut replacing = Replacing {
        new: &new_tree,
        text: tree.text().to_string(),
        places: (place.clone(), true_path),
        is_from_json: value.has_free_form,
        newline: first_break(tree.text()),
    };
    replacing.all_in_place(&place, new)?;
    replacing.value(&place, new)?;
    let text = replacing.text;
    let after = parse_toml(&text).valid()?;
    let found = after.find(0, &place)?.value;
    let mut expected = Data::of(tree, root(tree)?);
    let is_right = expected.set(&place, Data::of(&after, found))
        && spelling(&after, found, value.has_free_form) == spelling(&new_tree, new, value.has_free_form);
    let data = Data::of(&after, root(&after)?);
    if !is_right || data != expected {
        let message = "something outside of the change would be different";
        return Err(Problem::new("other-data", message, mistake()));
    }
    let comments = after.comments().count();
    let lost = tree.comments().count().saturating_sub(comments);
    let verb = if lost == 1 { "is" } else { "are" };
    let note = || Note::new(format!("{} in the old value {verb} gone", plural(lost, "comment")));
    Ok(Done {
        text,
        checked: Checked {
            nodes: data.count(),
            comments,
        },
        changes: vec![change(path, Action::Replace(value.text.clone()))],
        notes: (lost > 0).then(note).into_iter().collect(),
    })
}

/// A table stays a table, and a list of tables stays one.
fn check_kind(tree: &Tree, path: &Path, old: NodeId, new_tree: &Tree, new: NodeId) -> Result<()> {
    let new_kind = new_tree.node(new).kind;
    let (what, example) = match tree.origin(old) {
        Some(Origin::Inline) => return Ok(()),
        Some(Origin::Tables) if new_kind == Kind::List && is_tables(new_tree, new) => return Ok(()),
        Some(Origin::Tables) => ("a list of tables", "[{ key = \"value\" }]"),
        _ if new_kind == Kind::Map => return Ok(()),
        _ => ("a table", "{ key = \"value\" }"),
    };
    let kind = match new_kind {
        Kind::Map => "a table",
        Kind::List if new_tree.children(new).next().is_none() => "an empty list",
        Kind::List => "a list",
        _ => type_of(new_tree.raw(new_tree.node(new).span)).map_or("a text", Type::name),
    };
    let message = format!("{} is {what}, and the new value is {kind}", path.name());
    let hint = match kind {
        "an empty list" => "delete it instead".into(),
        _ => format!("name a key in it, or write all of it as {example}"),
    };
    Err(Problem::new("whole-table", message, hint).at(tree.place_of(old)))
}

/// The data in one spelling, so that `0xFF` and `255` are the same. `is_from_json` is true if the new value is JSON.
fn spelling(tree: &Tree, id: NodeId, is_from_json: bool) -> String {
    let inside = |id| spelling(tree, id, is_from_json);
    let node = tree.node(id);
    match node.kind {
        Kind::Map => {
            let entry = |(key, value)| format!("{:?}: {}", tree.value(key), inside(value));
            let mut entries: Vec<String> = tree.entries(id).map(entry).collect();
            entries.sort_unstable();
            format!("{{{}}}", entries.join(", "))
        }
        Kind::List => format!("[{}]", tree.children(id).map(inside).collect::<Vec<_>>().join(", ")),
        _ => {
            let raw = tree.raw(node.span);
            let one = || tree.one_spelling_in_toml(id).unwrap_or_default();
            match type_of(raw).unwrap_or(Type::Text) {
                Type::Text => format!("{:?}", tree.value(id)),
                // JSON has a text for these
                Type::Time => {
                    if is_from_json {
                        format!("{raw:?}")
                    } else {
                        one()
                    }
                }
                Type::Float if is_from_json && !raw.contains(|sign: char| sign.is_ascii_digit()) => format!("{raw:?}"),
                Type::Integer if is_from_json => decimal(&one(), 0.0),
                Type::Float if !is_from_json => one() + " with a fraction",
                _ => one(),
            }
        }
    }
}

impl<'new> Replacing<'new, '_> {
    /// Asks something about the text as it is now.
    fn now<Answer>(&self, ask: impl FnOnce(&Tree) -> Result<Answer>) -> Result<Answer> {
        ask(&parse_toml(&self.text).valid()?)
    }

    fn is_same(&self, tree: &Tree, old: NodeId, new: NodeId) -> bool {
        spelling(tree, old, self.is_from_json) == spelling(self.new, new, self.is_from_json)
    }

    fn delete(&mut self, path: &Path) -> Result<()> {
        self.text = delete_one(Dialect::Toml, &self.text, path)?.text;
        Ok(())
    }

    /// Sets a value or adds it. `is_free` is true if confq chooses its form.
    fn set(&mut self, path: &Path, text: &str, is_free: bool) -> Result<()> {
        let mut value = Value::read(text, first_break(&self.text))?;
        value.has_free_form = is_free;
        // without its last table, a file has no line break that a new one could have too
        let has_none = !self.text.contains('\n');
        self.text = edit::set_value(&self.text, path, &value)?;
        if has_none {
            self.text = with_breaks(&self.text, self.newline);
        }
        Ok(())
    }

    fn raw(&self, new: NodeId) -> &'new str {
        self.new.raw(self.new.node(new).span)
    }

    /// Changes all values that stay at their place in one step, because many steps are slow.
    fn all_in_place(&mut self, path: &Path, new: NodeId) -> Result<()> {
        let tree = parse_toml(&self.text).valid()?;
        let mut found = Vec::new();
        self.find_in_place(&tree, tree.find(0, path)?.value, new, &mut found);
        let new = edit::set_all(&tree, found)?;
        self.text = new;
        Ok(())
    }

    fn find_in_place(&self, tree: &Tree, old: NodeId, new: NodeId, found: &mut Vec<(NodeId, Value)>) {
        if self.is_same(tree, old, new) {
            return;
        }
        let is_inline = matches!(tree.origin(old), None | Some(Origin::Inline));
        match (tree.node(old).kind, self.new.node(new).kind) {
            (Kind::Map, Kind::Map) => {
                let entries = by_name(tree, old);
                for (key, value) in self.new.entries(new) {
                    if let Some(old) = entries.get(&*self.new.value(key)) {
                        self.find_in_place(tree, *old, value, found);
                    }
                }
            }
            (Kind::List, Kind::List) if is_inline || is_tables(self.new, new) => {
                let items: Vec<NodeId> = tree.children(old).collect();
                for step in self.steps(tree, &path_of(tree, old), old, new) {
                    if let ListStep::Change(number, item) = step
                        && let Some(old) = items.get(number)
                    {
                        self.find_in_place(tree, *old, item, found);
                    }
                }
            }
            _ if is_inline => {
                let value = Value::read(&self.like_before(tree, old, new), first_break(tree.text()));
                found.extend(value.ok().map(|value| (old, self.formed(value))));
            }
            _ => {}
        }
    }

    fn formed(&self, mut value: Value) -> Value {
        value.has_free_form = self.is_from_json;
        value
    }

    /// Changes a value that is there, only as far as it is different.
    fn value(&mut self, path: &Path, new: NodeId) -> Result<()> {
        enum Way {
            Nothing,
            Entries,
            Items,
            InPlace(String),
            Again,
        }
        let way = self.now(|tree| {
            let old = tree.find(0, path)?.value;
            let is_inline = matches!(tree.origin(old), None | Some(Origin::Inline));
            Ok(match (tree.node(old).kind, self.new.node(new).kind) {
                _ if self.is_same(tree, old, new) => Way::Nothing,
                (Kind::List, Kind::List) if is_inline && self.new.children(new).next().is_none() => {
                    Way::InPlace("[]".into())
                }
                (Kind::Map, Kind::Map) => Way::Entries,
                (Kind::List, Kind::List) if is_inline || is_tables(self.new, new) => Way::Items,
                _ if is_inline => Way::InPlace(self.like_before(tree, old, new)),
                _ => Way::Again,
            })
        })?;
        match way {
            Way::Nothing => Ok(()),
            Way::Entries => self.entries(path, new),
            Way::Items => self.items(path, new),
            Way::InPlace(text) => self.set(path, &text, self.is_from_json),
            Way::Again => {
                self.delete(path)?;
                self.set(path, self.raw(new), self.is_from_json)
            }
        }
    }

    /// The new value with the quotes of the old one. A date and a fraction stay what they are, because JSON cannot write them.
    fn like_before(&self, tree: &Tree, old: NodeId, new: NodeId) -> String {
        let (old, raw) = (tree.raw(tree.node(old).span), self.raw(new));
        let text = self.new.value(new);
        match (type_of(old), type_of(raw)) {
            (Some(Type::Text), Some(Type::Text)) => written(&text, Quotes::of(old), first_break(tree.text())),
            (Some(Type::Time), Some(Type::Text)) if self.is_from_json && type_of(&text) == Some(Type::Time) => {
                text.into_owned()
            }
            (Some(Type::Float), Some(Type::Integer)) if self.is_from_json => format!("{raw}.0"),
            _ => raw.to_string(),
        }
    }

    fn entries(&mut self, path: &Path, new: NodeId) -> Result<()> {
        let kept = by_name(self.new, new);
        let (other, gone) = self.now(|tree| {
            let map = tree.find(0, path)?.value;
            let old = by_name(tree, map);
            let is_other = |(name, value): &(String, NodeId)| {
                let old = old.get(name.as_str());
                old.is_none_or(|old| !self.is_same(tree, *old, *value))
            };
            let new = self.new.entries(new);
            let new = new.map(|(key, value)| (self.new.value(key).into_owned(), value));
            let names = tree.entries(map).map(|(key, _)| tree.value(key).into_owned());
            let gone: Vec<String> = names.filter(|name| !kept.contains_key(name.as_str())).collect();
            let is_there = |(name, value): (String, NodeId)| (old.contains_key(name.as_str()), name, value);
            Ok((new.filter(is_other).map(is_there).collect::<Vec<_>>(), gone))
        })?;
        for (is_there, name, value) in other {
            let here = path.join(Step::Key(name));
            if is_there {
                self.value(&here, value)?;
            } else {
                self.set(&here, self.raw(value), self.is_from_json)?;
            }
        }
        for name in gone {
            self.delete(&path.join(Step::Key(name)))?;
        }
        // the last entry of [a.b] takes a with it
        if kept.is_empty() && self.now(|tree| Ok(tree.find(0, path).is_err()))? {
            self.set(path, "{}", true)?;
        }
        Ok(())
    }

    fn items(&mut self, path: &Path, new: NodeId) -> Result<()> {
        let (steps, is_inline) = self.now(|tree| {
            let old = tree.find(0, path)?.value;
            let is_inline = tree.origin(old) != Some(Origin::Tables);
            Ok((self.steps(tree, path, old, new), is_inline))
        })?;
        if is_inline && steps.len() > MOST_STEPS {
            return self.set(path, self.raw(new), true);
        }
        // from the end, so that the numbers in front stay right
        for step in steps.into_iter().rev() {
            match step {
                ListStep::Change(number, item) => self.value(&path.join(Step::Index(number)), item)?,
                ListStep::Delete(number) => self.delete(&path.join(Step::Index(number)))?,
                ListStep::Insert(number, item) => {
                    let value = self.formed(Value::read(self.raw(item), first_break(&self.text))?);
                    self.text = edit::insert(&self.text, path, number, value)?;
                }
            }
        }
        Ok(())
    }

    /// First come the items that are the same, then those with the same name, then those at the same place.
    fn steps(&self, tree: &Tree, path: &Path, old: NodeId, new: NodeId) -> Vec<ListStep> {
        let old: Vec<NodeId> = tree.children(old).collect();
        let new: Vec<NodeId> = self.new.children(new).collect();
        let below = path.steps().iter().skip(self.places.0.steps().len());
        let is_requirement = has_requirements(&self.places.1.steps().iter().chain(below).cloned().collect());
        let spellings = |tree: &Tree, items: &[NodeId]| -> Vec<String> {
            let one = |item: &NodeId| spelling(tree, *item, self.is_from_json);
            items.iter().map(one).collect()
        };
        let names = |tree: &Tree, items: &[NodeId]| -> Vec<Option<String>> {
            let one = |item: &NodeId| name_of(tree, *item, is_requirement);
            items.iter().map(one).collect()
        };
        let (old_names, new_names) = (names(tree, &old), names(self.new, &new));
        let name = |names: &[Option<String>], number: usize| names.get(number).cloned().flatten();
        let (old_spellings, new_spellings) = (spellings(tree, &old), spellings(self.new, &new));
        let same = common(&old_spellings, &new_spellings);
        let pairs = with_more_pairs(same, (old.len(), new.len()), |old, new| {
            // an item without a name is like no other one
            let one = |number| name(&old_names, number).ok_or((0, number));
            let two = |number| name(&new_names, number).ok_or((1, number));
            common(&old.map(one).collect::<Vec<_>>(), &new.map(two).collect::<Vec<_>>())
        });
        let pairs = with_more_pairs(pairs, (old.len(), new.len()), |places, others| {
            let has_same_count = places.len() == others.len();
            let fits = |(one, two): &(usize, usize)| {
                let is_alike = || match (old.get(*one), new.get(*two)) {
                    (Some(one), Some(two)) => self.is_alike(tree, *one, *two),
                    _ => false,
                };
                let has_name = name(&old_names, *one).is_some() || name(&new_names, *two).is_some();
                !has_name || has_same_count && is_alike()
            };
            let start = (places.start, others.start);
            let pairs = places.zip(others).filter(fits);
            pairs.map(|(one, two)| (one - start.0, two - start.1)).collect()
        });
        let mut steps = Vec::new();
        for (places, others) in gaps(&pairs, (old.len(), new.len())) {
            let (next, last) = (places.end, others.end);
            steps.extend(places.map(ListStep::Delete));
            let items = new.get(others).unwrap_or_default();
            steps.extend(items.iter().map(|item| ListStep::Insert(next, *item)));
            if next < old.len()
                && old_spellings.get(next) != new_spellings.get(last)
                && let Some(item) = new.get(last)
            {
                steps.push(ListStep::Change(next, *item));
            }
        }
        steps
    }

    /// True for two maps that have half of their entries in common.
    fn is_alike(&self, tree: &Tree, old: NodeId, new: NodeId) -> bool {
        let entries = |tree: &Tree, map: NodeId| -> HashSet<(String, String)> {
            let entry = |(key, value)| (tree.value(key).into_owned(), spelling(tree, value, self.is_from_json));
            tree.entries(map).map(entry).collect()
        };
        let (old, new) = (entries(tree, old), entries(self.new, new));
        old.intersection(&new).count() * 2 >= old.len().max(new.len()).max(1)
    }
}

/// The values of a map with their names.
fn by_name<'tree>(tree: &'tree Tree, map: NodeId) -> HashMap<Cow<'tree, str>, NodeId> {
    tree.entries(map).map(|(key, value)| (tree.value(key), value)).collect()
}

type Pairs = Vec<(usize, usize)>;

/// The places between the pairs, in the old list and in the new one.
fn gaps(pairs: &Pairs, ends: (usize, usize)) -> Vec<(Range<usize>, Range<usize>)> {
    let starts = pairs.iter().map(|(old, new)| (old + 1, new + 1));
    let starts = [(0, 0)].into_iter().chain(starts);
    let ends = pairs.iter().copied().chain([ends]);
    starts
        .zip(ends)
        .map(|(start, end)| (start.0..end.0, start.1..end.1))
        .collect()
}

/// Looks for more pairs between the ones that are known. `find` counts from the start of its ranges.
fn with_more_pairs(known: Pairs, ends: (usize, usize), find: impl Fn(Range<usize>, Range<usize>) -> Pairs) -> Pairs {
    let mut pairs = Pairs::new();
    for (number, (old, new)) in gaps(&known, ends).into_iter().enumerate() {
        let start = (old.start, new.start);
        let found = find(old, new);
        pairs.extend(found.into_iter().map(|(old, new)| (start.0 + old, start.1 + new)));
        pairs.extend(known.get(number));
    }
    pairs
}

/// What an item is known by, such as the name of a `[[bin]]` or of a package.
fn name_of(tree: &Tree, item: NodeId, is_requirement: bool) -> Option<String> {
    if tree.node(item).kind == Kind::Map {
        return ["name", "id", "key", "module"].into_iter().find_map(|wanted| {
            let mut entries = tree.entries(item);
            let (_, value) = entries.find(|(key, _)| tree.value(*key) == wanted)?;
            Some(spelling(tree, value, true))
        });
    }
    let text = tree.value(item);
    let name = name_in(&text).filter(|_| is_requirement)?;
    Some(name.to_lowercase().replace(['_', '.'], "-"))
}
