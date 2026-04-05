//! Shows a value as TOML of its own.

use super::data::Data;
use super::hcl::shown_block;
use super::{Language, Origin, parse_toml};
use crate::cut::Shown;
use crate::lines::{line_start_of_text, next_line, slice};
use crate::path::Path;
use crate::problem::{Problem, Result};
use crate::proof::MISTAKE;
use crate::tree::{Kind, NodeId, Style, Tree};
use std::collections::BTreeMap;

pub(crate) fn get(tree: &Tree, path: &Path) -> Result<Shown> {
    let value = tree.find(0, path)?.value;
    let node = tree.node(value);
    if !node.is_collection() || tree.origin(value) == Some(Origin::Inline) {
        return Ok(Shown {
            text: tree.raw(node.span).to_string(),
            single: (!node.is_collection()).then(|| tree.value(value).into_owned()),
        });
    }
    if tree.language() == Some(Language::Hcl) && !path.is_empty() {
        let is_block = node.kind == Kind::Map && node.style == Style::Block;
        if is_block && tree.origin(value) == Some(Origin::Header) {
            let text = shown_block(tree.raw(node.span));
            return Ok(Shown { text, single: None });
        }
        let message = format!("{path} is more than one block");
        return Err(Problem::new(
            "only-blocks",
            message,
            "name one of them, ymlio paths FILE --depth 3 lists them",
        ));
    }
    if path.is_empty() {
        return Ok(Shown {
            text: tree.text().to_string(),
            single: None,
        });
    }
    let text = lines(tree, value);
    // a list of tables needs a name, so it keeps its own
    let expected = match (node.kind, path.steps().last().and_then(|step| step.as_key())) {
        (Kind::List, Some(name)) => Data::Map(BTreeMap::from([(name.to_string(), Data::of(tree, value))])),
        _ => Data::of(tree, value),
    };
    let after = parse_toml(&text);
    if after.first_root().map(|root| Data::of(&after, root)) != Some(expected) || after.check().is_err() {
        let message = format!("{path} cannot be shown as a text of its own");
        return Err(Problem::new("other-data", message, MISTAKE));
    }
    Ok(Shown { text, single: None })
}

/// The lines of a table without the part of the names that leads to it. Its own keys come before the tables in it.
fn lines(tree: &Tree, value: NodeId) -> String {
    let text = tree.text();
    let is_list = tree.node(value).kind == Kind::List;
    let depth = tree.key_depth(value) - usize::from(is_list);
    let (mut own, mut below) = (String::new(), String::new());
    let (mut above, mut is_below) = (0, false);
    // the end of the statement before, if it belongs to the value too
    let mut end = None;
    for statement in tree.statements() {
        let line_after = next_line(text, statement.span.end as usize);
        let is_part = tree.is_within(statement.node, value);
        let is_own_header = statement.is_header && !is_list && statement.node == value;
        if statement.is_header {
            above = statement.keys.len();
            is_below = is_part && !is_own_header;
        }
        let before = end.take();
        if !is_part {
            continue;
        }
        end = Some(line_after);
        if is_own_header {
            continue;
        }
        let start = before.unwrap_or_else(|| line_start_of_text(text, statement.span.start as usize));
        let gone = if statement.is_header {
            depth
        } else {
            depth.saturating_sub(above)
        };
        let first = statement.keys.first().map_or(start, |key| key.start as usize);
        let kept = statement.keys.get(gone).map_or(first, |key| key.start as usize);
        let shown = if is_below { &mut below } else { &mut own };
        if !shown.is_empty() && !shown.ends_with('\n') {
            shown.push('\n');
        }
        shown.push_str(slice(text, start, first));
        shown.push_str(slice(text, kept, line_after));
    }
    let breaks = ['\r', '\n'];
    let gap = if own.is_empty() || below.is_empty() { "" } else { "\n" };
    let below = below.trim_start_matches(breaks);
    let shown = format!("{}{gap}{below}", own.trim_start_matches(breaks));
    if shown.is_empty() || shown.ends_with('\n') {
        shown
    } else {
        shown + "\n"
    }
}
