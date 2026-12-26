//! Adds and removes whole documents.

use crate::change::Edit;
use crate::combine::push_document;
use crate::entries::Places;
use crate::expected::{Checked, Expected, Item};
use crate::lines::{is_blank_line, is_line_start, line_end, next_line, skip_blanks, slice, text_start};
use crate::problem::{Problem, Result};
use crate::put::edit;
use crate::text::Span;
use crate::tree::TokenKind;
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
    }) && value_tree.first_root().is_some();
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
    let is_closed = tree.documents().last().is_some_and(|document| document.has_end_mark);
    let mark = places.last_end_mark(text.len()).filter(|_| is_closed);
    let has_comment_below = |mark: usize| !places.comments_between(line_end(text, mark), text.len()).is_empty();
    // a comment below the ... would belong to the new document
    let border = if mark.is_some_and(has_comment_below) {
        format!("...{}", places.newline)
    } else {
        String::new()
    };
    edits.push(edit(text.len(), text.len(), format!("{start}{border}{written}")));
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
    let above = number.checked_sub(1).and_then(|above| documents.get(above));
    let next = places.region(number + 1);
    let has_own_comments = || !places.comments_between(end, next.content_start).is_empty();
    let has_empty_line = || is_blank_line(text, next_line(text, end)) && is_below_open_text(places, number);
    let needs_mark = documents.get(number + 1).is_some_and(|below| {
        !below.has_start_mark || places.has_directives(number + 1) || has_own_comments() || has_empty_line()
    });
    if above.is_some_and(|above| !above.has_end_mark) && needs_mark {
        // without the ... a line with % is an error, and anything else goes to the document above
        end = region.content_end;
    }
    end
}

/// True if a text behind `|+` ends directly above this document. An empty line would become a part of it.
fn is_below_open_text(places: &Places, number: usize) -> bool {
    let start = places.region(number).span.start as usize;
    let above = number.checked_sub(1).and_then(|above| places.root(above));
    let last = above.and_then(|root| places.tree.below(root).filter(|id| places.is_block_text(*id)).last());
    last.is_some_and(|text| places.keeps_empty_lines(text) && places.end(text) >= start)
}

/// `is_closed` is true if the document above has a `...` of its own in its part.
pub(super) fn remove_document(places: &Places, number: usize, is_closed: bool) -> Result<(String, Checked)> {
    let (text, region) = (places.text, places.region(number).span);
    let start = region.start as usize;
    let mut end = end_of_removal(places, number);
    if is_closed
        && end < region.end as usize
        && let Ok(removed) = remove(places, number, &[edit(start, region.end as usize, "...")])
    {
        return Ok(removed);
    }
    if number == 0 && is_blank_line(text, end) {
        // the line with ... goes as a whole
        end = next_line(text, end);
    }
    let needs_break = if end == text.len() {
        text.ends_with(['\n', '\r'])
    } else {
        line_end(text, end) > end
    };
    let is_open = start > 0 && !is_line_start(text, start);
    let between = if is_open && needs_break { places.newline } else { "" };
    remove(places, number, &[edit(start, end, between)])
        .or_else(|problem| remove_lines(places, number, &[whole_lines(places, number)]).map_err(|_| problem))
}

/// A document can start and end behind the `...` of a line. That line belongs to the document above.
fn whole_lines(places: &Places, number: usize) -> Span {
    let start = places.region(number).span.start as usize;
    let end = end_of_removal(places, number);
    Span::new(line_below(places.text, start), line_below(places.text, end))
}

fn line_below(text: &str, at: usize) -> usize {
    if is_line_start(text, at) || at == text_start(text) {
        at
    } else {
        next_line(text, at)
    }
}

/// What goes if somebody deletes only this document.
pub(crate) struct OwnLines {
    pub(crate) spans: Vec<Span>,
    /// The comment at the top stays although no empty line separates it from the value.
    pub(crate) keeps_top: bool,
}

/// A comment at the top can be about the whole file.
pub(crate) fn own_lines(places: &Places, number: usize) -> OwnLines {
    let (text, documents) = (places.text, places.tree.documents());
    let top = if number == 0 { below_top(places) } else { None };
    let Some((mut start, keeps_top)) = top else {
        return OwnLines {
            spans: vec![whole_lines(places, number)],
            keeps_top: false,
        };
    };
    let line = |at: usize| Span::new(places.line_start(at), next_line(text, at));
    let above = places.tree.tokens().iter();
    let above = above.take_while(|token| (token.span.start as usize) < start);
    let directives = above.filter(|token| token.kind == TokenKind::Directive);
    let mut spans: Vec<_> = directives.map(|token| line(token.span.start as usize)).collect();
    let mark = |number: usize| {
        let document = documents.get(number).filter(|document| document.has_start_mark);
        document.map(|_| places.after_start_mark(number))
    };
    let has_comment_below = |mark: usize| !places.comments_between(mark, start).is_empty();
    match (mark(0), mark(1)) {
        (Some(own), _) if !has_comment_below(own) => start = start.min(places.line_start(own)),
        // one of the two marks is enough
        (Some(_), Some(next)) if is_blank_line(text, next) && !places.has_directives(1) => spans.push(line(next)),
        (Some(own), Some(_)) if is_blank_line(text, own) => spans.push(line(own)),
        (Some(own), Some(_)) => spans.push(Span::new(places.line_start(own), skip_blanks(text, own))),
        _ => {}
    }
    let end = places.region(0).span.end as usize;
    spans.push(Span::new(start, line_below(text, end)));
    OwnLines { spans, keeps_top }
}

/// Where the first document starts below the comments that stay, and whether no empty line separates it from the first one.
fn below_top(places: &Places) -> Option<(usize, bool)> {
    let text = places.text;
    let root = places.root(0).filter(|root| !places.is_absent(*root));
    let value = root.map_or(places.after_start_mark(0), |root| places.start(root));
    let end = root.map_or(places.region(0).content_end, |_| value);
    let line = |at: u32| places.line_start(at as usize);
    let mut comments = places.comments_between(0, end).iter();
    // a comment behind a directive goes with it
    let first = comments.find(|comment| !slice(text, line(comment.span.start), text.len()).starts_with('%'))?;
    let mut end_of_first = next_line(text, first.span.end as usize);
    for comment in comments {
        if comment.has_own_line && line(comment.span.start) == end_of_first {
            end_of_first = next_line(text, comment.span.end as usize);
        }
    }
    let mut start = places.line_start(value);
    while start > text_start(text) && !is_blank_line(text, places.line_start(start - 1)) {
        start = places.line_start(start - 1);
    }
    Some((start.max(end_of_first), start < end_of_first))
}

pub(crate) fn remove_lines(places: &Places, number: usize, lines: &[Span]) -> Result<(String, Checked)> {
    let edits = lines
        .iter()
        .map(|span| edit(span.start as usize, span.end as usize, ""));
    remove(places, number, &edits.collect::<Vec<_>>())
}

fn remove(places: &Places, number: usize, edits: &[Edit]) -> Result<(String, Checked)> {
    if places.tree.documents().len() < 2 {
        let message = "this is the only document, so nothing would be left";
        return Err(Problem::new("only-document", message, "delete the file instead"));
    }
    let mut expected = Expected::like(places);
    if number < expected.documents.len() {
        expected.documents.remove(number);
    }
    for Edit { span, .. } in edits {
        let comments = places.comments_between(span.start as usize, span.end as usize);
        expected.drop_comments(places, comments.iter().map(|comment| comment.span));
        expected.areas.push(*span);
    }
    expected.prove(places, edits)
}
