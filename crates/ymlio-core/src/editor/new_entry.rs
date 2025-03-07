//! Adds entries to maps and lists.

use super::new_value::{as_json, empty_value, with_old_style};
use super::{first_proven, put_edits, put_value, step_key, with_last_break};
use crate::change::Edit;
use crate::entries::{Entry, Places, is_gap};
use crate::expected::{Checked, Expected, Item};
use crate::json;
use crate::lines::{
    first_break, is_blank_line, is_first_on_line, is_line_start, line_end, line_start_of_text, next_line, skip_blanks,
    slice, spaces,
};
use crate::path::Step;
use crate::problem::{Problem, Result};
use crate::proof::same_value;
use crate::put::{
    Put, Site, Value, Way, edit, first_possible, no_way, place_into_nothing, text_in_brackets, with_value,
};
use crate::text::{BYTE_ORDER_MARK, Span};
use crate::tree::{Comment, Kind, NodeId, TokenKind, Tree};
use crate::write::{Braces, Spot, in_braces, is_json, parse_plain, quoted_if_needed, written_tag};

/// A key with its value, or a list item.
#[derive(Clone, Debug)]
pub(crate) struct NewEntry {
    pub(crate) key: Option<String>,
    pub(crate) value: String,
}

pub(super) fn wrapped(places: &Places, document: usize, step: &Step, value: &str) -> Result<String> {
    let key = step_key(step, None)?;
    let entry = NewEntry {
        key,
        value: value.to_string(),
    };
    entries_text(places, document, &[entry])
}

fn entries_text(places: &Places, document: usize, entries: &[NewEntry]) -> Result<String> {
    let trees: Vec<_> = entries.iter().map(|entry| parse_plain(&entry.value)).collect();
    first_possible(|way| {
        let mut text = String::new();
        for entry in entries {
            let site = Site {
                parent_column: Some(0),
                indent: places.indent_step(document),
                is_in_list: entry.key.is_none(),
                key_comment: String::new(),
                newline: places.newline,
            };
            let written = with_value(&entry.value, way, false, |value| {
                Ok(entry_text(entry.key.as_deref(), value, site))
            })?;
            text.push_str(&(written + places.newline));
        }
        check_entries(&text, entries, &trees)?;
        Ok(text)
    })
}

/// Aliases may point to anchors outside of these entries.
fn check_entries(text: &str, entries: &[NewEntry], trees: &[Tree]) -> Result<()> {
    let tree = parse_plain(text);
    let wrong = || Problem::new("other-data", "the new entries would become something else", "");
    tree.check()?;
    let root = tree.first_root().ok_or_else(wrong)?;
    let places = Places::new(&tree);
    let found = places.entries(root);
    if found.len() != entries.len() || tree.documents().len() != 1 {
        return Err(wrong());
    }
    for ((found, entry), value) in found.iter().zip(entries).zip(trees) {
        let has_key = found.key.map(|key| tree.value(key).into_owned()) == entry.key;
        let root = value.first_root();
        let has_value = match root {
            Some(root) => same_value(value, root, &tree, found.value).is_ok(),
            None => places.is_absent(found.value),
        };
        if !has_key || !has_value {
            return Err(wrong());
        }
    }
    Ok(())
}

/// Does not end with a line break.
pub(crate) fn entry_text(key: Option<&str>, value: &Value, mut site: Site) -> String {
    let column = site.parent_column.unwrap_or(0);
    let indentation = spaces(column);
    let Some(key) = key else {
        site.indent = column + 2;
        return format!("{indentation}-{}", site.render(value));
    };
    format!(
        "{indentation}{}:{}",
        quoted_if_needed(key, Spot::Key),
        site.render(value)
    )
}

/// `is_apart` keeps a trailing comment separate from the new entries.
pub(crate) fn insert(
    places: &Places,
    collection: NodeId,
    entries: &[NewEntry],
    is_apart: bool,
) -> Result<(String, Checked)> {
    if !places.node(collection).is_collection() {
        let text = value_with_entries(places, collection, entries)?;
        return put_value(places, collection, &text);
    }
    let trees: Vec<_> = entries.iter().map(|entry| parse_plain(&entry.value)).collect();
    let mut expected = Expected::like(places);
    for (entry, tree) in entries.iter().zip(&trees) {
        expected.add(collection, entry.key.as_deref().map(Item::Key));
        expected.add(collection, [Item::whole(tree)]);
        expected.comments.extend(tree.comment_texts());
    }
    let is_empty = places.node(collection).first.is_none();
    let own_anchor = places.tree.anchor(collection).filter(|_| is_empty);
    for tree in &trees {
        let mut unknown = tree.anchors().unknown().iter();
        if let Some(alias) = unknown.find(|alias| Some(tree.alias(**alias)) == own_anchor) {
            // the collection would contain itself
            tree.resolve(*alias).map_err(Problem::without_place)?;
        }
    }
    let (start, end) = (places.start(collection), places.end(collection));
    if is_empty && places.comments_between(start, end).is_empty() {
        let text = value_with_entries(places, collection, entries)?;
        return first_proven(places, &expected, |way| {
            put_edits(&Put::new(places, collection), &text, way)
        });
    }
    first_proven(places, &expected, |way| {
        if is_empty {
            between_brackets(places, collection, entries, way)
        } else if places.is_flow(collection) {
            in_brackets(places, collection, entries, way)
        } else {
            below(places, collection, entries, way, is_apart)
        }
    })
}

/// The first entries of an empty collection, with its anchor and its tag.
fn value_with_entries(places: &Places, collection: NodeId, entries: &[NewEntry]) -> Result<String> {
    let text = entries_text(places, places.node(collection).document as usize, entries)?;
    let tree = parse_plain(&text);
    let text = as_json(places, &tree).unwrap_or_else(|| text.clone());
    let tree = parse_plain(&text);
    let Some(root) = tree.first_root() else {
        return Err(empty_value());
    };
    let value = with_old_style(places, collection, &Places::new(&tree), root);
    let tag = written_tag(places.tree, collection).filter(|_| places.node(collection).is_collection());
    Ok(match tag {
        Some(tag) if value.starts_with('&') => format!("{tag} {value}"),
        Some(tag) => format!("{tag}{}{value}", places.newline),
        None => value,
    })
}

/// Fills empty brackets that have a comment in them or in front of them.
fn between_brackets(places: &Places, collection: NodeId, entries: &[NewEntry], way: Way) -> Result<Vec<Edit>> {
    let (text, span) = (places.text, places.node(collection).span);
    let (start, end) = (span.start as usize + 1, span.end as usize - 1);
    let pieces = flow_pieces(places, collection, entries, way)?;
    let Some(comment) = places.comments_between(start, end).last() else {
        return Ok(vec![edit(start, end, pieces.join(", "))]);
    };
    let (line, at) = (
        line_start_of_text(text, comment.span.start as usize),
        comment.span.end as usize,
    );
    let blanks = slice(text, line, skip_blanks(text, line));
    let margin = if comment.has_own_line {
        blanks.to_string()
    } else {
        format!("{blanks}{}", spaces(places.step(collection)))
    };
    let gap = format!("{}{margin}", places.newline);
    let written = pieces.join(&format!(",{gap}"));
    let comma = places.comma_before_tab(collection, &written, at);
    Ok(vec![edit(at, at, format!("{gap}{written}{comma}"))])
}

fn flow_pieces(places: &Places, collection: NodeId, entries: &[NewEntry], way: Way) -> Result<Vec<String>> {
    let is_json = is_json(places);
    let piece = |entry| {
        Ok(places
            .without_tabs(collection, &flow_text(entry, way, is_json)?)
            .into_owned())
    };
    entries.iter().map(piece).collect()
}

pub(super) fn first_in_document(places: &Places, entry: &NewEntry) -> Result<(String, Checked)> {
    let text = entries_text(places, 0, std::slice::from_ref(entry))?;
    let tree = parse_plain(&text);
    let mut expected = Expected::like(places);
    expected.documents = vec![Item::whole(&tree)];
    expected.comments.extend(tree.comment_texts());
    expected.areas.push(Span::new(0, places.text.len()));
    let value_places = Places::new(&tree);
    let end = places.text.len().max(if places.text == BYTE_ORDER_MARK {
        BYTE_ORDER_MARK.len()
    } else {
        0
    });
    let edits = vec![place_into_nothing(places, end, &Value::new(&value_places))];
    expected
        .prove(places, &edits)
        // only text with |+ needs its last line break here
        .or_else(|problem| {
            let edits = with_last_break(places, &text, edits);
            expected.prove(places, &edits).map_err(|_| problem)
        })
}

fn below(places: &Places, collection: NodeId, entries: &[NewEntry], way: Way, is_apart: bool) -> Result<Vec<Edit>> {
    let text = places.text;
    let old = places.entries(collection);
    let Some(last) = old.last() else {
        return Err(no_way());
    };
    let (end, is_comment) = end_with_comments(places, &old, last.index);
    let column = places.column(last.start);
    let at = if is_line_start(text, end) && end > last.start {
        end
    } else {
        next_line(text, end)
    };
    let stand_apart = has_blank_lines(places, &old);
    let leaf = places.last_leaf(last.value);
    let header = slice(text, places.node(leaf).span.start as usize, places.header_end(leaf));
    // an empty line right below such a text would become part of it
    let keeps_empty_lines = places.is_block_text(leaf) && header.contains('+') && end == places.end(leaf);
    let mut written = String::new();
    for (number, entry) in entries.iter().enumerate() {
        let is_below_comment = number == 0 && is_apart && is_comment;
        let gap = if is_below_comment || stand_apart && !(number == 0 && keeps_empty_lines) {
            places.newline
        } else {
            ""
        };
        let site = Site {
            parent_column: Some(column),
            indent: column + places.step(collection),
            is_in_list: places.node(collection).kind == Kind::List,
            key_comment: String::new(),
            newline: places.newline,
        };
        let line = with_value(&entry.value, way, false, |value| {
            Ok(entry_text(entry.key.as_deref(), value, site))
        })?;
        written.push_str(&format!("{gap}{line}{}", places.newline));
    }
    if is_line_start(text, at) {
        return Ok(vec![edit(at, at, written)]);
    }
    // keep the file without a line break at its end, unless programs would read a last line of blanks differently
    let content = written.strip_suffix(places.newline);
    let content = content
        .filter(|content| !content.ends_with([' ', '\t']))
        .unwrap_or(&written);
    let mut edits = vec![edit(at, at, format!("{}{content}", places.newline))];
    edits.extend(places.closing(places.node(collection).document as usize));
    Ok(edits)
}

/// The end of the entry with its comments, and whether the last one could also belong to the next entry.
pub(crate) fn end_with_comments(places: &Places, entries: &[Entry], index: usize) -> (usize, bool) {
    let Some(entry) = entries.get(index) else {
        return (0, false);
    };
    let to = places.range_in_document(entries, index).end as usize;
    let mut end = places.end(entry.value).max(entry.mark.unwrap_or(0));
    let mut is_comment = false;
    let column = places.column(entry.start);
    let column_of = |comment: &Comment| places.column(comment.span.start as usize);
    let comments = places.comments_between(end, to);
    let is_lower = |comment: &Comment| comment.has_own_line && column_of(comment) < column;
    let near = comments.iter().position(is_lower).unwrap_or(comments.len());
    // comments further right belong to the entry, also after an empty line
    let is_inside = |comment: &Comment| column_of(comment) > column;
    let inside = comments.get(..near).unwrap_or_default().iter().rposition(is_inside);
    for (number, comment) in comments.iter().enumerate() {
        let is_apart = number >= near || places.has_blank_line(end, comment.span.start as usize);
        if comment.has_own_line && is_apart && inside.is_none_or(|last| number > last) {
            break;
        }
        end = comment.span.end as usize;
        is_comment = comment.has_own_line && column_of(comment) == column;
    }
    (end, is_comment)
}

pub(crate) fn has_blank_lines(places: &Places, entries: &[Entry]) -> bool {
    let stands_apart = |entry: &Entry| {
        let (end, _) = end_with_comments(places, entries, entry.index - 1);
        let after = if is_line_start(places.text, end) {
            end
        } else {
            next_line(places.text, end)
        };
        after < entry.start && is_blank_line(places.text, after)
    };
    entries.len() > 1 && entries.iter().skip(1).all(stands_apart)
}

fn in_brackets(places: &Places, collection: NodeId, entries: &[NewEntry], way: Way) -> Result<Vec<Edit>> {
    check_braces(places, collection)?;
    pieces_in_brackets(places, collection, &flow_pieces(places, collection, entries, way)?)
}

fn check_braces(places: &Places, collection: NodeId) -> Result<()> {
    if places.node(collection).is_bare {
        let message = "a pair without { } cannot get a second key";
        return Err(Problem::new("bare-pair", message, "write it with { } first"));
    }
    Ok(())
}

/// Adds texts behind the last entry in brackets.
pub(crate) fn pieces_in_brackets(places: &Places, collection: NodeId, pieces: &[String]) -> Result<Vec<Edit>> {
    check_braces(places, collection)?;
    let text = places.text;
    let old = places.entries(collection);
    let Some(last) = old.last() else {
        return Err(no_way());
    };
    let has_own_line = is_first_on_line(text, last.start);
    let before = if has_own_line {
        format!(
            "{}{}",
            places.newline,
            slice(text, line_start_of_text(text, last.start), last.start)
        )
    } else {
        " ".to_string()
    };
    let mut end = places.end(last.value).max(last.mark.unwrap_or(0));
    let comma = comma_after(places, end, places.end(collection));
    let mut edits = Vec::new();
    match comma {
        Some(comma) => end = comma + 1,
        // libyaml refuses a comma directly after the colon of an empty value
        None if slice(text, end.saturating_sub(1), end) == ":" || places.ends_with_tag(end) => {
            edits.push(edit(end, end, " ,"));
        }
        None => edits.push(edit(end, end, ",")),
    }
    if has_own_line && let Some(comment) = places.comments_between(end, line_end(text, end)).first() {
        end = comment.span.end as usize;
    }
    let written = before.clone() + &pieces.join(&format!(",{before}"));
    let comma = match comma {
        Some(_) => ",",
        None => places.comma_before_tab(collection, &written, end),
    };
    edits.push(edit(end, end, written + comma));
    Ok(edits)
}

pub(crate) fn flow_text(entry: &NewEntry, way: Way, is_json: bool) -> Result<String> {
    let value = with_value(&entry.value, way, true, |value| {
        let json = || in_braces(value.places.tree, value.root?, Braces::Json);
        let has_comments = !value.places.comments.is_empty();
        match (is_json && !has_comments).then(json).flatten() {
            Some(written) => Ok(written),
            None => text_in_brackets(value),
        }
    })?;
    Ok(match &entry.key {
        None => value,
        Some(key) if is_json => format!("{}: {value}", json::string_for_file(key)),
        Some(key) => format!("{}: {value}", quoted_if_needed(key, Spot::Brackets)),
    })
}

pub(crate) fn comma_after(places: &Places, at: usize, end: usize) -> Option<usize> {
    let tokens = places.tree.tokens();
    let first = tokens.partition_point(|token| (token.span.start as usize) < at);
    let rest = tokens.get(first..).unwrap_or_default().iter();
    let mut near = rest.take_while(|token| (token.span.start as usize) < end);
    let next = near.find(|token| !is_gap(token.kind))?;
    (next.kind == TokenKind::Comma).then_some(next.span.start as usize)
}

/// Prefers the line breaks of the existing text.
pub(crate) fn common_break<'b>(existing: &'b str, others: impl Iterator<Item = &'b str>) -> &'b str {
    if existing.contains(['\n', '\r']) {
        return first_break(existing);
    }
    let mut found = others.filter(|text| text.contains(['\n', '\r'])).map(first_break);
    let Some(first) = found.next() else { return "\n" };
    if found.all(|other| other == first) { first } else { "\n" }
}
