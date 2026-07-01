//! Cuts a part out of a JSON text: the value and the comments around it.

use super::{Cut, Cutter, unknown_part};
use crate::cut::Pieces;
use crate::entries::{Entry, Places};
use crate::expected::{Expected, Item, Source};
use crate::lines::{
    blank_lines_between, count_breaks, is_blank_line, line_end, lines, next_line, skip_blanks, slice, without_break,
};
use crate::problem::Result;
use crate::text::{Span, line_start};
use crate::tree::{Comment, NodeId};

/// A comment outside of the value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Remark<'t> {
    pub(crate) span: Span,
    /// Without the indentation of its first line.
    pub(crate) lines: Vec<&'t str>,
    /// Between this comment and what comes next on the way to the value.
    pub(crate) blank_lines: usize,
    /// Behind the last line of the value.
    pub(crate) is_beside: bool,
}

impl Remark<'_> {
    /// True for `//`, which needs the rest of its line.
    pub(crate) fn ends_line(&self) -> bool {
        self.lines.first().is_some_and(|line| line.starts_with("//"))
    }

    pub(crate) fn written(&self, margin: &str, newline: &str) -> String {
        let mut written = String::new();
        for (number, line) in self.lines.iter().enumerate() {
            if number > 0 {
                written.push_str(newline);
                written.push_str(if line.is_empty() { "" } else { margin });
            }
            written.push_str(line);
        }
        written
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Line<'t> {
    /// With its indentation, without its line break.
    pub(crate) whole: &'t str,
    /// Without the indentation of the value.
    pub(crate) text: &'t str,
    pub(crate) line_break: &'t str,
}

/// A value in JSON with its comments, in a file or in a part.
#[derive(Clone, Debug)]
pub(crate) struct JsonPart<'t> {
    pub(crate) above: Vec<Remark<'t>>,
    pub(crate) value: Span,
    pub(crate) lines: Vec<Line<'t>>,
    /// The indentation that the lines below the first one share, `None` for a value on one line.
    pub(crate) margin: Option<&'t str>,
    /// The indentation of the line on which the value starts.
    pub(crate) first_margin: &'t str,
    pub(crate) below: Vec<Remark<'t>>,
}

impl<'t> JsonPart<'t> {
    /// The value with the comments in this range.
    pub(crate) fn of(places: &Places<'t>, value: NodeId, range: Span) -> JsonPart<'t> {
        let (start, end) = (places.start(value), places.end(value));
        let above = places.comments_between(range.start as usize, start);
        let below = places.comments_between(end, range.end as usize);
        let margin = margin(places, start, end);
        let first_margin = places.blanks_of_line(start);
        JsonPart {
            above: above
                .iter()
                .enumerate()
                .map(|(number, comment)| {
                    let next = above.get(number + 1);
                    let next = next.map_or(start, |next| next.span.start as usize);
                    remark(places, comment, (comment.span.end as usize, next), false)
                })
                .collect(),
            value: Span::new(start, end),
            lines: value_lines(places, start, end, margin.unwrap_or(first_margin)),
            margin,
            first_margin,
            below: below
                .iter()
                .enumerate()
                .map(|(number, comment)| {
                    let before = number.checked_sub(1).and_then(|before| below.get(before));
                    let ends_line = before.is_some_and(|before| places.tree.raw(before.span).starts_with("//"));
                    let before = before.map_or(end, |before| before.span.end as usize);
                    let gap = (before, comment.span.start as usize);
                    let is_beside = !ends_line && count_breaks(slice(places.text, gap.0, gap.1)) == 0;
                    remark(places, comment, gap, is_beside)
                })
                .collect(),
        }
    }

    /// The whole text of a part. `None` without a value.
    pub(crate) fn whole(places: &Places<'t>) -> Option<JsonPart<'t>> {
        let all = Span::new(0, places.text.len());
        Some(JsonPart::of(places, places.root(0)?, all))
    }

    pub(crate) fn has_comments(&self) -> bool {
        !self.above.is_empty() || !self.below.is_empty()
    }

    pub(crate) fn text(&self, newline: &str) -> String {
        let mut text = String::new();
        for remark in &self.above {
            text.push_str(&remark.written("", newline));
            text.push_str(&newline.repeat(1 + remark.blank_lines));
        }
        for line in &self.lines {
            text.push_str(line.text);
            text.push_str(line.line_break);
        }
        for remark in &self.below {
            if remark.is_beside {
                text.push(' ');
            } else {
                text.push_str(&newline.repeat(1 + remark.blank_lines));
            }
            // the same line gives the comment its margin when the part is read again
            let line = slice(&text, line_start(&text, text.len()), text.len());
            let margin = slice(line, 0, skip_blanks(line, 0)).to_string();
            text.push_str(&remark.written(&margin, newline));
        }
        text.push_str(newline);
        text
    }
}

impl<'t> Cutter<'_, 't> {
    /// A part of a JSON text, which is JSON too.
    pub(crate) fn json_entry(&self, entries: &[Entry], index: usize) -> Result<Cut<'t>> {
        let places = self.places;
        let Some(entry) = entries.get(index) else {
            return Err(unknown_part());
        };
        let range = places.comment_range(entries, index);
        let text = JsonPart::of(places, entry.value, range).text(places.newline);
        let mut expected = Expected::documents(vec![Item::Value(Source {
            tree: places.tree,
            node: entry.value,
        })]);
        let comments = places.comments_between(range.start as usize, range.end as usize);
        expected.comments = comments.iter().map(|comment| places.comment_text(comment)).collect();
        let checked = expected
            .check(&places.tree.read_part(&text))
            .map_err(|problem| self.explain(problem, entry.value))?;
        Ok(Cut {
            value: Some(entry.value),
            pieces: Pieces::default(),
            with_aliases: String::new(),
            text,
            notes: Vec::new(),
            checked,
        })
    }
}

impl<'t> Places<'t> {
    /// The indentation of the line with this place.
    pub(crate) fn blanks_of_line(&self, at: usize) -> &'t str {
        let line = self.line_start(at);
        slice(self.text, line, skip_blanks(self.text, line).min(at))
    }

    /// True if the line starts inside of a comment such as `/* */`.
    fn is_in_comment(&self, line: usize) -> bool {
        let next = self
            .comments
            .partition_point(|comment| (comment.span.start as usize) < line);
        let before = next.checked_sub(1).and_then(|before| self.comments.get(before));
        before.is_some_and(|comment| comment.span.end as usize > line)
    }
}

fn remark<'t>(places: &Places<'t>, comment: &Comment, gap: (usize, usize), is_beside: bool) -> Remark<'t> {
    let margin = places.blanks_of_line(comment.span.start as usize);
    let text = places.tree.raw(comment.span);
    let text_lines = lines(text).map(without_break).enumerate();
    Remark {
        span: comment.span,
        lines: text_lines
            .map(|(number, line)| {
                if number == 0 {
                    line
                } else {
                    without_margin(line, margin)
                }
            })
            .collect(),
        blank_lines: blank_lines_between(slice(places.text, gap.0, gap.1)),
        is_beside,
    }
}

fn margin<'t>(places: &Places<'t>, start: usize, end: usize) -> Option<&'t str> {
    // a file with everything on one line gets slow without this end
    let text = slice(places.text, 0, end);
    let mut margin: Option<&str> = None;
    let mut at = next_line(text, start);
    while at < end {
        if !is_blank_line(text, at) && !places.is_in_comment(at) {
            let blanks = slice(text, at, skip_blanks(text, at));
            margin = Some(margin.map_or(blanks, |margin| slice(margin, 0, common_length(margin, blanks))));
        }
        at = next_line(text, at);
    }
    margin
}

fn value_lines<'t>(places: &Places<'t>, start: usize, end: usize, margin: &str) -> Vec<Line<'t>> {
    let text = slice(places.text, 0, end);
    let mut found = Vec::new();
    let mut at = start;
    while at < end {
        let (content, next) = (line_end(text, at), next_line(text, at));
        let whole = slice(text, at, content);
        found.push(Line {
            whole,
            text: if at == start {
                whole
            } else {
                without_margin(whole, margin)
            },
            line_break: slice(text, content, next),
        });
        at = next;
    }
    found
}

fn without_margin<'l>(line: &'l str, margin: &str) -> &'l str {
    let blanks = slice(line, 0, skip_blanks(line, 0));
    line.get(common_length(blanks, margin)..).unwrap_or(line)
}

fn common_length(one: &str, two: &str) -> usize {
    one.bytes().zip(two.bytes()).take_while(|(one, two)| one == two).count()
}
