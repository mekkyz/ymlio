//! A new value for a whole list of HCL. The items that stay keep their lines and their comments.

use super::Origin;
use super::data::Data;
use super::edit::{comments_in, root};
use crate::lines::{is_first_on_line, line_start_of_text, next_line, skip_blanks, slice};
use crate::sequence::common;
use crate::text::Span;
use crate::tree::{Kind, NodeId, Tree};
use std::collections::HashMap;

/// The lines of one item, with the comments above it.
struct Item {
    start: usize,
    value_end: usize,
    /// Behind the comma, if there is one.
    comma_end: usize,
    end: usize,
}

/// The old list with the new items, and how many comments are gone. `None` if an old item has no line of its own.
pub(super) fn with_lines(tree: &Tree, old: NodeId, new: &str) -> Option<(String, usize)> {
    let (text, span) = (tree.text(), tree.node(old).span);
    if tree.origin(old) != Some(Origin::Inline) || tree.node(old).kind != Kind::List {
        return None;
    }
    let whole = format!("v={new}\n");
    let new_tree = tree.dialect().unwrap_or_default().parse(&whole).valid().ok()?;
    let (_, new_list) = new_tree.entries(root(&new_tree).ok()?).next()?;
    let new_items: Vec<NodeId> = new_tree.children(new_list).collect();
    let old_items: Vec<NodeId> = tree.children(old).collect();
    let items = lines_of(tree, old, &old_items).filter(|_| !new_items.is_empty())?;
    let (first, last) = (items.first()?, items.last()?);
    let has_last_comma = last.comma_end > last.value_end;
    let data = |tree: &Tree, items: &[NodeId]| items.iter().map(|id| Data::of(tree, *id)).collect::<Vec<_>>();
    let same = common(&data(tree, &old_items), &data(&new_tree, &new_items));
    let kept: HashMap<usize, usize> = same.iter().map(|(old, new)| (*new, *old)).collect();
    let column = tree.node(*old_items.first()?).span.start as usize;
    let indent = slice(text, line_start_of_text(text, column), column);
    let newline = if slice(text, first.start, first.end).ends_with("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut written = slice(text, span.start as usize, first.start).to_string();
    for (number, id) in new_items.iter().enumerate() {
        let needs_comma = number + 1 < new_items.len() || has_last_comma;
        let comma = if needs_comma { "," } else { "" };
        match kept.get(&number).and_then(|at| items.get(*at)) {
            Some(item) => {
                written.push_str(slice(text, item.start, item.value_end));
                written.push_str(comma);
                written.push_str(slice(text, item.comma_end, item.end));
            }
            None => {
                let raw = new_tree.raw(new_tree.node(*id).span);
                written.push_str(&format!("{indent}{raw}{comma}{newline}"));
            }
        }
    }
    written.push_str(slice(text, last.end, span.end as usize));
    let stays = |at: usize| same.iter().any(|(old, _)| *old == at);
    let gone = items.iter().enumerate().filter(|(at, _)| !stays(*at));
    let lost = gone.map(|(_, item)| comments_in(tree, Span::new(item.start, item.end)).len());
    Some((written, lost.sum()))
}

fn lines_of(tree: &Tree, list: NodeId, items: &[NodeId]) -> Option<Vec<Item>> {
    let text = tree.text();
    let mut start = next_line(text, tree.node(list).span.start as usize);
    let line = |(number, id): (usize, &NodeId)| {
        let span = tree.node(*id).span;
        let (value_start, value_end) = (span.start as usize, span.end as usize);
        let at = skip_blanks(text, value_end);
        let has_comma = slice(text, at, text.len()).starts_with(',');
        let comma_end = if has_comma { at + 1 } else { value_end };
        let item = Item {
            start,
            value_end,
            comma_end,
            end: next_line(text, comma_end),
        };
        let behind = slice(text, comma_end, item.end).trim();
        let is_alone = behind.is_empty() || behind.starts_with('#') || behind.starts_with("//");
        let has_line = value_start >= start && is_first_on_line(text, value_start);
        start = item.end;
        (is_alone && has_line && (has_comma || number + 1 == items.len())).then_some(item)
    };
    items.iter().enumerate().map(line).collect()
}
