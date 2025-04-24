//! What `ymlio why` says about the value below the cursor.

use super::message::Places;
use std::ops::Range;
use ymlio_core::json::string;
use ymlio_core::why::why;
use ymlio_core::{NodeId, Tree, parse};

/// The form of a text that an editor can show.
#[derive(Clone, Copy, Default)]
pub(super) enum Form {
    #[default]
    Plain,
    Markdown,
}

/// `None` beside of a key and a value, and in a text that cannot be read.
pub(super) fn hover(text: &str, places: &Places, line: usize, character: usize, form: Form) -> Option<String> {
    let at = places.offset(line, character)?;
    let tree = parse(text);
    if !tree.problems().is_empty() || tree.is_template() {
        return None;
    }
    let place = tree.place(u32::try_from(at).ok()?);
    let (document, path) = tree.locate_line(place.line, Some(place.column)).ok()?;
    let (below, reason) = match tree.find(document, &path) {
        Ok(found) => {
            let reason = why(&tree, document, &path).ok()?.to_string();
            let below: Vec<NodeId> = found.key.into_iter().chain([found.value]).collect();
            (below, reason)
        }
        // why has no answer, and says that
        Err(problem) if problem.code == "double-key" => {
            let roots = tree.documents().iter().filter_map(|document| document.root);
            let nodes: Vec<NodeId> = roots.flat_map(|root| tree.below(root)).collect();
            (nodes, format!("{}, {}", problem.message, problem.hint))
        }
        Err(_) => return None,
    };
    let mut below = below.into_iter().map(|id| shown_range(&tree, id));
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
