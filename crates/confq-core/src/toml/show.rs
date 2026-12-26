//! Shows a value as TOML of its own.

use super::data::Data;
use super::edit::{comma_behind, entries_in_brackets, start_with_comments};
use super::hcl::{comments_end, shown_block, without_margin};
use super::{Origin, parse_hcl, parse_toml};
use crate::TokenKind;
use crate::cut::Shown;
use crate::lines::{first_break, is_blank_line, is_first_on_line, line_start_of_text, next_line, slice};
use crate::path::Path;
use crate::problem::{Problem, Result};
use crate::proof::mistake;
use crate::suggest::path_of;
use crate::text::Span;
use crate::tree::{Kind, NodeId, Style, Tree};
use std::collections::BTreeMap;

pub(crate) fn get(tree: &Tree, path: &Path) -> Result<Shown> {
    let value = tree.find(0, path)?.value;
    let node = tree.node(value);
    if !node.is_collection() || tree.origin(value) == Some(Origin::Inline) {
        return Ok(Shown {
            text: tree.raw(node.span).to_string(),
            single: (!node.is_collection()).then(|| tree.value(value).into_owned()),
            notes: Vec::new(),
        });
    }
    if tree.is_hcl() && !path.is_empty() {
        let is_block = node.kind == Kind::Map && node.style == Style::Block;
        if is_block && tree.origin(value) == Some(Origin::Header) {
            let text = shown_block(tree.raw(node.span));
            let is_right = |after: Tree| {
                after
                    .first_root()
                    .is_some_and(|root| is_the_same((tree, value), (&after, root)))
            };
            if !parse_hcl(&text).valid().is_ok_and(is_right) {
                return Err(cannot_show(path));
            }
            return Ok(Shown {
                text,
                single: None,
                notes: Vec::new(),
            });
        }
        return blocks(tree, value).ok_or_else(|| cannot_show(path));
    }
    if path.is_empty() {
        return Ok(Shown {
            text: tree.text().to_string(),
            single: None,
            notes: Vec::new(),
        });
    }
    let text = lines_in_brackets(tree, value).unwrap_or_else(|| lines(tree, value));
    // a list of tables needs a name, so it keeps its own
    let expected = match (node.kind, path.steps().last().and_then(|step| step.as_key())) {
        (Kind::List, Some(name)) => Data::Map(BTreeMap::from([(name.to_string(), Data::of(tree, value))])),
        _ => Data::of(tree, value),
    };
    let after = parse_toml(&text);
    if after.first_root().map(|root| Data::of(&after, root)) != Some(expected) || after.check().is_err() {
        return Err(cannot_show(path));
    }
    Ok(Shown {
        text,
        single: None,
        notes: Vec::new(),
    })
}

fn cannot_show(path: &Path) -> Problem {
    let message = format!("{path} cannot be shown as a text of its own");
    Problem::new("other-data", message, mistake())
}

/// True if both have the same values in the same order.
fn is_the_same((old, one): (&Tree, NodeId), (new, two): (&Tree, NodeId)) -> bool {
    let meaning = |tree: &Tree, id: NodeId| {
        let node = tree.node(id);
        let text = tree
            .meaning_of_expression(id)
            .unwrap_or_else(|| tree.value(id).into_owned());
        (node.kind, tree.type_in_hcl(id), (!node.is_collection()).then_some(text))
    };
    let one = old.below(one).map(|id| meaning(old, id));
    one.eq(new.below(two).map(|id| meaning(new, id)))
}

/// All blocks below a name, as they are in the file. `None` if the text would mean something else.
fn blocks(tree: &Tree, value: NodeId) -> Option<Shown> {
    let text = tree.text();
    let is_block = |id: &NodeId| tree.origin(*id) == Some(Origin::Header);
    let container = std::iter::successors(tree.parent(value), |id| tree.parent(*id)).find(is_block)?;
    let is_outer = |block: NodeId| {
        let around = std::iter::successors(tree.parent(block), |id| tree.parent(*id));
        around.take_while(|id| *id != value).all(|id| !is_block(&id))
    };
    let headers = tree.statements().iter().filter(|statement| statement.is_header);
    let headers = headers.filter(|header| tree.is_within(header.node, value) && is_outer(header.node));
    let mut spans: Vec<Span> = headers.map(|header| header.span).collect();
    spans.sort();
    let mut shown = String::new();
    let mut end = None;
    for span in spans {
        let start = start_with_comments(tree, span);
        if let Some(end) = end.replace(comments_end(tree, span.end as usize)) {
            let is_next = slice(text, end, start).trim_matches([' ', '\t', '\r']) == "\n";
            shown.push_str(if is_next { "\n" } else { "\n\n" });
        }
        shown.push_str(slice(text, start, end.unwrap_or(start)));
    }
    let shown = without_margin(&(shown + "\n"));
    let place = path_of(tree, value);
    let below = path_of(tree, container).steps().len();
    let after = parse_hcl(&shown).valid().ok()?;
    let found = after
        .find(0, &place.steps().iter().skip(below).cloned().collect())
        .ok()?;
    let is_right = is_the_same((tree, value), (&after, found.value));
    is_right.then_some(Shown {
        text: shown,
        single: None,
        notes: Vec::new(),
    })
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

/// The keys of a table such as `a` in `{ a.b = 1, x = 2, a.c = 3 }`, each on a line of its own. `None` outside of brackets.
fn lines_in_brackets(tree: &Tree, value: NodeId) -> Option<String> {
    let (text, newline) = (tree.text(), first_break(tree.text()));
    let mut around = std::iter::successors(Some(value), |id| tree.parent(*id));
    let brackets = around.find(|id| tree.origin(*id) != Some(Origin::Dotted))?;
    if tree.origin(brackets) != Some(Origin::Inline) {
        return None;
    }
    let depth = tree.key_depth(value) - tree.key_depth(brackets);
    let first_key = |entry: Span| {
        let tokens = tree.tokens();
        let first = tokens.partition_point(|token| token.span.start < entry.start);
        let tokens = tokens.iter().skip(first).filter(|token| token.kind != TokenKind::Space);
        // each key that goes has a dot
        tokens.map(|token| token.span.start as usize).nth(2 * depth)
    };
    let mut shown = String::new();
    let entries = entries_in_brackets(tree, brackets);
    let mut entries = entries.into_iter().map(|(span, id)| (span, tree.is_within(id, value)));
    let mut next = entries.next();
    while let Some((entry, is_part)) = next {
        next = entries.next();
        if !is_part {
            continue;
        }
        let end = entry.end as usize;
        shown.push_str(slice(text, first_key(entry)?, end));
        let last = tree.node(brackets).span.end as usize - 1;
        let behind = without_comma(tree, end, next.map_or(last, |(next, _)| next.start as usize));
        let (beside, below) = behind.split_once('\n').unwrap_or((&behind, ""));
        shown.push_str(beside.trim_end());
        shown.push_str(newline);
        // the last piece is only the start of the line of the next key
        let below = below
            .rsplit_once('\n')
            .filter(|_| next.is_some_and(|(_, is_part)| is_part));
        for line in below.iter().flat_map(|(below, _)| below.split('\n')) {
            shown.push_str(line.trim());
            shown.push_str(newline);
        }
    }
    Some(shown)
}

/// What is between two entries in brackets, without their comma.
fn without_comma(tree: &Tree, start: usize, end: usize) -> String {
    let text = tree.text();
    let (first, last) = match comma_behind(tree, start) {
        Some(comma) if is_first_on_line(text, comma - 1) && is_blank_line(text, comma) => {
            (line_start_of_text(text, comma), next_line(text, comma))
        }
        Some(comma) => (comma - 1, comma),
        None => (end, end),
    };
    format!("{}{}", slice(text, start, first), slice(text, last, end))
}
