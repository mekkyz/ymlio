//! Finds the comments that a new value brings again, so that setting it twice changes nothing the second time.

use crate::entries::Places;
use crate::lines::{line_end, slice};
use crate::put::Put;
use crate::text::Span;
use crate::tree::{Comment, NodeId};

struct Around<'p> {
    places: &'p Places<'p>,
    header: &'p [Comment],
    above: &'p [Comment],
    behind: Option<&'p Comment>,
    below: &'p [Comment],
    /// Comments further left belong to the next entry.
    column: usize,
}

impl<'p> Around<'p> {
    fn new(places: &'p Places, id: NodeId, from: usize) -> Around<'p> {
        let end = places.end_without_break(id);
        let line = line_end(places.text, end);
        let ends_with_text = places.is_block_text(places.last_leaf(id));
        let column = match places.entry_of(id) {
            Some(entry) if !places.is_block_collection(id) => places.node(entry.owner).indent as usize + 1,
            Some(_) => places.node(id).indent as usize,
            None => 0,
        };
        Around {
            places,
            header: places.header_comments(id),
            above: places.comments_between(from, places.start(id)),
            behind: places
                .comments_between(end, line)
                .first()
                .filter(|_| !ends_with_text && !places.is_absent(id)),
            below: places.comments_between(line, places.text.len()),
            column,
        }
    }

    fn is_blank(&self, start: usize, end: usize) -> bool {
        slice(self.places.text, start, end).trim().is_empty()
    }

    /// The last comments above the value, if they have the same text and nothing stands between them.
    fn same_above(&self, new: &Around, start: usize) -> Option<&'p [Comment]> {
        let same = self.above.get(self.above.len().checked_sub(new.above.len())?..)?;
        let first = same.first()?;
        // a comment on the line of the key stays there
        let is_free = first.has_own_line || !self.is_behind_key(first);
        let is_joined = self.are_joined(first.span.end as usize, same.get(1..)?, start);
        (is_free && is_joined && self.has_same_text(same, new, new.above)).then_some(same)
    }

    fn same_below(&self, new: &Around, end: usize) -> Option<&'p [Comment]> {
        let same = self.below.get(..new.below.len())?;
        let last = same.last()?;
        let is_joined = self.are_joined(end, same, last.span.end as usize);
        let is_inside = |comment: &Comment| self.places.column(comment.span.start as usize) >= self.column;
        (is_joined && same.iter().all(is_inside) && self.has_same_text(same, new, new.below)).then_some(same)
    }

    fn are_joined(&self, start: usize, comments: &[Comment], end: usize) -> bool {
        let starts = comments.iter().map(|comment| comment.span.start as usize);
        let ends = comments.iter().map(|comment| comment.span.end as usize);
        let mut gaps = [start].into_iter().chain(ends).zip(starts.chain([end]));
        gaps.all(|(start, end)| self.is_blank(start, end))
    }

    fn is_behind_key(&self, comment: &Comment) -> bool {
        let at = comment.span.start as usize;
        slice(self.places.text, self.places.line_start(at), at)
            .trim_end()
            .ends_with(':')
    }

    fn has_same_text(&self, comments: &[Comment], new: &Around, new_comments: &[Comment]) -> bool {
        let old = comments.iter().map(|comment| self.places.comment_text(comment));
        old.eq(new_comments.iter().map(|comment| new.places.comment_text(comment)))
    }
}

/// The old value with the comments whose place the new ones take, and these comments. `None` if there are none.
pub(super) fn with_same_comments<'t>(
    places: &'t Places<'t>,
    old: NodeId,
    new: &Places,
    root: NodeId,
    also_below: bool,
) -> Option<(Put<'t>, Vec<Span>)> {
    if places.is_in_brackets(old) || places.is_absent(old) || places.is_key(old) {
        return None;
    }
    let from = match places.entry_of(old) {
        Some(entry) => entry.mark?,
        None => places.region(places.node(old).document as usize).content_start,
    };
    let (before, after) = (Around::new(places, old, from), Around::new(new, root, 0));
    let mut put = Put::new(places, old);
    let mut same: Vec<&Comment> = Vec::new();
    if !after.header.is_empty() && before.has_same_text(before.header, &after, after.header) {
        put.has_same_header = true;
        same.extend(before.header);
    }
    if let Some(above) = before.same_above(&after, put.start) {
        put.start = above.first()?.span.start as usize;
        same.extend(above);
    }
    let is_alone = after.above.is_empty() && after.below.is_empty();
    let are_alike = places.is_block_collection(old) == new.is_block_collection(root);
    let takes_place = |comment: &&Comment| {
        // a new value with | can be written in quotes with its comment behind it
        let header = after.header.last().filter(|_| new.is_block_text(root));
        let is_same = |new_one: &Comment| new.comment_text(new_one) == places.comment_text(comment);
        after.behind.or(header).is_some_and(is_same) || after.behind.is_some() && is_alone && are_alike
    };
    let behind = before.behind.filter(takes_place);
    if let Some(behind) = behind {
        put.end = behind.span.end as usize;
        same.push(behind);
    }
    if also_below
        && behind.is_some() == before.behind.is_some()
        && let Some(below) = before.same_below(&after, put.end)
    {
        put.end = below.last()?.span.end as usize;
        same.extend(below);
    }
    (!same.is_empty()).then(|| (put, same.iter().map(|comment| comment.span).collect()))
}
