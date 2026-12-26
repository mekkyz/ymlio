//! The lines of a part and where they come from.

use crate::change::apply;
use crate::entries::{Entry, Places};
use crate::find::Found;
use crate::lines::{
    count_spaces, is_blank_line, is_first_on_line, is_line_start, is_mark, line_end, line_start_of_text, lines,
    next_line, removable, skip_blanks, slice, without_break,
};
use crate::put::edit;
use crate::text::{Span, break_length};
use crate::tree::{Comment, NodeId, TokenKind};
use crate::value::expand_tag;
use crate::write::independent_tag;
use std::borrow::Cow;

/// One line of a part and its origin.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Piece<'t> {
    /// The whole line with its line break, or just a comment.
    pub(crate) source: Span,
    /// Bytes at the start of the line that are not in the part.
    pub(crate) indent: usize,
    /// The line in the part, without its line break.
    pub(crate) line: Cow<'t, str>,
    /// A comment that shares its line with something else.
    pub(crate) is_loose: bool,
    /// A space was added in front, so that `---` or `...` is not read as a marker.
    pub(crate) is_guarded: bool,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Pieces<'t> {
    pub(crate) list: Vec<Piece<'t>>,
    /// The number of lines above the value, and their column.
    pub(crate) head: usize,
    pub(crate) head_column: usize,
    /// Where a first comment above the key would go.
    pub(crate) above: Option<usize>,
    /// The column of the value in the source.
    pub(crate) column: usize,
}

/// What a part keeps from above the value of its document.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Above {
    /// Only the comments, so that the value can be placed in another text.
    Comments,
    /// Also the lines with % and the `---` below them.
    Directives,
    /// Also a `---` that nothing needs.
    StartMark,
}

struct Area {
    start: usize,
    end: usize,
    is_full_line: bool,
    column: usize,
    /// See [`Places::tabs_before`].
    tabs: Vec<Span>,
}

impl<'t> Places<'t> {
    pub(crate) fn pieces_of_entry(&self, entries: &[Entry], index: usize) -> Pieces<'t> {
        let Some(entry) = entries.get(index) else {
            return Pieces::default();
        };
        let range = self.comment_range(entries, index);
        let (from, mut to) = (range.start as usize, range.end as usize);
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
                    tabs: self.tabs_before(entry.value),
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
        if self.takes_comments(entry.value) {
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
        let content_end = self.end_of_content(entry.value);
        let area = self.value_area(entry.value, mark, to.min(content_end));
        self.add_lines(&mut pieces, &area);
        self.add_comments_behind_dots(&mut pieces, content_end, to);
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

    pub(crate) fn pieces_of_document(&self, number: usize, above: Above) -> Pieces<'t> {
        let region = self.region(number);
        let after_mark = self.after_start_mark(number);
        let marked = self.tree.documents().get(number).filter(|document| match above {
            Above::Comments => false,
            Above::Directives => self.has_directives(number),
            Above::StartMark => document.has_start_mark,
        });
        let mut pieces = Pieces::default();
        let mut start = marked.map_or(after_mark, |document| document.span.start as usize);
        let end = region.content_end;
        self.add_comments(&mut pieces, region.span.start as usize, start, 0);
        let root = self.root(number).filter(|root| !self.is_absent(*root));
        let goes_above = root.is_some_and(|root| self.takes_comments(root));
        if goes_above {
            self.add_comments_behind_dots(&mut pieces, region.content_end, region.span.end as usize);
        }
        pieces.head = pieces.list.len();
        if !is_line_start(self.text, start) {
            // the rest of the line with the ---
            start = skip_blanks(self.text, start);
            start += break_length(self.text.as_bytes(), start);
        }
        let comments = self.comments_between(start, end);
        let value_end = root.map(|root| self.end(root));
        let last = comments.last().map(|comment| comment.span.end as usize).max(value_end);
        // a comment between a line with % and the --- is not the last line
        let last = last.filter(|last| marked.is_none() || *last > after_mark);
        let last = last.or(marked.map(|_| end)).unwrap_or(start);
        while start < last && is_blank_line(self.text, start) {
            start = next_line(self.text, start);
        }
        if slice(self.text, start, skip_blanks(self.text, start)).contains('\t') {
            // a tab is only allowed below another line, and no map or list starts with one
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
                    tabs: Vec::new(),
                },
            );
        }
        if !goes_above {
            self.add_comments_behind_dots(&mut pieces, region.content_end, region.span.end as usize);
        }
        pieces
    }

    /// Below an empty | or a text at the first column, a comment would become a part of the text. So it goes above.
    fn takes_comments(&self, value: NodeId) -> bool {
        let is_open = || self.node(value).indent == 0 || self.tree.value(value).trim_matches('\n').is_empty();
        self.is_block_text(value) && is_open()
    }

    /// The lines to edit and where they end. A comment that could belong to the next entry is left out.
    pub(crate) fn pieces_to_edit(&self, document: usize, found: &Found) -> (Pieces<'t>, usize) {
        let value = found.value;
        let entry = self.entry_of(value);
        let mut pieces = Pieces::default();
        let Some(entry) = entry else {
            // comments beside or below a %YAML are not shown
            let content_end = self.region(document).content_end;
            let comments = self.comments_between(self.after_start_mark(document), content_end);
            let start = comments.first().map_or(self.start(value), |first| {
                self.start(value).min(first.span.start as usize)
            });
            let end = comments
                .last()
                .map_or(self.end(value), |last| self.end(value).max(last.span.end as usize));
            let is_full_line = is_first_on_line(self.text, start);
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
                    tabs: Vec::new(),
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
                    tabs: self.tabs_before(value),
                },
            );
            return (pieces, end);
        }
        if self.is_absent(value) {
            return (pieces, end);
        }
        let entries = self.entries(entry.owner);
        let to = self.range_in_document(&entries, entry.index).end as usize;
        let column = self.column(entry.start);
        let mut comments = self.comments_between(end, to).iter();
        let belongs = |comment: &&Comment| !comment.has_own_line || self.column(comment.span.start as usize) > column;
        let to = comments.rfind(belongs).map_or(end, |comment| comment.span.end as usize);
        let area = self.value_area(value, entry.mark.unwrap_or(start), to);
        let end = area.end;
        self.add_lines(&mut pieces, &area);
        (pieces, end)
    }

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
            tabs: self.tabs_before(value),
        }
    }

    /// The indentation with tabs between a tag or an anchor and its value. Many programs read it only in brackets.
    pub(super) fn tabs_before(&self, id: NodeId) -> Vec<Span> {
        let mut found = Vec::new();
        if !self.has_properties(id) {
            return found;
        }
        let end = self.node(id).span.start as usize;
        let text = slice(self.text, 0, end);
        let mut at = next_line(text, self.start(id));
        while at < end {
            let blanks = Span::new(at, skip_blanks(text, at));
            if self.tree.raw(blanks).contains('\t') {
                found.push(blanks);
            }
            at = next_line(text, at);
        }
        found
    }

    /// The column that becomes the first one in the part.
    pub(super) fn content_column(&self, value: NodeId, start: usize, is_full_line: bool, end: usize) -> usize {
        if self.is_block_collection(value) {
            return self.node(value).indent as usize;
        }
        if self.is_block_text(value) {
            return self.column_around(value);
        }
        // stop at the end of the part, or files with one very long line get slow
        let text = slice(self.text, 0, end);
        let first = if is_full_line { start } else { next_line(text, start) };
        let full_lines = lines(slice(text, first, end)).filter(|line| !is_blank_line(line, 0));
        full_lines.map(|line| count_spaces(line, 0)).min().unwrap_or(0)
    }

    /// 0 for a whole document.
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

    /// The first one starts at the first column, because in a deeper one it would become part of a text above.
    fn add_comments_behind_dots(&self, pieces: &mut Pieces<'t>, start: usize, end: usize) {
        let first = self.comments_between(start, end).first();
        let column = first.map_or(0, |comment| self.column(comment.span.start as usize));
        self.add_comments(pieces, start, end, column);
    }

    /// Puts each comment on a line of its own and keeps the empty lines after it.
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
            let tabs = area.tabs.iter().find(|tabs| tabs.start as usize == at);
            let indent = match tabs {
                Some(tabs) => tabs.len(),
                None if is_full => removable(line, area.column, after_return),
                None => 0,
            };
            let line = rewritten(
                slice(text, at + indent, line_end(text, at).min(end)),
                at + indent,
                &tags,
            );
            let needs_guard = (!is_full || pieces.list.is_empty() || tabs.is_some()) && is_mark(&line);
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

    /// False for the `---` and `...` between documents.
    fn is_in_value(&self, at: usize) -> bool {
        let tokens = self.tree.tokens();
        let token = tokens.get(tokens.partition_point(|token| token.span.end as usize <= at));
        token.is_some_and(|token| token.kind != TokenKind::DocumentStart)
    }

    /// Tags that need a `%TAG` line, with a form that works without one.
    pub(super) fn tags_to_rewrite(&self, start: usize, end: usize) -> Vec<(Span, String)> {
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
            let is_known = expand_tag(self.tree.raw(span), &[]).as_deref() == Some(&tag);
            (!is_known).then(|| (span, independent_tag(&tag)))
        });
        written.collect()
    }

    fn document_at(&self, at: usize) -> Option<usize> {
        let documents = self.tree.documents();
        documents
            .partition_point(|document| document.span.start as usize <= at)
            .checked_sub(1)
    }
}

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

    pub(crate) fn text(&self, places: &Places, ends_open: bool) -> String {
        let mut text = String::new();
        for (index, piece) in self.list.iter().enumerate() {
            text.push_str(&piece.line);
            let source = places.tree.raw(piece.source);
            let length = source.len() - without_break(source).len();
            let own_break = source.get(source.len() - length..).unwrap_or_default();
            if length > 0 && !piece.is_loose {
                // a blank line ending in two kinds of line breaks keeps both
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
