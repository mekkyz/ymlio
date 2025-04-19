//! What `ymlio why` says about the value below the cursor.

use super::message::Places;
use std::ops::Range;
use ymlio_core::json::string;
use ymlio_core::why::why;
use ymlio_core::{NodeId, Tree, parse};

/// `None` beside of a key and a value, and in a text that cannot be read.
pub(super) fn hover(text: &str, places: &Places, line: usize, character: usize) -> Option<String> {
    let at = places.offset(line, character)?;
    let tree = parse(text);
    if !tree.problems().is_empty() || tree.is_template() {
        return None;
    }
    let place = tree.place(u32::try_from(at).ok()?);
    let (document, path) = tree.locate_line(place.line, Some(place.column)).ok()?;
    let found = tree.find(document, &path).ok()?;
    let below = found
        .key
        .into_iter()
        .chain([found.value])
        .map(|id| shown_range(&tree, id));
    let below = below.into_iter().find(|range| range.contains(&at))?;
    let reason = why(&tree, document, &path).ok()?.to_string();
    let (reason, range) = (string(reason.trim_end()), places.range(below));
    Some(format!(
        r#"{{"contents":{{"kind":"plaintext","value":{reason}}},"range":{range}}}"#
    ))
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
