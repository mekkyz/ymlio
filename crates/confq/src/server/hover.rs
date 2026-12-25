//! What `confq why` says about the value below the cursor, and what the schema says about its key.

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

/// `None` beside of a key and a value, and in a text that cannot be read. `about` gives the text about a key, by its value.
pub(super) fn hover(
    (text, json): (&str, Json),
    places: &Places,
    at: usize,
    form: Form,
    about: impl Fn(&Tree, NodeId) -> Option<String>,
) -> Option<String> {
    let tree = parse_as(text, json);
    if !tree.problems().is_empty() || json.is_named() && !tree.is_json() {
        return None;
    }
    let entry = entry_at(&tree, at);
    let about = entry.and_then(|(_, value)| about(&tree, value));
    let (range, reason) = match reason(&tree, at) {
        Some((range, reason)) => (range, Some(reason)),
        None => (shown_range_at(&tree, entry?, at)?, None),
    };
    let reason = reason.as_deref().map(str::trim_end);
    let (kind, about, reason) = match form {
        Form::Plain => ("plaintext", about, reason.map(String::from)),
        Form::Markdown => ("markdown", about.as_deref().map(as_paragraphs), reason.map(as_code)),
    };
    let parts: Vec<String> = about.into_iter().chain(reason).collect();
    if parts.is_empty() {
        return None;
    }
    let (text, range) = (string(&parts.join("\n\n")), places.range(range));
    Some(format!(
        r#"{{"contents":{{"kind":"{kind}","value":{text}}},"range":{range}}}"#
    ))
}

/// What `confq why` says, and the part of the text that it is about.
fn reason(tree: &Tree, at: usize) -> Option<(Range<usize>, String)> {
    if tree.is_template() {
        return None;
    }
    let place = tree.place(u32::try_from(at).ok()?);
    let (document, path) = tree.locate_line(place.line, Some(place.column)).ok()?;
    let (below, reason) = match tree.find(document, &path) {
        Ok(found) => {
            let reason = why(tree, document, &path).ok()?.to_string();
            (vec![found.key, Some(found.value)], reason)
        }
        // why has no answer then
        Err(_) => {
            let (key, value) = entry_at(tree, at)?;
            (vec![Some(key), Some(value)], other_places(tree, key)?)
        }
    };
    let mut below = below.into_iter().flatten().map(|id| shown_range(tree, id));
    Some((below.find(|range| range.contains(&at))?, reason))
}

fn shown_range_at(tree: &Tree, (key, value): (NodeId, NodeId), at: usize) -> Option<Range<usize>> {
    let mut ranges = [key, value].into_iter().map(|id| shown_range(tree, id));
    ranges.find(|range| range.contains(&at))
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

/// Each line on its own, and a `<name>` stays what it is.
fn as_paragraphs(text: &str) -> String {
    let parts = text.split('`').enumerate().map(|(index, part)| match index % 2 {
        0 => part.replace('<', "\\<").replace('\n', "\n\n"),
        _ => part.to_string(),
    });
    parts.collect::<Vec<_>>().join("`")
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
