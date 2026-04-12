//! What `confq why` says about the value below the cursor.

use super::message::Places;
use confq_core::json::string;
use confq_core::text::excerpt;
use confq_core::why::why;
use confq_core::{Json, NodeId, Tree, parse_as};
use std::ops::Range;

/// The form of a text that an editor can show.
#[derive(Clone, Copy, Default)]
pub(super) enum Form {
    #[default]
    Plain,
    Markdown,
}

/// `None` beside of a key and a value, and in a text that cannot be read.
pub(super) fn hover(
    (text, json): (&str, Json),
    places: &Places,
    line: usize,
    character: usize,
    form: Form,
) -> Option<String> {
    let at = places.offset(line, character)?;
    let tree = parse_as(text, json);
    if !tree.problems().is_empty() || tree.is_template() || json.is_named() && !tree.is_json() {
        return None;
    }
    let place = tree.place(u32::try_from(at).ok()?);
    let (document, path) = tree.locate_line(place.line, Some(place.column)).ok()?;
    let (below, reason) = match tree.find(document, &path) {
        Ok(found) => {
            let reason = why(&tree, document, &path).ok()?.to_string();
            (vec![found.key, Some(found.value)], reason)
        }
        // why has no answer then
        Err(_) => {
            let (key, value) = entry_at(&tree, at)?;
            (vec![Some(key), Some(value)], other_places(&tree, key)?)
        }
    };
    let mut below = below.into_iter().flatten().map(|id| shown_range(&tree, id));
    let below = below.find(|range| range.contains(&at))?;
    let (kind, reason) = match form {
        Form::Plain => ("plaintext", reason.trim_end().to_string()),
        Form::Markdown => ("markdown", as_code(reason.trim_end())),
    };
    let (reason, range) = (string(&reason), places.range(below));
    Some(format!(
        r#"{{"contents":{{"kind":"{kind}","value":{reason}}},"range":{range}}}"#
    ))
}

/// The key and the value of the entry with this place in it.
fn entry_at(tree: &Tree, at: usize) -> Option<(NodeId, NodeId)> {
    let roots = tree.documents().iter().filter_map(|document| document.root);
    let mut entries = roots.flat_map(|root| tree.below(root)).flat_map(|id| tree.entries(id));
    entries.find(|(key, value)| [key, value].into_iter().any(|id| shown_range(tree, *id).contains(&at)))
}

/// Where a key is there again. `None` if it is there once.
fn other_places(tree: &Tree, key: NodeId) -> Option<String> {
    const MOST: usize = 5;
    let place = |id: NodeId| tree.place(tree.node(id).span.start);
    let doubles = tree.double_keys();
    let first = doubles
        .iter()
        .find(|double| double.second == key)
        .map_or(key, |double| double.first);
    let same = doubles
        .iter()
        .filter(|double| double.first == first)
        .map(|double| double.second);
    let others: Vec<NodeId> = [first].into_iter().chain(same).filter(|other| *other != key).collect();
    let line = place(key).line;
    let shown = others.iter().take(MOST).map(|other| match place(*other) {
        other if other.line == line => format!("in column {} of this line", other.column),
        other => format!("on line {}", other.line),
    });
    let mut shown: Vec<String> = shown.collect();
    if others.len() > MOST {
        shown.push(format!("at {} more places", others.len() - MOST));
    }
    let last = shown.pop()?;
    let before = if shown.is_empty() {
        String::new()
    } else {
        format!("{} and ", shown.join(", "))
    };
    let name = excerpt(&tree.value(key));
    Some(format!(
        "The key {name} is also {before}{last}. Remove one of them or rename it."
    ))
}

/// A block of code, with more backticks around it than there are in it.
fn as_code(text: &str) -> String {
    let longest = text.split(|letter| letter != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}text\n{text}\n{fence}")
}

/// Nothing for a map or a list, because the cursor is on one of its entries there.
fn shown_range(tree: &Tree, id: NodeId) -> Range<usize> {
    let range = tree.node(id).span.range();
    if tree.node(id).is_collection() {
        range.start..range.start
    } else {
        range
    }
}
