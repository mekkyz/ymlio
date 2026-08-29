//! Another name for the key at the cursor, as `ymlio rename` gives it.

use super::actions::workspace_edit;
use super::findings::Shown;
use std::ops::Range;
use ymlio_core::json::string;
use ymlio_core::{Editor, Kind, NodeId, Problem, Tree};

/// The range of the key, and its name without quotes. `None` beside of a key.
pub(super) fn prepare(shown: &Shown, at: usize) -> Option<String> {
    let tree = shown.tree();
    let (key, span) = key_at(&tree, at)?;
    let (range, name) = (shown.places.range(span), string(&tree.value(key)));
    Some(format!(r#"{{"range":{range},"placeholder":{name}}}"#))
}

/// The edit and what a person should know about it.
pub(super) fn rename(shown: &Shown, version: i64, at: usize, name: &str) -> Result<(String, Vec<String>), String> {
    let words = |problem: Problem| {
        let words = [problem.message, problem.hint];
        words.join(", ").trim_end_matches(", ").to_string()
    };
    let tree = shown.tree();
    let (_, span) = key_at(&tree, at).ok_or("there is no key at the cursor that can get another name")?;
    if name.is_empty() {
        return Err("the new name is empty".into());
    }
    if name.len() > 1 && name.starts_with(['"', '\'']) && name.ends_with(['"', '\'']) {
        return Err("write the new name without quotes, a key that needs them gets them".into());
    }
    let place = tree.place(u32::try_from(span.start).unwrap_or_default());
    let changed = Editor::new(&tree).and_then(|mut editor| {
        editor.rename_on_line(place.line, Some(place.column), name)?;
        editor.finish()
    });
    let changed = changed.map_err(words)?;
    let notes = changed.notes.into_iter().map(|note| match note.place {
        Some(place) => format!("line {}: {}", place.line, note.message),
        None => note.message,
    });
    Ok((workspace_edit(shown, version, &changed.text), notes.collect()))
}

/// The cursor can also be right behind the key.
fn key_at(tree: &Tree, at: usize) -> Option<(NodeId, Range<usize>)> {
    let is_broken_json = tree.json().is_named() && !tree.is_json();
    if !tree.problems().is_empty() || is_broken_json || tree.is_hcl() {
        return None;
    }
    if tree.is_toml() {
        return tree.toml_key_at(at);
    }
    let roots = tree.documents().iter().filter_map(|document| document.root);
    let entries = roots.flat_map(|root| tree.below(root)).flat_map(|id| tree.entries(id));
    let mut keys = entries.map(|(key, _)| (key, tree.node(key).span.range()));
    keys.find(|(key, span)| {
        let can_be_renamed = tree.node(*key).kind == Kind::Scalar && !tree.is_merge_key(*key);
        can_be_renamed && !span.is_empty() && (span.start..=span.end).contains(&at)
    })
}
