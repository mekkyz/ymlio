//! Renames keys. A table can have its name in many lines, and all of them change.

use super::data::Data;
use super::edit::{Plan, change, key_of, prove, root};
use super::scalar::{Quotes, written, written_key};
use super::{Statement, parse_toml};
use crate::change::{Action, Edit};
use crate::editor::Done;
use crate::mentions::{is_key, is_name_of};
use crate::path::Path;
use crate::problem::{Problem, Result};
use crate::rename::{note_about, shown};
use crate::suggest::path_of;
use crate::text::{Span, offset};
use crate::tree::{Kind, NodeId, Tree};
use std::collections::HashMap;
use std::ops::Range;

pub(crate) fn rename(text: &str, places: &[(usize, Path)], name: &str) -> Result<Done> {
    let tree = parse_toml(text).valid()?;
    let mut keys = Vec::new();
    for (_, path) in places {
        let value = tree.find(0, path)?.value;
        let Some(key) = key_of(&tree, value) else {
            let message = format!("{} has no key, so it cannot be renamed", path.name());
            return Err(Problem::new("wrong-key", message, "").at(tree.place_of(value)));
        };
        if tree.value(key) != name && !keys.contains(&(key, value)) {
            keys.push((key, value));
        }
    }
    check(&tree, &keys, name)?;
    let mut expected = Data::of(&tree, root(&tree)?);
    let mut paths: Vec<_> = keys.iter().map(|(_, value)| path_of(&tree, *value)).collect();
    let changes = paths.iter().map(|path| change(path, Action::Rename(name.to_string())));
    let changes = changes.collect();
    // an inner key is still found if the one around it has its old name
    paths.sort_by_key(|path| std::cmp::Reverse(path.steps().len()));
    for path in &paths {
        if !expected.rename(path, name) {
            return Err(Problem::new("no-such-key", format!("there is nothing at {path}"), ""));
        }
    }
    let edits = spans(&tree, &keys).into_iter().map(|span| Edit {
        span,
        text: key_like(tree.raw(span), name),
    });
    let plan = Plan {
        edits: edits.collect(),
        notes: Vec::new(),
        changes,
        expected,
    };
    let mut done = prove(&tree, plan)?;
    if let Some((key, _)) = keys.first() {
        let old = tree.value(*key);
        let after = parse_toml(&done.text);
        let is_other = |id: NodeId| !keys.iter().any(|(key, _)| *key == id) && means(&tree, id, &old);
        let others = tree
            .roots()
            .flat_map(|root| tree.below(root))
            .filter(|id| is_other(*id))
            .map(|id| (id, id));
        done.notes.extend(note_about((&tree, &after), &old, others));
    }
    Ok(done)
}

fn check(tree: &Tree, keys: &[(NodeId, NodeId)], name: &str) -> Result<()> {
    let mut maps = Vec::new();
    for (key, value) in keys {
        let map = tree.parent(*value);
        let same = map.and_then(|map| tree.entries(map).find(|(other, _)| tree.value(*other) == name));
        let reason = match same {
            Some((same, _)) => {
                let line = tree.place_of(same).line;
                format!("the key {} is there already, on line {line}", shown(name))
            }
            None if maps.contains(&map) => "another key of the same map would get this name too".into(),
            None => {
                maps.push(map);
                continue;
            }
        };
        let message = format!("{} cannot be renamed: {reason}", path_of(tree, *value));
        return Err(Problem::new("wrong-key", message, "").at(tree.place_of(*key)));
    }
    Ok(())
}

/// Every place where one of the keys is written, such as `a` in `[a]`, `[a.b]` and `a.c = 1`.
fn spans(tree: &Tree, keys: &[(NodeId, NodeId)]) -> Vec<Span> {
    let names: HashMap<NodeId, NodeId> = keys.iter().map(|(key, value)| (*value, *key)).collect();
    let lines = tree.statements().iter().chain(tree.pairs_in_brackets());
    let all = lines.flat_map(|line| keys_of(tree, line));
    all.filter(|(_, value)| names.contains_key(value))
        .map(|(span, _)| span)
        .collect()
}

/// The keys of a line with their values, the last one first.
pub(super) fn keys_of<'a>(tree: &'a Tree, line: &'a Statement) -> impl Iterator<Item = (Span, NodeId)> + 'a {
    let around = std::iter::successors(Some(line.node), |id| tree.parent(*id));
    let has_key = |id: &NodeId| tree.parent(*id).is_some_and(|map| tree.node(map).kind == Kind::Map);
    line.keys.iter().rev().copied().zip(around.filter(has_key))
}

/// The new key in the quotes of the old one, if it had some.
fn key_like(old: &str, name: &str) -> String {
    let quotes = Quotes::of(old);
    let fits = !name.contains(['\'', '"', '\\']) && !name.contains(char::is_control);
    if old.starts_with(['\'', '"']) && fits {
        written(name, quotes, "\n")
    } else {
        written_key(name)
    }
}

/// True for a key and the value of `name`, and in `[features]` of a `Cargo.toml` also for `dep:name`, `name/std` and `name?/std`.
pub(super) fn means(tree: &Tree, id: NodeId, name: &str) -> bool {
    if tree.node(id).kind != Kind::Scalar {
        return false;
    }
    let text = tree.value(id);
    if package_of(&text) != name && text != name {
        return false;
    }
    let path = path_of(tree, id);
    let is_feature = path.steps().first().and_then(|step| step.as_key()) == Some("features");
    // the note would tell what any other value is, also a password
    is_feature || text == name && (is_key(tree, id) || is_name_of(tree, id))
}

/// The package that a feature such as `dep:name`, `name/std` or `name?/std` is about.
pub(super) fn package_of(feature: &str) -> &str {
    let name = feature.split_once('/').map_or(feature, |(before, _)| before);
    name.strip_prefix("dep:").unwrap_or(name).trim_end_matches('?')
}

impl Tree<'_> {
    /// The key at an offset of a TOML text or right before it, also in a header, and the place where it is written.
    pub fn toml_key_at(&self, at: usize) -> Option<(NodeId, Range<usize>)> {
        let lines = self.statements().iter().chain(self.pairs_in_brackets());
        let mut keys = lines.flat_map(|line| keys_of(self, line));
        let (span, value) = keys.find(|(span, _)| (span.start..=span.end).contains(&offset(at)))?;
        Some((key_of(self, value)?, span.range()))
    }

    /// The value of the key at an offset of a line, or of the last key in a header. `None` if this line says nothing about it.
    pub(crate) fn value_of_key_in_toml(&self, line: &Range<usize>, at: Option<usize>) -> Option<NodeId> {
        let is_there = |statement: &&Statement| line.contains(&(statement.span.start as usize));
        let mut all = self.statements().iter().chain(self.pairs_in_brackets());
        match at {
            Some(at) => all.find_map(|statement| {
                let mut keys = keys_of(self, statement);
                keys.find(|(span, _)| span.range().contains(&at))
                    .map(|(_, value)| value)
            }),
            None => {
                let header = all.find(is_there).filter(|statement| statement.is_header)?;
                keys_of(self, header).next().map(|(_, value)| value)
            }
        }
    }
}
