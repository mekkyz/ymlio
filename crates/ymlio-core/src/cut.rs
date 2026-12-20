//! Cutting a part out of a text, so that it stands as a text of its own.

use crate::change::{Edit, apply};
use crate::entries::{Entry, Places, is_gap};
use crate::expected::{Aliases, Checked, Expected, Item, Source};
use crate::find::{Found, plural};
use crate::lines::{
    blanks_before, count_spaces, is_blank_line, is_line_start, is_mark, line_end, line_start_of_text, lines, move_left,
    next_line, removable, skip_blanks, slice,
};
use crate::path::{Path, Step};
use crate::problem::{Note, Problem, Result};
use crate::put::{Put, WAYS, edit};
use crate::text::{Span, break_length, excerpt, on_one_line};
use crate::tree::{Comment, Kind, NodeId, Style, TokenKind, Tree};
use crate::write::{independent_tag, parse_plain};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

/// One line of a part, and where it comes from.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Piece<'t> {
    /// The whole line with its line break, or only a comment.
    pub(crate) source: Span,
    /// How many bytes at its start are not in the part.
    pub(crate) indent: usize,
    /// How it stands in the part, without a line break.
    pub(crate) line: Cow<'t, str>,
    /// A comment that shares its line with something else.
    pub(crate) is_loose: bool,
    /// A space in front keeps the line from meaning something else.
    pub(crate) is_guarded: bool,
}

/// All lines of a part.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Pieces<'t> {
    pub(crate) list: Vec<Piece<'t>>,
    /// The number of lines above the value, and the column where they start.
    pub(crate) head: usize,
    pub(crate) head_column: usize,
    /// The place for a first comment above the key.
    pub(crate) above: Option<usize>,
    /// The column where the lines of the value start.
    pub(crate) column: usize,
}

/// A part with everything that the way back needs to know.
#[derive(Clone, Debug)]
pub(crate) struct Cut<'t> {
    /// The value in the whole text. `None` for a document that is not in the tree.
    pub(crate) value: Option<NodeId>,
    pub(crate) pieces: Pieces<'t>,
    /// The text before any alias was written out.
    pub(crate) with_aliases: String,
    pub(crate) text: String,
    pub(crate) notes: Vec<Note>,
    pub(crate) checked: Checked,
}

struct Area {
    start: usize,
    end: usize,
    /// It starts at the start of a line.
    is_full_line: bool,
    /// How far the lines move to the left.
    column: usize,
}

impl<'t> Places<'t> {
    // ---- lines

    /// The lines of the value of an entry with all its comments.
    pub(crate) fn pieces_of_entry(&self, entries: &[Entry], index: usize) -> Pieces<'t> {
        let Some(entry) = entries.get(index) else {
            return Pieces::default();
        };
        let range = self.comment_range(entries, index);
        let (from, to) = (range.start as usize, range.end as usize);
        let mut pieces = Pieces::default();
        let (start, value_start, value_end) = (entry.start, self.start(entry.value), self.end(entry.value));
        if self.is_absent(entry.value) {
            self.add_comments(&mut pieces, from, to, self.least_comment_column(from, to));
            pieces.head = pieces.list.len();
            if self.has_own_line(entry) && !self.is_flow(entry.owner) {
                pieces.head_column = self.column(start);
                pieces.above = Some(line_start_of_text(self.text, start));
            }
            pieces.column = pieces.head_column + self.step(entry.value);
            return pieces;
        }
        if self.is_flow(entry.owner) {
            self.add_comments(&mut pieces, from, start, self.least_comment_column(from, start));
            self.add_comments(
                &mut pieces,
                start,
                value_start,
                self.least_comment_column(start, value_start),
            );
            pieces.head = pieces.list.len();
            let column = self.content_column(entry.value, value_start, false, value_end);
            self.add_lines(
                &mut pieces,
                &Area {
                    start: value_start,
                    end: value_end,
                    is_full_line: false,
                    column,
                },
            );
            self.add_comments(&mut pieces, value_end, to, self.least_comment_column(value_end, to));
            return pieces;
        }
        let mark = entry.mark.unwrap_or(value_start);
        let head_column = self.column(start);
        pieces.head_column = head_column;
        if self.has_own_line(entry) {
            pieces.above = Some(line_start_of_text(self.text, start));
        }
        self.add_comments(&mut pieces, from, start, head_column);
        self.add_comments(&mut pieces, start, mark, self.least_comment_column(start, mark));
        let mut to = to;
        if self.is_block_text(entry.value) && self.tree.value(entry.value).trim_matches('\n').is_empty() {
            // below an empty | a comment would become its text, so it goes above
            let below = next_line(self.text, self.header_end(entry.value)).max(value_end);
            if let Some(last) = self.comments_between(below, to).last() {
                self.add_comments(
                    &mut pieces,
                    below,
                    last.span.end as usize,
                    self.least_comment_column(below, to),
                );
                to = below;
            }
        }
        pieces.head = pieces.list.len();
        let area = self.value_area(entry.value, mark, to);
        self.add_lines(&mut pieces, &area);
        let has_full_line = pieces
            .list
            .iter()
            .skip(pieces.head)
            .any(|piece| !piece.line.is_empty() && is_line_start(self.text, piece.source.start as usize));
        if !has_full_line {
            pieces.column = pieces.head_column + self.step(entry.value);
        }
        pieces
    }

    /// The lines of a whole document with all its comments, without the `---` if nothing needs it.
    /// With `is_for_value`, the lines with `%` are left out too.
    pub(crate) fn pieces_of_document(&self, document: usize, is_for_value: bool) -> Pieces<'t> {
        let mut region = self.region(document);
        if is_for_value {
            region.content_start = self.after_start_mark(document);
        }
        let mut pieces = Pieces::default();
        let (mut start, end) = (region.content_start, region.content_end);
        self.add_comments(&mut pieces, region.span.start as usize, start, 0);
        pieces.head = pieces.list.len();
        if !is_line_start(self.text, start) {
            // the rest of the line with the ---
            start = skip_blanks(self.text, start);
            start += break_length(self.text.as_bytes(), start);
        }
        let comments = self.comments_between(start, end);
        let value_end = self
            .root(document)
            .filter(|root| !self.is_absent(*root))
            .map(|root| self.end(root));
        let last = comments.last().map(|comment| comment.span.end as usize).max(value_end);
        let has_directives = self.has_directives(document) && !is_for_value;
        let last = last.or(has_directives.then_some(end)).unwrap_or(start);
        while start < last && !has_directives && is_blank_line(self.text, start) {
            start = next_line(self.text, start);
        }
        if slice(self.text, start, skip_blanks(self.text, start)).contains('\t') {
            // only allowed below another line, and no map or list starts with a tab
            start = skip_blanks(self.text, start);
        }
        if last > start {
            let is_full_line = is_line_start(self.text, start);
            self.add_lines(
                &mut pieces,
                &Area {
                    start,
                    end: last,
                    is_full_line,
                    column: 0,
                },
            );
        }
        self.add_comments(&mut pieces, region.content_end, region.span.end as usize, 0);
        pieces
    }

    /// The lines of a value that can be edited, and where they end. Comments that could also belong to a next entry stay.
    pub(crate) fn pieces_to_edit(&self, document: usize, found: &Found) -> (Pieces<'t>, usize) {
        let value = found.value;
        let entry = self.entry_of(value);
        let mut pieces = Pieces::default();
        let Some(entry) = entry else {
            let region = self.region(document);
            let comments = self.comments_between(region.content_start, region.content_end);
            let start = comments.first().map_or(self.start(value), |first| {
                self.start(value).min(first.span.start as usize)
            });
            let end = comments
                .last()
                .map_or(self.end(value), |last| self.end(value).max(last.span.end as usize));
            let is_full_line = crate::lines::is_first_on_line(self.text, start);
            let line = line_start_of_text(self.text, start);
            let has_tab = slice(self.text, line, start).contains('\t');
            let start = if is_full_line && !has_tab { line } else { start };
            self.add_lines(
                &mut pieces,
                &Area {
                    start,
                    end,
                    is_full_line: is_full_line && !has_tab,
                    column: 0,
                },
            );
            return (pieces, end);
        };
        let (start, end) = (self.start(value), self.end(value));
        if self.is_flow(entry.owner) {
            let column = self.content_column(value, start, false, end);
            self.add_lines(
                &mut pieces,
                &Area {
                    start,
                    end,
                    is_full_line: false,
                    column,
                },
            );
            return (pieces, end);
        }
        if self.is_absent(value) {
            return (pieces, end);
        }
        let entries = self.entries(entry.owner);
        let to = self.comment_range(&entries, entry.index).end as usize;
        let column = self.column(entry.start);
        let mut comments = self.comments_between(end, to).iter();
        let belongs = |comment: &&Comment| !comment.has_own_line || self.column(comment.span.start as usize) > column;
        let to = comments.rfind(belongs).map_or(end, |comment| comment.span.end as usize);
        let area = self.value_area(value, entry.mark.unwrap_or(start), to);
        let end = area.end;
        self.add_lines(&mut pieces, &area);
        (pieces, end)
    }

    /// The text after the colon or the dash up to the last comment before a place.
    fn value_area(&self, value: NodeId, mark: usize, to: usize) -> Area {
        let text = self.text;
        let value_start = self.start(value);
        let mut start = skip_blanks(text, mark);
        let mut is_full_line = false;
        while start < value_start && is_blank_line(text, start) {
            start = next_line(text, start);
            is_full_line = true;
            if !is_blank_line(text, start) {
                break;
            }
            start = skip_blanks(text, start);
        }
        if is_full_line && slice(text, start, skip_blanks(text, start)).contains('\t') {
            (start, is_full_line) = (skip_blanks(text, start), false);
        }
        let value_end = self.end(value);
        let comment = self.comments_between(value_end, to).last();
        let end = comment.map_or(value_end, |comment| comment.span.end as usize);
        Area {
            start,
            end,
            is_full_line,
            column: self.content_column(value, start, is_full_line, end),
        }
    }

    /// The column that becomes the first one when a value is cut out.
    fn content_column(&self, value: NodeId, start: usize, is_full_line: bool, end: usize) -> usize {
        if self.is_block_collection(value) {
            return self.node(value).indent as usize;
        }
        if self.is_block_text(value) {
            return self.column_around(value);
        }
        // nothing after the piece counts, and a search in it would be slow if all is on one long line
        let text = slice(self.text, 0, end);
        let first = if is_full_line { start } else { next_line(text, start) };
        let full_lines = lines(slice(text, first, end)).filter(|line| !is_blank_line(line, 0));
        full_lines.map(|line| count_spaces(line, 0)).min().unwrap_or(0)
    }

    /// The column of the block map or list around a value, 0 for a whole document.
    pub(crate) fn column_around(&self, id: NodeId) -> usize {
        let around = std::iter::successors(self.tree.parent(id), |around| self.tree.parent(*around));
        let mut blocks = around.filter(|around| self.is_block_collection(*around));
        blocks.next().map_or(0, |around| self.node(around).indent as usize)
    }

    fn least_comment_column(&self, start: usize, end: usize) -> usize {
        let own_lines = self
            .comments_between(start, end)
            .iter()
            .filter(|comment| comment.has_own_line);
        own_lines
            .map(|comment| self.column(comment.span.start as usize))
            .min()
            .unwrap_or(0)
    }

    /// Adds comments, each on its own line, with the empty lines after them.
    fn add_comments(&self, pieces: &mut Pieces<'t>, start: usize, end: usize, column: usize) {
        let comments = self.comments_between(start, end);
        for (index, comment) in comments.iter().enumerate() {
            let (comment_start, comment_end) = (comment.span.start as usize, comment.span.end as usize);
            if !comment.has_own_line {
                pieces.list.push(Piece {
                    source: comment.span,
                    indent: 0,
                    line: Cow::Borrowed(self.tree.raw(comment.span)),
                    is_loose: true,
                    is_guarded: false,
                });
                continue;
            }
            let line_start = line_start_of_text(self.text, comment_start);
            let indent = column.min(comment_start - line_start);
            let mut next = next_line(self.text, comment_end);
            pieces.list.push(Piece {
                source: Span::new(line_start, next),
                indent,
                line: Cow::Borrowed(slice(self.text, line_start + indent, comment_end)),
                is_loose: false,
                is_guarded: false,
            });
            let limit = comments
                .get(index + 1)
                .map_or(end, |comment| comment.span.start as usize);
            while next < limit && is_blank_line(self.text, next) && next_line(self.text, next) <= limit {
                let after = next_line(self.text, next);
                pieces.list.push(Piece {
                    source: Span::new(next, after),
                    indent: 0,
                    line: Cow::Borrowed(""),
                    is_loose: false,
                    is_guarded: false,
                });
                next = after;
            }
        }
    }

    fn add_lines(&self, pieces: &mut Pieces<'t>, area: &Area) {
        let text = self.text;
        pieces.column = area.column;
        let is_whole_line = is_line_start(text, area.end) || is_blank_line(text, area.end);
        let end = if is_line_start(text, area.end) || !is_whole_line {
            area.end
        } else {
            next_line(text, area.end)
        };
        let tags = self.tags_to_rewrite(area.start, end);
        let mut at = area.start;
        while at < end {
            let next = next_line(text, at).min(end);
            let line = slice(text, at, next);
            let is_full = at > area.start || area.is_full_line;
            let after_return = at > area.start && slice(text, 0, at).ends_with('\r');
            let indent = if is_full {
                removable(line, area.column, after_return)
            } else {
                0
            };
            let line = rewritten(
                slice(text, at + indent, line_end(text, at).min(end)),
                at + indent,
                &tags,
            );
            let needs_guard = pieces.list.is_empty() && is_mark(&line);
            let is_guarded = needs_guard && self.is_in_value(at + indent);
            pieces.list.push(Piece {
                source: Span::new(at, next),
                indent,
                line: if is_guarded {
                    Cow::Owned(format!(" {line}"))
                } else {
                    line
                },
                is_loose: false,
                is_guarded,
            });
            at = next;
        }
    }

    /// True if a place is in a value and not in a mark between documents.
    fn is_in_value(&self, at: usize) -> bool {
        let tokens = self.tree.tokens();
        let token = tokens.get(tokens.partition_point(|token| token.span.end as usize <= at));
        token.is_some_and(|token| token.kind != crate::tree::TokenKind::DocumentStart)
    }

    /// Tags that need a `%TAG` line, with a form that does not.
    fn tags_to_rewrite(&self, start: usize, end: usize) -> Vec<(Span, String)> {
        let Some(root) = self.document_at(start).filter(|number| {
            let document = self.tree.documents().get(*number);
            let is_whole = document.is_some_and(|document| document.span.start as usize >= start);
            !is_whole && document.is_some_and(|document| !document.tag_prefixes.is_empty())
        }) else {
            return Vec::new();
        };
        let Some(root) = self.root(root) else { return Vec::new() };
        let area = Span::new(start, end);
        let nodes = self
            .tree
            .below(root)
            .filter(|id| area.contains(self.node(*id).tag.unwrap_or(Span::new(0, 0))));
        let written = nodes.filter_map(|id| {
            let span = self.node(id).tag.filter(|span| area.contains(*span))?;
            let tag = self.tree.explicit_tag(id)?;
            let is_known = crate::value::expand_tag(self.tree.raw(span), &[]).as_deref() == Some(&tag);
            (!is_known).then(|| (span, independent_tag(&tag)))
        });
        written.collect()
    }

    fn document_at(&self, at: usize) -> Option<usize> {
        let documents = self.tree.documents();
        documents
            .iter()
            .rposition(|document| document.span.start as usize <= at)
    }
}

/// A line with other texts for some pieces of it.
fn rewritten<'t>(line: &'t str, start: usize, changes: &[(Span, String)]) -> Cow<'t, str> {
    let area = Span::new(start, start + line.len());
    let mut edits = changes.iter().filter(|(span, _)| area.contains(*span)).peekable();
    if edits.peek().is_none() {
        return Cow::Borrowed(line);
    }
    let edits: Vec<_> = edits
        .map(|(span, text)| edit(span.start as usize - start, span.end as usize - start, text.as_str()))
        .collect();
    apply(line, &edits).map_or(Cow::Borrowed(line), Cow::Owned)
}

impl<'t> Pieces<'t> {
    /// Adds the lines below `|`. Each one is there as a piece without its indentation.
    pub(crate) fn add_text_lines(&mut self, places: &Places<'t>, start: usize, end: usize) {
        let mut at = start;
        while at < end {
            let next = next_line(places.text, at);
            let indent = count_spaces(places.text, at).min(self.column);
            self.list.push(Piece {
                source: Span::new(at, next),
                indent,
                line: Cow::Borrowed(slice(places.text, at + indent, line_end(places.text, at))),
                is_loose: false,
                is_guarded: false,
            });
            at = next;
        }
    }

    /// The lines as one text.
    pub(crate) fn text(&self, places: &Places, ends_open: bool) -> String {
        let mut text = String::new();
        for (index, piece) in self.list.iter().enumerate() {
            text.push_str(&piece.line);
            let source = places.tree.raw(piece.source);
            let length = source.len() - crate::lines::without_break(source).len();
            let own_break = source.get(source.len() - length..).unwrap_or_default();
            if length > 0 && !piece.is_loose {
                // a blank line of two kinds of breaks keeps both
                text.push_str(
                    own_break
                        .get(own_break.len() - last_break(own_break)..)
                        .unwrap_or(own_break),
                );
            } else if !ends_open || index + 1 < self.list.len() {
                text.push_str(places.newline);
            }
        }
        text
    }
}

fn last_break(text: &str) -> usize {
    if text.ends_with("\r\n") { 2 } else { 1 }
}

// ---- whole parts

/// How many bytes aliases can write out, next to ten times the text itself.
const MOST_WRITTEN: u64 = 10 << 20;

/// Cuts parts out of a text. Values of anchors that several parts need are worked out only once.
pub(crate) struct Cutter<'p, 't> {
    places: &'p Places<'t>,
    values: HashMap<NodeId, String>,
    budget: u64,
}

impl<'p, 't> Cutter<'p, 't> {
    pub(crate) fn new(places: &'p Places<'t>) -> Cutter<'p, 't> {
        Cutter {
            places,
            values: HashMap::new(),
            budget: MOST_WRITTEN + 10 * places.text.len() as u64,
        }
    }

    /// Refuses aliases that explode before the first part is cut.
    pub(crate) fn check_size(&self, entries: &[Entry]) -> Result<()> {
        let tree = self.places.tree;
        let mut rest = self.budget;
        if tree.anchors().are_unused() {
            return Ok(());
        }
        for entry in entries {
            let span = tree.node(entry.value).outer();
            for alias in tree.below(entry.value) {
                let leads_out = |target: &NodeId| !span.contains(tree.node(*target).outer());
                if let Some(target) = tree.anchors().target(alias).filter(leads_out) {
                    let size = tree.anchors().size(target).bytes;
                    rest = rest.checked_sub(size).ok_or_else(|| self.too_large(alias, target))?;
                }
            }
        }
        Ok(())
    }

    fn too_large(&self, alias: NodeId, target: NodeId) -> Problem {
        if let Err(problem) = self.needed_anchors(vec![target]) {
            return problem;
        }
        let place = self.places.tree.place(self.places.node(alias).span.start);
        let message = format!(
            "the aliases would become more than {} MiB if they were written out, so nothing is written",
            (MOST_WRITTEN + 10 * self.places.text.len() as u64) >> 20
        );
        Problem::new("too-large", message, "keep the anchors and their aliases in one part").at(place)
    }

    /// The value of an entry with its comments.
    pub(crate) fn entry(&mut self, entries: &[Entry], index: usize) -> Result<Cut<'t>> {
        let places = self.places;
        let Some(entry) = entries.get(index) else {
            return Err(unknown_part());
        };
        let range = places.comment_range(entries, index);
        let comments = places.comments_between(range.start as usize, range.end as usize);
        let value = (!places.is_absent(entry.value)).then_some(entry.value);
        let cut = self.part(places.pieces_of_entry(entries, index), value, comments)?;
        Ok(Cut {
            value: Some(entry.value),
            ..cut
        })
    }

    /// A whole document with its comments.
    pub(crate) fn document(&mut self, number: usize) -> Result<Cut<'t>> {
        self.document_in(number, false)
    }

    /// The value of a document with its comments, in a form that can stand inside of another text.
    pub(crate) fn value_of_document(&mut self, number: usize) -> Result<Cut<'t>> {
        self.document_in(number, true)
    }

    fn document_in(&mut self, number: usize, is_for_value: bool) -> Result<Cut<'t>> {
        let places = self.places;
        let region = places.region(number).span;
        let comments = places.comments_between(region.start as usize, region.end as usize);
        let root = places.root(number).filter(|root| !places.is_absent(*root));
        let cut = self.part(places.pieces_of_document(number, is_for_value), root, comments)?;
        Ok(Cut {
            value: places.root(number),
            ..cut
        })
    }

    /// The value at a path with its comments, the whole document for an empty path.
    pub(crate) fn found(&mut self, document: usize, found: &Found) -> Result<Cut<'t>> {
        let Some(owner) = self.places.tree.parent(found.value) else {
            return self.document(document);
        };
        let entries = self.places.entries(owner);
        let index = entries.iter().position(|entry| entry.value == found.value);
        self.entry(&entries, index.unwrap_or(usize::MAX))
    }

    fn part(&mut self, pieces: Pieces<'t>, value: Option<NodeId>, comments: &[Comment]) -> Result<Cut<'t>> {
        let places = self.places;
        let ends_open = value.is_some_and(|value| {
            let leaf = places.last_leaf(value);
            let is_last = places.end(leaf) >= places.text.len() && !places.text.ends_with(['\n', '\r']);
            is_last && places.is_block_text(leaf) && places.header_end(leaf) < places.end(leaf)
        });
        let with_aliases = pieces.text(places, ends_open);
        let span = value.map(|value| places.node(value).outer()).unwrap_or_default();
        let has_value = value.is_some() || !parse_plain(&with_aliases).documents().is_empty();
        let item = value.map_or(Item::Nothing, |node| {
            Item::Value(Source {
                tree: places.tree,
                node,
            })
        });
        let mut expected = Expected::documents(if has_value { vec![item] } else { Vec::new() });
        expected.comments = comments.iter().map(|comment| places.comment_text(comment)).collect();
        expected.aliases = Aliases::StayInside(span);
        let Some(value) = value else {
            let checked = expected.check(&parse_plain(&with_aliases))?;
            return Ok(Cut {
                value,
                pieces,
                text: with_aliases.clone(),
                with_aliases,
                notes: Vec::new(),
                checked,
            });
        };
        let mut written = BTreeMap::new();
        let leads_out = |target: NodeId| !span.contains(places.node(target).outer());
        let text = self.written_out(&with_aliases, value, leads_out, &expected, &mut written);
        let (text, checked) = text.map_err(|problem| self.explain(problem, value))?;
        let place = places.tree.place(places.node(value).span.start);
        let notes = written.into_iter().map(|(name, count)| {
            let places = if count == 1 {
                String::new()
            } else {
                format!(" in {count} places")
            };
            Note::new(format!(
                "the alias *{name} leads to another part, its value is written out in full{places}"
            ))
            .at(place)
        });
        Ok(Cut {
            value: Some(value),
            notes: notes.collect(),
            pieces,
            with_aliases,
            text,
            checked,
        })
    }

    fn explain(&self, problem: Problem, value: NodeId) -> Problem {
        if matches!(problem.code, "too-large" | "endless-alias" | "unknown-alias") {
            return problem;
        }
        let place = self.places.tree.place(self.places.node(value).span.start);
        Problem {
            message: format!(
                "this value cannot be written as a text of its own without a change: {}",
                problem.message
            ),
            place: Some(place),
            ..problem
        }
    }

    /// Writes the aliases of a piece out that lead to the given targets, and proves the result.
    fn written_out(
        &mut self,
        text: &str,
        value: NodeId,
        is_wanted: impl Fn(NodeId) -> bool,
        expected: &Expected,
        written: &mut BTreeMap<&'t str, usize>,
    ) -> Result<(String, Checked)> {
        let tree = parse_plain(text);
        let source = self.places.tree;
        if source.anchors().are_unused() {
            return Ok((text.to_string(), expected.check(&tree)?));
        }
        if let Some(problem) = tree.problems().first() {
            return Err(problem.clone());
        }
        let aliases = |tree: &Tree, root: NodeId| -> Vec<NodeId> {
            tree.below(root)
                .filter(|id| tree.node(*id).kind == Kind::Alias)
                .collect()
        };
        let old = aliases(source, value);
        let new = tree
            .documents()
            .first()
            .and_then(|document| document.root)
            .map(|root| aliases(&tree, root));
        let pairs = old.iter().zip(new.unwrap_or_default());
        let open: Vec<_> = pairs
            .filter_map(|(old, new)| Some((*old, source.anchors().target(*old)?, new)))
            .filter(|(_, target, _)| is_wanted(*target))
            .collect();
        if open.is_empty() {
            return Ok((text.to_string(), expected.check(&tree)?));
        }
        for (alias, target, _) in &open {
            self.spend(*alias, *target)?;
        }
        self.prepare(open.iter().map(|(_, target, _)| *target).collect())?;
        let places = Places::new(&tree);
        let mut first_problem = None;
        for way in WAYS {
            let edits: Result<Vec<Vec<Edit>>> = open
                .iter()
                .map(|(_, target, new)| {
                    let value = self.values.get(target).map_or("", String::as_str);
                    let first = Put::new(&places, *new).edits(value, way);
                    // a value that has no such way can take the first one
                    first.or_else(|problem| {
                        if problem.code == "no-way" {
                            Put::new(&places, *new)
                                .edits(value, WAYS[3])
                                .or_else(|_| Put::new(&places, *new).edits(value, WAYS[0]))
                        } else {
                            Err(problem)
                        }
                    })
                })
                .collect();
            let result = edits.and_then(|edits| {
                let text = apply(text, &edits.concat())?;
                let tree = parse_plain(&text);
                let checked = expected.check(&tree)?;
                let is_empty = tree.documents().is_empty() && tree.comments().next().is_none();
                Ok((if is_empty { String::new() } else { text }, checked))
            });
            match result {
                Ok(result) => {
                    for (alias, ..) in &open {
                        *written.entry(source.alias(*alias)).or_default() += 1;
                    }
                    return Ok(result);
                }
                Err(problem) => first_problem = first_problem.or(Some(problem)),
            }
        }
        Err(first_problem.unwrap_or_else(unknown_part))
    }

    /// Refuses aliases that explode before anything is written.
    fn spend(&mut self, alias: NodeId, target: NodeId) -> Result<()> {
        let size = self.places.tree.anchors().size(target).bytes;
        self.budget = self
            .budget
            .checked_sub(size)
            .ok_or_else(|| self.too_large(alias, target))?;
        Ok(())
    }

    /// The anchors whose texts are still to be worked out, with all anchors in them.
    fn needed_anchors(&self, mut open: Vec<NodeId>) -> Result<HashSet<NodeId>> {
        let tree = self.places.tree;
        let mut wanted = HashSet::new();
        while let Some(target) = open.pop() {
            if self.values.contains_key(&target) || !wanted.insert(target) {
                continue;
            }
            let span = tree.node(target).outer();
            for alias in tree.below(target).filter(|id| tree.node(*id).kind == Kind::Alias) {
                let inner = tree.resolve(alias)?;
                if tree.node(inner).outer().contains(span) || inner == target {
                    let message = format!(
                        "the anchor &{} contains itself, so it cannot be written out",
                        tree.alias(alias)
                    );
                    let place = tree.place(tree.node(alias).span.start);
                    return Err(
                        Problem::new("endless-alias", message, "keep it in one part with all its aliases").at(place),
                    );
                }
                open.push(inner);
            }
        }
        Ok(wanted)
    }

    /// Works out the texts of some anchors and of all anchors in them, each of them once.
    fn prepare(&mut self, open: Vec<NodeId>) -> Result<()> {
        let tree = self.places.tree;
        let mut wanted: Vec<_> = self.needed_anchors(open)?.into_iter().collect();
        for target in &wanted {
            self.spend(*target, *target)?;
        }
        // an anchor always ends before an alias to it starts
        wanted.sort_by_key(|target| tree.node(*target).span.end);
        for target in wanted {
            let text = self.copy(target)?;
            self.values.insert(target, text);
        }
        Ok(())
    }

    /// The text of a value that is written a second time, without its anchors, aliases and comments.
    pub(crate) fn copy(&mut self, id: NodeId) -> Result<String> {
        let places = self.places;
        if places.node(id).style == Style::Empty && places.node(id).tag.is_none() {
            // only its anchor was there
            return Ok(String::new());
        }
        let text = self.without(id, true);
        let mut expected = Expected::documents(vec![Item::Value(Source {
            tree: places.tree,
            node: id,
        })]);
        expected.aliases = Aliases::Gone;
        Ok(self
            .written_out(&text, id, |_| true, &expected, &mut BTreeMap::new())?
            .0)
    }

    /// The text of a value without its anchors and aliases, but with the comments in it.
    pub(crate) fn shown(&mut self, id: NodeId) -> Result<(String, Checked)> {
        let places = self.places;
        self.budget = MOST_WRITTEN + 10 * places.text.len() as u64;
        let aliases: Vec<_> = places
            .tree
            .below(id)
            .filter(|id| places.node(*id).kind == Kind::Alias)
            .filter_map(|alias| Some((alias, places.tree.anchors().target(alias)?)))
            .collect();
        self.prepare(aliases.iter().map(|(_, target)| *target).collect())?;
        let text = self.without(id, false);
        let mut expected = Expected::documents(vec![Item::Value(Source {
            tree: places.tree,
            node: id,
        })]);
        expected.aliases = Aliases::Gone;
        let comments = places.comments_between(places.start(id), places.end(id));
        expected.comments = comments.iter().map(|comment| places.comment_text(comment)).collect();
        self.written_out(&text, id, |_| true, &expected, &mut BTreeMap::new())
    }

    fn without(&self, id: NodeId, drops_comments: bool) -> String {
        let places = self.places;
        let text = places.text;
        let (start, end) = (places.start(id), places.end(id));
        let end = if is_line_start(text, end) {
            end
        } else {
            end + break_length(text.as_bytes(), end)
        };
        let mut edits = if drops_comments {
            places.removals_of_comments(start, end)
        } else {
            Vec::new()
        };
        for node in places.tree.below(id) {
            let Some(anchor) = places.node(node).anchor else {
                continue;
            };
            let is_alone = places.node(node).style == Style::Empty && places.node(node).tag.is_none();
            let around = places.tree.parent(node);
            let is_in_brackets = around.is_some_and(|around| places.is_flow(around));
            let is_key = around.is_some_and(|around| places.tree.entries(around).any(|(key, _)| key == node));
            edits.push(if is_alone && (is_in_brackets || is_key) {
                // without any text the item would be gone, and many programs cannot read a key without one
                edit(anchor.start as usize, anchor.end as usize, "null")
            } else {
                places.removal(anchor, start)
            });
        }
        edits.extend(
            places
                .tags_to_rewrite(start, end)
                .into_iter()
                .map(|(span, text)| Edit { span, text }),
        );
        let moved = |change: Edit| {
            let (from, to) = (change.span.start as usize, change.span.end as usize);
            edit(from.max(start) - start, to.min(end).max(start) - start, change.text)
        };
        let body = slice(text, start, end);
        let edits = joined_removals(body, edits.into_iter().map(moved).collect());
        let body = apply(body, &edits).unwrap_or_else(|_| body.to_string());
        let column = places.content_column(id, start, false, end);
        let mut first = 0;
        while first < body.len() && is_blank_line(&body, first) {
            first = next_line(&body, first);
        }
        let mut moved = move_left(body.get(first..).unwrap_or_default(), column, first > 0);
        if is_mark(&moved) {
            moved.insert(0, ' ');
        }
        let is_bare = places.node(id).is_bare;
        if is_bare && (moved.starts_with('?') || moved.trim_end_matches(['\n', '\r']).contains(['\n', '\r'])) {
            // such a pair is only valid inside brackets
            return format!("{{{}}}{}", moved.trim_end_matches(['\n', '\r']), places.newline);
        }
        let ends_open =
            places.is_block_text(places.last_leaf(id)) && end >= text.len() && !text.ends_with(['\n', '\r']);
        if !moved.ends_with(['\n', '\r']) && !ends_open {
            moved.push_str(places.newline);
        }
        moved
    }
}

/// Joins pieces that go if they touch, and takes the blanks before them too if nothing else is left on the line.
fn joined_removals(text: &str, mut edits: Vec<Edit>) -> Vec<Edit> {
    edits.sort_by_key(|edit| edit.span);
    let mut joined: Vec<Edit> = Vec::new();
    for next in edits {
        match joined
            .last_mut()
            .filter(|last| last.text.is_empty() && next.text.is_empty())
        {
            Some(last) if next.span.start <= last.span.end => last.span.end = last.span.end.max(next.span.end),
            _ => joined.push(next),
        }
    }
    for removal in joined
        .iter_mut()
        .filter(|edit| edit.text.is_empty() && !edit.span.is_empty())
    {
        let before = blanks_before(text, removal.span.start as usize);
        if is_blank_line(text, removal.span.end as usize) && !is_line_start(text, before) {
            *removal = edit(before, removal.span.end as usize, "");
        }
    }
    joined
}

fn unknown_part() -> Problem {
    Problem::new("no-such-part", "there is no such part", "")
}

impl Places<'_> {
    /// Takes the blanks next to a piece with it, or the whole line if nothing else is on it.
    pub(crate) fn removal(&self, span: Span, not_before: usize) -> Edit {
        let text = self.text;
        let (start, end) = (span.start as usize, span.end as usize);
        let after = skip_blanks(text, end);
        if !is_blank_line(text, after) {
            return edit(start, after, "");
        }
        let before = blanks_before(text, start).max(not_before);
        if is_line_start(text, before) || before == line_start_of_text(text, before) {
            return edit(before, next_line(text, end), "");
        }
        edit(before, end, "")
    }

    /// Takes all comments out. A comment ends a block of text, so the empty lines below it go too, otherwise they would
    /// belong to the text.
    fn removals_of_comments(&self, start: usize, end: usize) -> Vec<Edit> {
        let tokens = self.tree.tokens();
        let first = tokens.partition_point(|token| (token.span.start as usize) < start);
        let mut is_after_text = false;
        let mut removals = Vec::new();
        for token in tokens.get(first..).unwrap_or_default() {
            if token.span.start as usize >= end {
                break;
            }
            if !is_gap(token.kind) {
                is_after_text = matches!(token.kind, TokenKind::BlockHeader | TokenKind::BlockText);
            }
            if token.kind != TokenKind::Comment {
                continue;
            }
            let mut removal = self.removal(token.span, start);
            let mut below = removal.span.end as usize;
            if is_after_text && is_line_start(self.text, below) {
                while below < self.text.len() && is_blank_line(self.text, below) {
                    below = next_line(self.text, below);
                }
                removal.span = Span::new(removal.span.start as usize, below);
            }
            removals.push(removal);
        }
        removals
    }
}

// ---- what people call

/// A value with the text that shows it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shown {
    /// The value as YAML without the comments around it. A value on one line has no line break at its end.
    pub text: String,
    /// A single value as programs read it, without quotes. `None` for a map or a list.
    pub single: Option<String>,
}

impl Tree<'_> {
    /// The value at a path. It looks through aliases and merge keys, and writes the aliases in the value out.
    ///
    /// ```
    /// let tree = ymlio_core::parse("base: &base {port: 80}\nweb: *base\n").valid()?;
    /// let shown = tree.get(0, &"web.port".parse()?)?;
    /// assert_eq!((shown.text.as_str(), shown.single.as_deref()), ("80", Some("80")));
    /// # Ok::<(), ymlio_core::Problem>(())
    /// ```
    pub fn get(&self, document: usize, path: &Path) -> Result<Shown> {
        let places = Places::new(self);
        let found = places.tree.find(document, path)?;
        crate::template::check(&places, found.value, path)?;
        let target = self.resolve(found.value)?;
        let single = (self.node(target).kind == Kind::Scalar).then(|| self.value(target).into_owned());
        if self.is_template() || places.is_absent(target) {
            let text = Cutter::new(&places).without(target, false);
            return Ok(Shown {
                text: one_line(text, &places, target),
                single,
            });
        }
        let (text, _) = Cutter::new(&places).shown(target)?;
        Ok(Shown {
            text: one_line(text, &places, target),
            single,
        })
    }
}

fn one_line(text: String, places: &Places, id: NodeId) -> String {
    let is_block = matches!(places.node(id).style, Style::Block | Style::Literal | Style::Folded);
    if is_block {
        text
    } else {
        text.trim_end_matches(['\n', '\r']).to_string()
    }
}

/// What has to be cut for each entry of a map or a list.
pub(crate) fn step_of(places: &Places, entry: &Entry) -> Result<Step> {
    let Some(key) = entry.key else {
        return Ok(Step::Index(entry.index));
    };
    if places.node(key).kind == Kind::Scalar {
        return Ok(Step::Key(places.tree.value(key).into_owned()));
    }
    let message = format!(
        "this key is {}, only a single value can be the name of a part",
        places.tree.describe(key)
    );
    let place = places.tree.place(places.node(key).span.start);
    Err(Problem::new("wrong-key", message, "split the text at another place").at(place))
}

/// A number of steps in words.
pub(crate) fn steps_in_words(count: usize) -> String {
    plural(count, "step")
}

/// A list of names for a message.
pub(crate) fn short_list(names: &[String]) -> String {
    const MOST_SHOWN: usize = 8;
    let shown = names.iter().take(MOST_SHOWN).map(|name| on_one_line(name));
    let shown = shown.collect::<Vec<_>>().join(", ");
    if names.len() > MOST_SHOWN {
        format!("{shown} and {} more", names.len() - MOST_SHOWN)
    } else {
        shown
    }
}

/// A name for a message, with its beginning only if it is long.
pub(crate) fn named(text: &str) -> String {
    if text.chars().count() > 80 {
        excerpt(text)
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn cut(text: &str, path: &str) -> Result<Cut<'static>> {
        // a test may keep its texts for ever
        let tree = Box::leak(Box::new(
            parse(Box::leak(text.to_string().into_boxed_str())).valid().unwrap(),
        ));
        let places = Box::leak(Box::new(Places::new(tree)));
        let found = tree.find(0, &path.parse().unwrap()).unwrap();
        Cutter::new(places).found(0, &found)
    }

    #[test]
    fn parts_stand_on_their_own() {
        for (name, text, path, expected) in [
            ("map", "a:\n  b: 1\n  c:\n    - 2\nd: 3\n", "a", "b: 1\nc:\n  - 2\n"),
            ("nested path", "a:\n  b:\n    c: 1\n  d: 2\n", "a.b", "c: 1\n"),
            ("single value", "a: 1.10\nb: 2\n", "a", "1.10\n"),
            (
                "list without indentation",
                "a:\n- x: 1\n  y: 2\n- z\nb: 1\n",
                "a",
                "- x: 1\n  y: 2\n- z\n",
            ),
            ("item of a list", "- a: 1\n  b: 2\n- c\n", "[0]", "a: 1\nb: 2\n"),
            ("item after a wide dash", "-   a: 1\n    b: 2\n", "[0]", "a: 1\nb: 2\n"),
            ("list in a list", "- - 1\n  - 2\n- 3\n", "[0]", "- 1\n- 2\n"),
            (
                "literal",
                "a:\n  b: |\n    one\n      two\n\n    three\n  c: 1\n",
                "a.b",
                "|\n  one\n    two\n\n  three\n",
            ),
            ("literal strip", "a: |-\n  x\n\nb: 1\n", "a", "|-\n  x\n"),
            ("literal keep", "a: |+\n  x\n\n\nb: 1\n", "a", "|+\n  x\n\n\n"),
            (
                "folded",
                "a: >\n  one\n  two\n\n  three\nb: 1\n",
                "a",
                ">\n  one\n  two\n\n  three\n",
            ),
            (
                "indentation number",
                "a:\n  b: |2\n      deep\n    normal\n",
                "a.b",
                "|2\n    deep\n  normal\n",
            ),
            (
                "number and keep",
                "a:\n  b: |1+\n     x\n\nc: 1\n",
                "a.b",
                "|1+\n   x\n\n",
            ),
            (
                "number in a map",
                "a:\n  b:\n    c: |2\n        x\n",
                "a",
                "b:\n  c: |2\n      x\n",
            ),
            ("literal in a list", "a:\n  - |\n    x\n  - y\n", "a[0]", "|\n  x\n"),
            (
                "literal with a comment",
                "a: | # why\n  # no comment\n  x\n",
                "a",
                "| # why\n  # no comment\n  x\n",
            ),
            (
                "literal with white space",
                "a:\n  b: |\n    x\n       \n    y\n",
                "a.b",
                "|\n  x\n     \n  y\n",
            ),
            ("literal with a tab", "a:\n  b: |\n    \tx\n", "a.b", "|\n  \tx\n"),
            ("empty literal", "a: |\nb: 1\n", "a", "|\n"),
            (
                "comment below an empty literal",
                "a: | # one\n# two\n\nb: 1\n",
                "a",
                "# two\n| # one\n",
            ),
            (
                "plain over lines",
                "a:\n  b: one\n    two\n\n    three\n",
                "a.b",
                "one\ntwo\n\nthree\n",
            ),
            (
                "single quotes over lines",
                "a: 'it''s\n  two\n\n  lines'\n",
                "a",
                "'it''s\ntwo\n\nlines'\n",
            ),
            (
                "double quotes over lines",
                "a: \"one \\\n  two\\n\n  three\"\n",
                "a",
                "\"one \\\ntwo\\n\nthree\"\n",
            ),
            (
                "mark in quotes",
                "a:\n  b: \"x\n  --- y\n  ...\"\n",
                "a",
                "b: \"x\n --- y\n...\"\n",
            ),
            ("dots as a value", "a: ...\nb: 1\n", "a", " ...\n"),
            (
                "byte order mark in quotes",
                "a:\n  b: \"x\n  \u{FEFF}y\" # c\n",
                "a",
                "b: \"x\n\u{FEFF}y\" # c\n",
            ),
            ("flow map", "a: {b: 1, 'c': [2, 3]}\n", "a", "{b: 1, 'c': [2, 3]}\n"),
            (
                "flow over lines",
                "a:\n  b: {\n    x: 1,\n    y: 2\n  }\n",
                "a.b",
                "{\n  x: 1,\n  y: 2\n}\n",
            ),
            ("inside a flow map", "a: {b: {c: 1}, d: \"e\"}\n", "a.b", "{c: 1}\n"),
            ("inside a flow list", "[a, {b: 1}, c: 2]\n", "[2]", "c: 2\n"),
            (
                "json",
                "{\n  \"a\": {\n    \"b\": [1,\n      2]\n  },\n  \"c\": null\n}\n",
                "a",
                "{\n  \"b\": [1,\n    2]\n}\n",
            ),
            (
                "comment above",
                "# for a\na:\n  b: 1\n# for c\nc: 2\n",
                "a",
                "# for a\nb: 1\n",
            ),
            (
                "comment above the next key",
                "# for a\na:\n  b: 1\n# for c\nc: 2\n",
                "c",
                "# for c\n2\n",
            ),
            (
                "comment beside the key",
                "a: # beside\n  # first\n  b: 1 # one\n",
                "a",
                "# beside\n# first\nb: 1 # one\n",
            ),
            ("comment beside a value", "a: 80 # http\nb: 1\n", "a", "80 # http\n"),
            (
                "comment below",
                "a:\n  b: 1\n  # below\n\n  # and more\nc: 2\n",
                "a",
                "b: 1\n# below\n\n# and more\n",
            ),
            (
                "comment in the first column",
                "a:\n  b: 1\n# about a\n\nc: 2\n",
                "a",
                "b: 1\n# about a\n",
            ),
            (
                "section comment",
                "a:\n  b: 1\n\n# Section\n\n# about c\nc: 2\n",
                "c",
                "# Section\n\n# about c\n2\n",
            ),
            (
                "comment at the beginning",
                "# licence\n\na: 1\n",
                "a",
                "# licence\n\n1\n",
            ),
            (
                "comment at the end",
                "a: 1\nb:\n  c: 1\n\n# the end\n",
                "b",
                "c: 1\n\n# the end\n",
            ),
            (
                "only comments",
                "a:\n  # b: 1\n  #   c: 2\nd: 1\n",
                "a",
                "# b: 1\n#   c: 2\n",
            ),
            ("comment in a list", "- a # one\n# two\n- b\n", "[1]", "# two\nb\n"),
            (
                "comment in a flow map",
                "a: {\n  # about b\n  b: 1, # one\n  c: 2 # two\n}\n",
                "a.b",
                "# about b\n1\n# one\n",
            ),
            (
                "blank lines",
                "a:\n\n  b: 1\n\n  c: 2\n\n\nd: 1\n",
                "a",
                "b: 1\n\nc: 2\n",
            ),
            (
                "windows line endings",
                "a:\r\n  b: |\r\n    x\r\n  # c\r\nd: 1\r\n",
                "a",
                "b: |\r\n  x\r\n# c\r\n",
            ),
            (
                "two kinds of line breaks",
                "a:\n  b: x\r  \n    y\n",
                "a",
                "b: x\r \n  y\n",
            ),
            ("byte order mark", "\u{FEFF}a:\n  b: 1\n", "a", "b: 1\n"),
            ("no line break at the end", "a:\n  b: 1", "a", "b: 1\n"),
            ("literal without a line break", "a:\n  b: |\n    x", "a", "b: |\n  x"),
            ("tab in front of a value", "a:\n \tb # c\nd: 1\n", "a", "b # c\n"),
            ("number as key", "8080:\n  a: 1\ntrue: 2\n", "8080", "a: 1\n"),
            ("question mark", "? a\n: b: 1\n  c: 2\n? d\n", "a", "b: 1\nc: 2\n"),
            ("question mark without a value", "? a\n? d # e\n", "d", "# e\n"),
            ("empty value", "a:\nb: 1\n", "a", ""),
            ("null", "a: ~\nb: null\n", "a", "~\n"),
            ("tag", "a: !custom\n  b: 1\nc: !!str 5\n", "a", "!custom\nb: 1\n"),
            (
                "umlauts",
                "größe:\n  ä: \"ö 🎉\" # ü\n  日本: 語\n",
                "größe",
                "ä: \"ö 🎉\" # ü\n日本: 語\n",
            ),
            (
                "anchor in the same part",
                "a:\n  x: &x 1\n  y: *x\n",
                "a",
                "x: &x 1\ny: *x\n",
            ),
            ("anchor of the part", "a: &a\n  x: 1\nb: 2\n", "a", "&a\nx: 1\n"),
            (
                "tag line",
                "%TAG !e! tag:example.com,2000:\n---\na:\n  b: !e!x 1\n  c: !e!y {d: 1}\n",
                "a",
                "b: !<tag:example.com,2000:x> 1\nc: !<tag:example.com,2000:y> {d: 1}\n",
            ),
        ] {
            let part = cut(text, path).unwrap_or_else(|problem| panic!("{name}: {problem}"));
            assert_eq!(part.text, expected, "{name}");
            assert!(part.notes.is_empty(), "{name}");
        }
    }

    #[test]
    fn aliases_to_other_parts_are_written_out() {
        for (name, text, path, expected) in [
            (
                "merge key",
                "base: &base\n  # one\n  a: 1\n  b: [2]\ndev:\n  <<: *base # merged\n  c: 3\n",
                "dev",
                "<<: # merged\n  a: 1\n  b: [2]\nc: 3\n",
            ),
            (
                "two merge keys",
                "x: &x {a: 1}\ny: &y\n  b: 2\nz:\n  <<: [*x, *y]\n",
                "z",
                "<<: [{a: 1}, {b: 2}]\n",
            ),
            ("whole value", "a: &a\n  b: 1\nc: *a\n", "c", "b: 1\n"),
            (
                "single value",
                "a: &a 'x y'\nc:\n  - *a\n  - *a\n",
                "c",
                "- 'x y'\n- 'x y'\n",
            ),
            (
                "list item",
                "a: &a\n  b: 1\n  c: 2\nd:\n  - *a\n",
                "d",
                "- b: 1\n  c: 2\n",
            ),
            (
                "anchor inside an anchor",
                "a: &a\n  b: &b\n    c: 1\n  d: *b\ne:\n  f: *a\n",
                "e",
                "f:\n  b:\n    c: 1\n  d:\n    c: 1\n",
            ),
            (
                "literal",
                "a: &a |\n  x\n  y\nb:\n  c: *a\n  d: 1\n",
                "b",
                "c: |\n  x\n  y\nd: 1\n",
            ),
            ("key", "a: &a x\nb:\n  *a : 1\n", "b", "x : 1\n"),
            (
                "same name later",
                "a: &a 1\nb:\n  x: *a\n  y: &a 2\n  z: *a\n",
                "b",
                "x: 1\ny: &a 2\nz: *a\n",
            ),
            (
                "empty key in brackets",
                "a: &a\n  : 1\nb:\n  - [*a]\n",
                "b",
                "- [{null: 1}]\n",
            ),
            (
                "empty keys with an anchor",
                "a: &a\n  -\n    &x : 1\n  - ? &y\nb:\n  c: *a\n",
                "b",
                "c:\n  -\n    null : 1\n  - ? null\n",
            ),
            (
                "empty item with an anchor",
                "a: &a [&x , 1]\nb:\n  c: *a\n",
                "b",
                "c: [null , 1]\n",
            ),
            ("inside braces", "a: &a \"x, y\"\nb: {c: *a}\n", "b", "{c: \"x, y\"}\n"),
            (
                "text that braces would split",
                "a: &a x, y\nb: {c: *a}\n",
                "b",
                "{c: \"x, y\"}\n",
            ),
            (
                "comment beside an anchor",
                "a: &a # why\n  b: &c # too\n    d: 1\ne:\n  f: *a\n",
                "e",
                "f:\n  b:\n    d: 1\n",
            ),
            ("only an anchor as the whole value", "a: &a\nb: *a\n", "b", ""),
            (
                "only an anchor",
                "a: &a # why\nb:\n  - *a\n  - c: *a\n",
                "b",
                "-\n- c:\n",
            ),
            (
                "comment that ends a text",
                "a: &a\n  b: |+\n    x\n\n  # one\n\n # two\n\n\n  c: |+\n\n  # three\n\n  d: 1\ne: *a # four\n",
                "e",
                "b: |+\n  x\n\nc: |+\n\nd: 1\n# four\n",
            ),
            (
                "text of empty lines beside a comment",
                "a: &a |+\n\n\nb: *a # c\n",
                "b",
                "|+ # c\n\n\n",
            ),
            (
                "words that some programs read",
                "a: &a\n  on: Off\n  time: 12:30:00\nb: {c: *a}\n",
                "b",
                "{c: {on: Off, time: 12:30:00}}\n",
            ),
        ] {
            let part = cut(text, path).unwrap_or_else(|problem| panic!("{name}: {problem}"));
            assert_eq!(part.text, expected, "{name}");
            assert!(part.notes[0].message.contains("written out in full"), "{name}");
        }
    }

    #[test]
    fn exploding_aliases_are_refused_at_once() {
        let mut text = String::from("a0: &a0 [lol, lol, lol]\n");
        for level in 1..200 {
            text.push_str(&format!("a{level}: &a{level} [*a{0}, *a{0}, *a{0}]\n", level - 1));
        }
        assert_eq!(cut(&text, "a199").unwrap_err().code, "too-large");
        let tree = parse(&text);
        assert_eq!(tree.get(0, &"a199".parse().unwrap()).unwrap_err().code, "too-large");
        let mut chain = String::from("a0: &a0 [1]\n");
        for level in 1..500 {
            chain.push_str(&format!("a{level}: &a{level} [*a{}]\n", level - 1));
        }
        assert_eq!(cut(&chain, "a499").unwrap().text.matches('[').count(), 500);
        assert_eq!(cut("a: &a\n  b: *a\nc: *a\n", "c").unwrap_err().code, "endless-alias");
        assert_eq!(cut("a: &a\n  b: *a\nc: 1\n", "a").unwrap().text, "&a\nb: *a\n");
    }

    #[test]
    fn documents_stand_on_their_own() {
        for (text, expected) in [
            ("a: 1\n---\nb: 2\n", vec!["a: 1\n", "b: 2\n"]),
            (
                "# head\n---\n# one\na: 1\n# end of one\n--- # two\nb: 2\n...\n# three\n---\nc: 3\n",
                vec![
                    "# head\n# one\na: 1\n# end of one\n",
                    "# two\nb: 2\n",
                    "# three\nc: 3\n",
                ],
            ),
            ("---\n---\na: 1\n---\n", vec!["", "a: 1\n", ""]),
            ("a: 1\n---\n# nothing\n", vec!["a: 1\n", "# nothing\n"]),
            ("--- |\n  x\n--- 'y'\n", vec!["|\n  x\n", "'y'\n"]),
            (
                "  a: 1\n  b: 2\n---\n  # c\n  c: 3\n",
                vec!["  a: 1\n  b: 2\n", "  # c\n  c: 3\n"],
            ),
            ("\n\tx\n\n# c\n", vec!["x\n\n# c\n"]),
            ("--- |+\n  x\n\n---\na\n", vec!["|+\n  x\n\n", "a\n"]),
            (
                "%TAG !e! tag:e.com,2000:\n---\na: !e!b c\n...\n---\nd\n",
                vec!["%TAG !e! tag:e.com,2000:\n---\na: !e!b c\n", "d\n"],
            ),
        ] {
            let tree = parse(text).valid().unwrap();
            let places = Places::new(&tree);
            let mut cutter = Cutter::new(&places);
            let found: Vec<_> = (0..tree.documents().len())
                .map(|number| {
                    cutter
                        .document(number)
                        .unwrap_or_else(|problem| panic!("{text:?}: {problem}"))
                        .text
                })
                .collect();
            assert_eq!(found, expected, "{text:?}");
        }
    }

    #[test]
    fn values_are_shown_without_anchors() {
        let text = "a: &a\n  x: 'one' # c\n  y: [1, 2]\nb:\n  <<: *a\n  z: 3\nc: *a\nd: |\n  x\n   y\ne:\n";
        let tree = parse(text).valid().unwrap();
        for (path, expected, single) in [
            ("a.x", "'one'", Some("one")),
            ("a.y[1]", "2", Some("2")),
            ("a", "x: 'one' # c\ny: [1, 2]\n", None),
            ("b.x", "'one'", Some("one")),
            ("b.<<.x", "'one'", Some("one")),
            ("c.y", "[1, 2]", None),
            ("c", "x: 'one' # c\ny: [1, 2]\n", None),
            ("b", "<<:\n  x: 'one'\n  y: [1, 2]\nz: 3\n", None),
            ("d", "|\n  x\n   y\n", Some("x\n y\n")),
            ("e", "", Some("")),
        ] {
            let shown = tree
                .get(0, &path.parse().unwrap())
                .unwrap_or_else(|problem| panic!("{path}: {problem}"));
            assert_eq!(
                (shown.text.as_str(), shown.single.as_deref()),
                (expected, single),
                "{path}"
            );
        }
    }
}
