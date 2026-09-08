//! New maps and lists from JSON or YAML, in the form that most people give them in TOML.

use super::json::from_json;
use super::packages::is_for_dependencies;
use super::parse_toml;
use super::scalar::{NORMAL, Type, type_of, written, written_key};
use crate::change::{Edit, apply};
use crate::parser::parse_json_value;
use crate::path::{Path, Step};
use crate::problem::{Problem, Result};
use crate::suggest::path_of;
use crate::to_json::JsonWriter;
use crate::tree::{Kind, NodeId, Tree};

/// Most lists that are longer than this have a line for each item.
const LONGEST: usize = 80;

/// A map or a list of JSON or YAML as TOML on one line. `None` for anything else, and if it cannot be read.
pub(super) fn from_yaml(text: &str, is_text: impl Fn(&Path, Type) -> bool) -> Option<Result<String>> {
    if !text.trim_start().starts_with(['{', '[']) {
        return None;
    }
    if let Some(json) = parse_json_value(text) {
        let root = json.first_root()?;
        return match json.valid() {
            Ok(json) if json.comments().next().is_some() => Some(Err(comment_problem())),
            Ok(json) => Some(from_json(&json, root)),
            // the message about TOML would ask for a =
            Err(problem) => starts_like_json(text).then(|| Err(problem.without_place())),
        };
    }
    let tree = crate::parse(text).valid().ok()?;
    let [document] = tree.documents() else { return None };
    let root = document.root.filter(|root| tree.node(*root).is_collection())?;
    let is_simple = |id: NodeId| {
        let node = tree.node(id);
        let is_absent = node.is_plain() && node.span.is_empty();
        let mut keys = tree.entries(id).map(|(key, _)| key);
        !is_absent && tree.bare_action(id).is_none() && keys.all(|key| tree.node(key).kind == Kind::Scalar)
    };
    if !tree.below(root).all(is_simple) {
        return None;
    }
    if tree.comments().next().is_some() {
        return Some(Err(comment_problem()));
    }
    let mut writer = JsonWriter::new(&tree);
    let json = writer.write(root, &Path::default());
    let json = json.map_err(Problem::without_place);
    if writer.lost_tags() > 0 {
        return None;
    }
    Some(json.and_then(|json| {
        let json = parse_json_value(&json).ok_or_else(|| Problem::new("wrong-value", "this is no JSON", ""))?;
        let root = json
            .first_root()
            .ok_or_else(|| Problem::new("no-value", "there is no value", ""))?;
        with_texts(&from_json(&json, root)?, is_text)
    }))
}

fn comment_problem() -> Problem {
    Problem::new(
        "several-values",
        "a comment stands beside the new value",
        "leave it out",
    )
}

/// `{"a": ` can only be JSON.
fn starts_like_json(text: &str) -> bool {
    let key = text.trim_start().strip_prefix('{').map(str::trim_start);
    let behind = key.and_then(|key| key.strip_prefix('"')?.split_once('"'));
    behind.is_some_and(|(_, behind)| behind.trim_start().starts_with(':'))
}

/// Puts quotes around the numbers that have to be texts at their place, such as the version of a package.
fn with_texts(value: &str, is_text: impl Fn(&Path, Type) -> bool) -> Result<String> {
    let whole = format!("v={value}");
    let tree = parse_toml(&whole).valid().map_err(Problem::without_place)?;
    let maps = tree.first_root().into_iter().flat_map(|root| tree.below(root));
    let values = maps.flat_map(|map| tree.entries(map)).map(|(_, value)| value);
    let values = values.filter(|id| {
        let steps = path_of(&tree, *id).steps().iter().skip(1).cloned().collect();
        let kind = type_of(tree.raw(tree.node(*id).span)).filter(|_| !tree.node(*id).is_collection());
        kind.is_some_and(|kind| is_text(&steps, kind))
    });
    let edit = |id: NodeId| Edit {
        span: tree.node(id).span,
        text: written(&tree.value(id), NORMAL, "\n"),
    };
    let edits: Vec<Edit> = values.map(edit).collect();
    Ok(apply(&whole, &edits)?.split_off(2))
}

/// True for a map, or for a list that has only maps.
pub(super) fn is_tables(tree: &Tree, id: NodeId) -> bool {
    let is_map = |id: NodeId| tree.node(id).kind == Kind::Map;
    let mut items = tree.children(id).peekable();
    is_map(id) || tree.node(id).kind == Kind::List && items.peek().is_some() && items.all(is_map)
}

/// True for an entry that nearly everybody writes in brackets, such as a package or the authors.
pub(super) fn is_in_brackets(path: &Path, is_list: bool) -> bool {
    let mut keys = path.steps().iter().rev().filter_map(Step::as_key);
    let last = keys.next().unwrap_or_default();
    if keys.any(is_for_dependencies) {
        return true;
    }
    let around = path.split_last().map(|(around, _)| around).unwrap_or_default();
    let around = around.steps().last().and_then(Step::as_key).unwrap_or_default();
    matches!(around, "crates-io" | "dynamic" | "sources")
        || if is_list {
            matches!(last, "authors" | "include" | "maintainers" | "packages")
        } else {
            matches!(last, "license" | "readme")
        }
}

/// Writes a map or a list of maps with headers.
pub(super) struct Headers<'new, 'text> {
    pub(super) tree: &'new Tree<'text>,
    pub(super) newline: &'new str,
    pub(super) indent: &'new str,
    /// The keys of a path as they are written in a header.
    pub(super) name: &'new dyn Fn(&Path) -> String,
}

impl Headers<'_, '_> {
    /// `[a]` or a `[[a]]` for each item, with an empty line between the tables.
    pub(super) fn lines(&self, path: &Path, id: NodeId) -> Vec<String> {
        if self.tree.node(id).kind == Kind::Map {
            return self.table(path, id, false);
        }
        let items: Vec<_> = self
            .tree
            .children(id)
            .map(|item| self.table(path, item, true))
            .collect();
        items.join(&String::new())
    }

    pub(super) fn table(&self, path: &Path, map: NodeId, is_item: bool) -> Vec<String> {
        let tree = self.tree;
        let here = |key: NodeId| path.join(Step::Key(tree.value(key).into_owned()));
        let has_header = |(key, value): &(NodeId, NodeId)| {
            let is_list = tree.node(*value).kind == Kind::List;
            let is_empty = tree.children(*value).next().is_none();
            is_tables(tree, *value) && !is_empty && !is_in_brackets(&here(*key), is_list)
        };
        let (below, own): (Vec<_>, Vec<_>) = tree.entries(map).partition(has_header);
        let mut parts = Vec::new();
        if is_item || !own.is_empty() || below.is_empty() {
            let name = (self.name)(path);
            let header = if is_item {
                format!("[[{name}]]")
            } else {
                format!("[{name}]")
            };
            let line = |(key, value): (NodeId, NodeId)| self.line(&written_key(&tree.value(key)), value);
            parts.push([header].into_iter().chain(own.into_iter().map(line)).collect());
        }
        parts.extend(below.into_iter().map(|(key, value)| self.lines(&here(key), value)));
        parts.join(&String::new())
    }

    fn line(&self, key: &str, value: NodeId) -> String {
        let before = format!("{key} = ");
        let value = fitted(self.tree, value, &before, self.newline, ("", self.indent));
        before + &value
    }
}

/// True if a value is too long for its line and has only this one.
pub(super) fn is_long(before: &str, value: &str) -> bool {
    before.chars().count() + value.chars().count() > LONGEST && !value.contains('\n')
}

/// A list that is too long for its line gets a line for each item. `indent` is the one of the line and the one below it.
pub(super) fn fitted(tree: &Tree, id: NodeId, before: &str, newline: &str, (around, below): (&str, &str)) -> String {
    let raw = tree.raw(tree.node(id).span);
    if !is_long(before, raw) || tree.node(id).kind != Kind::List {
        return raw.to_string();
    }
    let item = |item| format!("{around}{below}{},{newline}", tree.raw(tree.node(item).span));
    let items: String = tree.children(id).map(item).collect();
    format!("[{newline}{items}{around}]")
}
