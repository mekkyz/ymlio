//! Adds and removes whole documents.

use crate::change::Edit;
use crate::combine::push_document;
use crate::entries::Places;
use crate::expected::{Checked, Expected, Item};
use crate::lines::{is_blank_line, is_line_start, line_end, next_line};
use crate::problem::{Problem, Result};
use crate::put::edit;
use crate::text::Span;
use crate::write::parse_plain;

pub(super) fn add_document(places: &Places, value: &str) -> Result<(String, Checked)> {
    let (text, tree) = (places.text, places.tree);
    let value_tree = parse_plain(value);
    let last = tree.documents().len().saturating_sub(1);
    let is_filled = tree.documents().last().is_some_and(|document| {
        let is_empty = document.root.is_some_and(|root| places.is_absent(root));
        let region = places.region(last).span;
        let has_comment = !places
            .comments_between(region.start as usize, region.end as usize)
            .is_empty();
        is_empty && !has_comment && document.has_start_mark && !document.has_end_mark
    }) && !Places::new(&value_tree).has_directives(0);
    let mut edits: Vec<Edit> = places.closing(last).into_iter().collect();
    // something in front, so that the first line is ---
    let mut stream = String::from(if is_filled { "" } else { " " });
    push_document(&mut stream, value, places.newline)?;
    let start = if text.is_empty() || text.ends_with(['\n', '\r']) {
        ""
    } else {
        places.newline
    };
    let written = if is_filled {
        stream.as_str()
    } else {
        stream.strip_prefix(' ').unwrap_or(&stream)
    };
    edits.push(edit(text.len(), text.len(), format!("{start}{written}")));
    let mut expected = Expected::like(places);
    if is_filled {
        expected.documents.pop();
    }
    expected.documents.push(Item::whole(&value_tree));
    expected.comments.extend(value_tree.comment_texts());
    expected.areas.push(Span::new(text.len(), text.len()));
    expected.prove(places, &edits)
}

/// Up to where a document is removed.
pub(super) fn end_of_removal(places: &Places, number: usize) -> usize {
    let (text, documents) = (places.text, places.tree.documents());
    let region = places.region(number);
    let mut end = region.span.end as usize;
    if let (0, Some(gone), Some(next)) = (number, documents.first(), documents.get(1))
        && !gone.has_start_mark
        && !gone.has_end_mark
        && next.has_start_mark
        && !places.has_directives(1)
        && next.root.is_some_and(|root| !places.is_absent(root))
    {
        // the next document becomes the first one and needs no ---
        let after = places.after_start_mark(1);
        if is_blank_line(text, after) {
            end = next_line(text, after);
        }
    }
    if number == 0 && is_blank_line(text, end) {
        // the line with ... goes as a whole
        end = next_line(text, end);
    }
    let above = number.checked_sub(1).and_then(|above| documents.get(above));
    let next = places.region(number + 1);
    let has_own_comments = || !places.comments_between(end, next.content_start).is_empty();
    let needs_mark = number + 1 < documents.len() && (places.has_directives(number + 1) || has_own_comments());
    if above.is_some_and(|above| !above.has_end_mark) && needs_mark {
        // without the ... a line with % is an error, and a comment goes to the document above
        end = region.content_end;
    }
    end
}

pub(super) fn remove_document(places: &Places, number: usize) -> Result<(String, Checked)> {
    let (text, region) = (places.text, places.region(number).span);
    if places.tree.documents().len() < 2 {
        let message = "this is the only document, so nothing would be left";
        return Err(Problem::new("only-document", message, "delete the file instead"));
    }
    let end = end_of_removal(places, number);
    let mut expected = Expected::like(places);
    if number < expected.documents.len() {
        expected.documents.remove(number);
    }
    let comments = places.comments_between(region.start as usize, end);
    expected.drop_comments(places, comments.iter().map(|comment| comment.span));
    expected.areas.push(Span::new(region.start as usize, end));
    let start = region.start as usize;
    let needs_break = if end == text.len() {
        text.ends_with(['\n', '\r'])
    } else {
        line_end(text, end) > end
    };
    let is_open = start > 0 && !is_line_start(text, start);
    let between = if is_open && needs_break { places.newline } else { "" };
    expected.prove(places, &[edit(start, end, between)])
}
