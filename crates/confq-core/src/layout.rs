//! Which lines belong to each entry of a map or a list, and which ones stand between them. An entry moves with its lines.

use crate::delete::comments_of;
use crate::editor::comma_after;
use crate::entries::{Entry, Places, is_gap};
use crate::lines::{is_blank_line, is_first_on_line, is_line_start, lines, next_line, skip_blanks, slice, spaces};
use crate::problem::{Problem, Result};
use crate::text::{Span, excerpt, is_like_key, line_start};
use crate::tree::{Comment, NodeId};
use std::collections::HashSet;
use std::ops::Range;

/// Comments that touch each other.
type Block = Span;

#[derive(Clone, Debug)]
pub(crate) struct Layout {
    pub(crate) entries: Vec<Entry>,
    /// The lines of each entry with its own comments. In brackets, only its characters.
    pub(crate) parts: Vec<Span>,
    /// Entries can only change places inside of a group.
    pub(crate) groups: Vec<Range<usize>>,
    /// The comments for which a rule decides, because it is not obvious whether they stay.
    pub(crate) fixed: Vec<Fixed>,
    /// The column of the entries if the first one stands behind a dash.
    pub(crate) behind_dash: Option<usize>,
    /// Where the comma of each entry is, only for JSON with an entry on each line.
    pub(crate) commas: Option<Vec<Option<usize>>>,
}

/// A comment that touches an entry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Fixed {
    pub(crate) comment: Span,
    /// The entry that it touches.
    pub(crate) index: usize,
    pub(crate) why: Why,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Why {
    /// It can be about the whole file.
    Top,
    /// More entries follow, and none of them has a comment of its own.
    Heading,
    /// Nothing follows, such as for an entry that is commented out.
    End,
    /// It goes with the entry above, because it looks like switched-off lines of it.
    SwitchedOff,
}

/// The comments between two entries.
#[derive(Default)]
struct Between {
    /// The end of the lines above, with the comments that belong to them.
    end: usize,
    /// The comments directly above the next entry.
    above: Option<Block>,
    has_blank_above: bool,
    /// Comments that touch no entry.
    has_others: bool,
    /// The comments directly below the last entry.
    below: Option<Block>,
    /// The first line that is switched off in the entry above.
    switched_off: Option<Block>,
}

impl Layout {
    pub(crate) fn of(places: &Places, owner: NodeId) -> Result<Layout> {
        Layout::with(places, owner, |_, _| true)
    }

    /// Every comment belongs to the entry that it touches, without the rules for headings and the like.
    pub(crate) fn touching(places: &Places, owner: NodeId) -> Result<Layout> {
        Layout::with(places, owner, |_, _| false)
    }

    /// `stays` is false if a comment that touches an entry in this way belongs to it.
    fn with(places: &Places, owner: NodeId, stays: impl Fn(Why, usize) -> bool) -> Result<Layout> {
        let entries = places.entries(owner).to_vec();
        if places.is_flow(owner) {
            Layout::in_brackets(places, owner, entries, stays)
        } else {
            Ok(Layout::of_lines(places, entries, stays))
        }
    }

    fn in_brackets(
        places: &Places,
        owner: NodeId,
        entries: Vec<Entry>,
        stays: impl Fn(Why, usize) -> bool,
    ) -> Result<Layout> {
        let node = places.node(owner);
        let mut comments = places
            .comments_between(node.span.start as usize, places.end(owner))
            .iter();
        let is_json = places.tree.is_json();
        let is_inside = |comment: &Comment| {
            let next = entries.partition_point(|entry| entry.start <= comment.span.start as usize);
            let entry = next.checked_sub(1).and_then(|index| entries.get(index));
            entry.is_some_and(|entry| places.node(entry.value).span.contains(comment.span))
        };
        if let Some(comment) = comments.find(|comment| !is_json || !is_inside(comment)) {
            if let Some(layout) = Layout::of_json_lines(places, owner, &entries).filter(|_| is_json) {
                return Ok(layout.with_headings(places, owner, stays));
            }
            let message = "it is not clear which entry a comment in brackets belongs to";
            let hint = if is_json {
                "put each entry with its comments on lines of its own first"
            } else {
                ""
            };
            return Err(Problem::new("unclear-comment", message, hint).at(places.tree.place(comment.span.start)));
        }
        let part = |entry: &Entry| Span::new(entry.start, end_of(places, entry));
        Ok(Layout {
            parts: entries.iter().map(part).collect(),
            groups: groups(places, &entries, |_| false),
            fixed: Vec::new(),
            behind_dash: None,
            commas: None,
            entries,
        })
    }

    /// `None` if two entries, or an entry and a bracket, are on the same line.
    fn of_json_lines(places: &Places, owner: NodeId, entries: &[Entry]) -> Option<Layout> {
        let text = places.text;
        let mut commas = Vec::new();
        let mut parts: Vec<Span> = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let own = comments_of(places, entries, index, false);
            let value_end = end_of(places, entry);
            let comma = comma_after(places, value_end, places.end(owner));
            let first = own.first().map(|comment| comment.span.start as usize);
            let last = own.last().map(|comment| comment.span.end as usize);
            let start = first.map_or(entry.start, |first| first.min(entry.start));
            let end = value_end.max(last.unwrap_or(0)).max(comma.map_or(0, |comma| comma + 1));
            let line = places.line_start(start);
            let is_apart = parts.last().is_none_or(|above| above.end as usize <= line);
            if !is_apart || !is_first_on_line(text, start) || !is_blank_line(text, end) {
                return None;
            }
            parts.push(Span::new(line, next_line(text, end)));
            commas.push(comma);
        }
        let has_others = |index: usize| {
            let above = index.checked_sub(1).and_then(|index| parts.get(index));
            let here = parts.get(index).map(|part| part.start as usize);
            above
                .zip(here)
                .is_some_and(|(above, here)| !places.comments_between(above.end as usize, here).is_empty())
        };
        Some(Layout {
            groups: groups(places, entries, has_others),
            fixed: Vec::new(),
            behind_dash: None,
            commas: Some(commas),
            entries: entries.to_vec(),
            parts,
        })
    }

    /// The same rules for JSON. A line such as `// "lib": [],` is no comment about the entry below it.
    fn with_headings(mut self, places: &Places, owner: NodeId, stays: impl Fn(Why, usize) -> bool) -> Layout {
        let text = places.text;
        let (open, close) = (places.node(owner).span.start as usize + 1, places.end(owner) - 1);
        let mut is_named = false;
        for index in (0..self.entries.len()).rev() {
            let part = self.parts.get(index).copied().unwrap_or_default();
            let start = self
                .entries
                .get(index)
                .map_or(0, |entry| places.line_start(entry.start));
            let above = places.comments_between(part.start as usize, start);
            let end = index.checked_sub(1).and_then(|index| self.parts.get(index));
            let end = end.map_or(next_line(text, open), |above| above.end as usize);
            let has_others = !places.comments_between(end, part.start as usize).is_empty();
            if let [first, .., last] | [first @ last] = above {
                let comment = Span::new(first.span.start as usize, last.span.end as usize);
                let next = places.comments_between(part.end as usize, close).first();
                let next = next.map(|comment| comment.span.start as usize);
                let next = next
                    .into_iter()
                    .chain(self.entries.get(index + 1).map(|entry| entry.start))
                    .min();
                let follows = next.is_some_and(|next| !has_blank_line(text, part.end as usize, next));
                let is_root = places.tree.parent(owner).is_none() && places.true_path.is_document();
                let is_top = is_root && places.comments.first() == Some(first);
                let why = if is_top && index == 0 && stays(Why::Top, 0) {
                    Some(Why::Top)
                } else if (index == 0 && !self.fixed.is_empty() || has_blank_line(text, end, part.start as usize))
                    && follows
                    && !is_named
                    && stays(Why::Heading, index)
                {
                    Some(Why::Heading)
                } else {
                    None
                };
                if let Some(why) = why {
                    self.fixed.push(Fixed { comment, index, why });
                    if let Some(own) = self.parts.get_mut(index) {
                        *own = Span::new(start, part.end as usize);
                    }
                }
                let is_off = places
                    .comment_text(first)
                    .trim_start_matches(['/', '*', ' '])
                    .starts_with('"');
                is_named = why.is_none() && (is_named || !is_off);
            }
            is_named &= !has_others;
        }
        self.fixed.reverse();
        let starts = self.groups.iter().map(|group| group.start);
        let borders: HashSet<usize> = starts.chain(self.fixed.iter().map(|fixed| fixed.index)).collect();
        self.groups = groups(places, &self.entries, |index| borders.contains(&index));
        let end = self.parts.last().map_or(close, |last| last.end as usize);
        let below = places.comments_between(end, close).first().map(|comment| comment.span);
        if let Some(comment) = below.filter(|below| !has_blank_line(text, end, below.start as usize)) {
            let (index, why) = (self.entries.len() - 1, Why::End);
            self.fixed.push(Fixed { comment, index, why });
        }
        self
    }

    fn of_lines(places: &Places, entries: Vec<Entry>, stays: impl Fn(Why, usize) -> bool) -> Layout {
        let mut around: Vec<Between> = (0..=entries.len())
            .map(|index| between(places, &entries, index))
            .collect();
        if let Some(last) = around.last_mut().filter(|_| !stays(Why::End, 0))
            && let Some(below) = last.below.take()
        {
            last.end = next_line(places.text, below.end as usize);
        }
        let has_top = stays(Why::Top, 0) && is_top_comment(places, &entries, around.first());
        let mut has_heading = false;
        // from the end, because a heading ends the group above it
        let mut fixed = Vec::new();
        let mut is_fixed = vec![false; entries.len()];
        let mut is_named = false;
        for (index, (entry, here)) in entries.iter().zip(&around).enumerate().rev() {
            let next = around.get(index + 1).filter(|_| index + 1 < entries.len());
            let follows = next.is_some_and(|next| !next.has_blank_above_entry(places, entries.get(index + 1)));
            let is_merge = is_merge(places, entry);
            let why = if has_top && index == 0 {
                Some(Why::Top)
            } else if (here.has_blank_above || index == 0 && has_heading)
                && follows
                && !is_named
                && !is_merge
                && stays(Why::Heading, index)
            {
                has_heading |= here.above.is_some();
                Some(Why::Heading)
            } else {
                None
            };
            match (here.above, why) {
                (Some(comment), Some(why)) => {
                    fixed.push(Fixed { comment, index, why });
                    if let Some(is_fixed) = is_fixed.get_mut(index) {
                        *is_fixed = true;
                    }
                    is_named = false;
                }
                (Some(_), None) => is_named = true,
                (None, _) => {}
            }
            is_named &= !here.has_others && !is_merge;
        }
        fixed.reverse();
        let is_fixed = |index: usize| is_fixed.get(index) == Some(&true);
        let part = |(index, entry): (usize, &Entry)| {
            let above = around
                .get(index)
                .and_then(|here| here.above)
                .filter(|_| !is_fixed(index));
            let start = above.map_or(entry.start, |above| above.start as usize);
            let start = if is_first_on_line(places.text, start) {
                places.line_start(start)
            } else {
                start
            };
            Span::new(start, around.get(index + 1).map_or(start, |next| next.end))
        };
        let parts = entries.iter().enumerate().map(part).collect();
        let is_border = |index: usize| is_fixed(index) || around.get(index).is_some_and(|here| here.has_others);
        let groups = groups(places, &entries, is_border);
        if let Some(comment) = around.last().and_then(|last| last.below)
            && let Some(index) = entries.len().checked_sub(1)
        {
            let why = Why::End;
            fixed.push(Fixed { comment, index, why });
        }
        let switched_off = around.iter().skip(1).enumerate();
        fixed.extend(switched_off.filter_map(|(index, here)| {
            let (comment, why) = (here.switched_off?, Why::SwitchedOff);
            Some(Fixed { comment, index, why })
        }));
        let first = entries
            .first()
            .filter(|first| !is_first_on_line(places.text, first.start));
        Layout {
            parts,
            groups,
            fixed,
            behind_dash: first.map(|first| places.column(first.start)),
            commas: None,
            entries,
        }
    }

    /// The blanks in front of an entry behind a dash, and the lines of the entry.
    pub(crate) fn lines<'t>(&self, places: &Places<'t>, index: usize) -> (String, &'t str) {
        let part = self.parts.get(index).copied().unwrap_or_default();
        let text = slice(places.text, part.start as usize, part.end as usize);
        let column = self.behind_dash.filter(|_| index == 0).unwrap_or_default();
        (spaces(column), text)
    }

    /// The lines of an entry in JSON, with a comma or without one.
    pub(crate) fn json_lines(&self, places: &Places, index: usize, has_comma: bool) -> String {
        let (_, lines) = self.lines(places, index);
        let start = self.parts.get(index).map_or(0, |part| part.start as usize);
        let comma = self.commas.as_ref().and_then(|commas| *commas.get(index)?);
        let end = self.entries.get(index).map_or(start, |entry| end_of(places, entry));
        let at = comma.unwrap_or(end) - start;
        let rest = lines.get(at + usize::from(comma.is_some())..).unwrap_or_default();
        let comma = if has_comma { "," } else { "" };
        format!("{}{comma}{rest}", slice(lines, 0, at))
    }

    /// What stands between an entry and the one above it.
    pub(crate) fn gap<'t>(&self, places: &Places<'t>, index: usize) -> &'t str {
        let end = index.checked_sub(1).and_then(|index| self.parts.get(index));
        let (Some(end), Some(start)) = (end, self.parts.get(index)) else {
            return "";
        };
        slice(places.text, end.end as usize, start.start as usize)
    }
}

/// Checks that entries only changed their places: each one has the lines and the comments that it had, no one has left its
/// group, and what stands between the groups still does. `order` has the old index of each entry.
pub(crate) fn check_order(before: &Places, after: &Places, owner: NodeId, order: &[usize]) -> Result<()> {
    let old = Layout::of(before, owner)?;
    if !after.tree.has_node(owner) {
        return Err(Problem::new("other-lines", "the number of entries changes", ""));
    }
    // an entry with a comment can become the first one or the last one of the file or of a group
    let is_known = |why: Why, index: usize| {
        let is_same = |fixed: &Fixed| fixed.why == why && (why != Why::Heading || fixed.index == index);
        old.fixed.iter().any(is_same)
    };
    let new = Layout::with(after, owner, is_known)?;
    let wrong = |index: usize, message: &str| {
        let place = old
            .entries
            .get(index)
            .map(|entry| before.tree.place(entry.start as u32));
        let problem = Problem::new("other-lines", message, "");
        place.map_or(problem.clone(), |place| problem.at(place))
    };
    if new.parts.len() != order.len() || old.parts.len() != order.len() {
        return Err(wrong(0, "the number of entries changes"));
    }
    for group in &old.groups {
        let mut found: Vec<_> = order.get(group.clone()).unwrap_or_default().to_vec();
        found.sort_unstable();
        if !found.iter().copied().eq(group.clone()) {
            return Err(wrong(group.start, "an entry would leave its group"));
        }
    }
    for (index, from) in order.iter().enumerate() {
        let ((old_start, old_text), (new_start, new_text)) = (old.lines(before, *from), new.lines(after, index));
        let without_comma = [(&old, before, *from), (&new, after, index)].map(|(layout, places, index)| {
            let has_lines = layout.commas.is_some();
            has_lines.then(|| layout.json_lines(places, index, false))
        });
        let [old_text, new_text] = match &without_comma {
            [Some(old), Some(new)] => [old.as_str(), new.as_str()],
            _ => [old_text, new_text],
        };
        let is_same_break = old_text.ends_with(['\n', '\r']) != new_text.ends_with(['\n', '\r'])
            || old_text.ends_with("\r\n") == new_text.ends_with("\r\n");
        let [old_lines, new_lines] = [old_text, new_text].map(without_last_break);
        if old_start + old_lines != new_start + new_lines || !is_same_break {
            return Err(wrong(*from, "an entry would get other lines or comments"));
        }
    }
    let gaps = |layout: &Layout, places: &Places| -> (Vec<Vec<String>>, usize) {
        let gaps: Vec<&str> = (1..order.len()).map(|index| layout.gap(places, index)).collect();
        let is_text = |line: &&str| !is_blank_line(line, 0);
        let texts = gaps
            .iter()
            .map(|gap| lines(gap).filter(is_text).map(|line| line.trim().to_string()).collect());
        (texts.collect(), gaps.iter().map(|gap| lines(gap).count()).sum())
    };
    if gaps(&old, before) != gaps(&new, after) {
        return Err(wrong(0, "something between the entries would change"));
    }
    Ok(())
}

impl Between {
    fn has_blank_above_entry(&self, places: &Places, entry: Option<&Entry>) -> bool {
        let start = self
            .above
            .map(|above| above.start as usize)
            .or(entry.map(|entry| entry.start));
        start.is_some_and(|start| has_blank_line(places.text, self.end, start))
    }
}

/// Entries between two borders. A merge key never moves, and nothing goes past it.
fn groups(places: &Places, entries: &[Entry], is_border: impl Fn(usize) -> bool) -> Vec<Range<usize>> {
    let mut groups: Vec<Range<usize>> = Vec::new();
    let mut is_after_merge = false;
    for (index, entry) in entries.iter().enumerate() {
        let is_merge = is_merge(places, entry);
        match groups.last_mut() {
            Some(last) if !is_border(index) && !is_merge && !is_after_merge => last.end = index + 1,
            _ => groups.push(index..index + 1),
        }
        is_after_merge = is_merge;
    }
    groups
}

fn is_merge(places: &Places, entry: &Entry) -> bool {
    entry.key.is_some_and(|key| places.tree.is_merge_key(key))
}

/// The end of the value, or of the key if it has none.
fn end_of(places: &Places, entry: &Entry) -> usize {
    let key = entry.key.map_or(entry.start, |key| places.end(key));
    places.end(entry.value).max(key).max(entry.mark.unwrap_or_default())
}

/// Looks at the lines between the entry `index` and the one above it.
fn between(places: &Places, entries: &[Entry], index: usize) -> Between {
    let text = places.text;
    let (previous, next) = (
        index.checked_sub(1).and_then(|index| entries.get(index)),
        entries.get(index),
    );
    let Some(entry) = previous.or(next) else {
        return Between::default();
    };
    let column = places.column(entry.start);
    let mut end = match previous {
        Some(previous) => {
            let end = end_of(places, previous);
            if is_line_start(text, end) {
                end
            } else {
                next_line(text, end)
            }
        }
        None => {
            let document = places.node(entry.owner).document as usize;
            let start = places.range_in_document(entries, 0).start as usize;
            let is_root = places.root(document) == Some(entry.owner);
            start.max(if is_root { places.after_start_mark(document) } else { 0 })
        }
    };
    // comments that count for a map around this one can still be about its last entry
    let (limit, next_content) = next.map_or_else(
        || {
            let limit = places.range_in_document(entries, index - 1).end as usize;
            (limit, next_content(places, end))
        },
        |next| (next.start, next.start),
    );
    let comments: Vec<&Comment> = places
        .comments_between(end, next_content)
        .iter()
        .filter(|comment| comment.has_own_line)
        .collect();
    let is_deeper = |comment: &&Comment| {
        let start = comment.span.start as usize;
        start < limit && places.column(start) > column
    };
    let deeper = comments.iter().rposition(is_deeper).filter(|_| previous.is_some());
    let deeper = deeper.map_or(0, |last| last + 1);
    let mut line = deeper
        .checked_sub(1)
        .and_then(|last| comments.get(last))
        .map_or(end, |last| next_line(text, last.span.end as usize));
    let mut was_off = false;
    let is_off = |comment: &&&Comment| {
        let touches = !has_blank_line(text, line, comment.span.start as usize);
        line = next_line(text, comment.span.end as usize);
        // such as the text below `#    command: >`
        let goes_on = |previous: &Entry| was_off && goes_on(places, comment, column_inside(places, previous));
        let is_off = |previous: &Entry| touches && is_off_in(places, previous, comment) || goes_on(previous);
        was_off = previous.is_some_and(is_off);
        was_off
    };
    let off = comments.iter().skip(deeper).take_while(is_off).count();
    let switched_off = comments.get(deeper).filter(|_| off > 0).map(|comment| comment.span);
    let (inside, rest) = comments.split_at(deeper + off);
    if let Some(last) = inside.last() {
        end = next_line(text, last.span.end as usize);
    }
    let mut blocks: Vec<Block> = Vec::new();
    for comment in rest.iter().filter(|comment| (comment.span.start as usize) < limit) {
        match blocks.last_mut() {
            Some(block) if !has_blank_line(text, next_line(text, block.end as usize), comment.span.start as usize) => {
                block.end = comment.span.end;
            }
            _ => blocks.push(comment.span),
        }
    }
    let touches_next =
        |block: &Block| next.is_some_and(|next| !has_blank_line(text, next_line(text, block.end as usize), next.start));
    let above = blocks.last().copied().filter(touches_next);
    blocks.truncate(blocks.len() - usize::from(above.is_some()));
    let touches_previous = |block: &Block| {
        previous.is_some()
            && places.column(block.start as usize) == column
            && !has_blank_line(text, end, block.start as usize)
    };
    let first = blocks.first().copied().filter(touches_previous);
    let off_here = rest.first().filter(|comment| {
        let is_near = !has_blank_line(text, end, comment.span.start as usize);
        next.is_none() && is_near && is_off_beside(places, entry, column, comment)
    });
    let first = first.or(off_here.map(|comment| comment.span));
    if let (Some(first), Some(_)) = (first, next) {
        end = next_line(text, first.end as usize);
        blocks.remove(0);
    }
    // the line of the key or the dash above counts as a line
    let from = if previous.is_none() && !is_line_start(text, end) {
        next_line(text, end)
    } else {
        end
    };
    Between {
        end,
        has_blank_above: above.is_some_and(|above| {
            let from = blocks.last().map_or(from, |block| next_line(text, block.end as usize));
            has_blank_line(text, from, above.start as usize)
        }),
        above,
        has_others: !blocks.is_empty(),
        below: first.filter(|_| next.is_none()),
        switched_off,
    }
}

/// The next token that is no blank, no comment and no action.
pub(crate) fn next_content(places: &Places, at: usize) -> usize {
    let tokens = places.tree.tokens();
    let first = tokens.partition_point(|token| (token.span.start as usize) < at);
    let mut rest = tokens.get(first..).unwrap_or_default().iter();
    rest.find(|token| !is_gap(token.kind))
        .map_or(places.text.len(), |token| token.span.start as usize)
}

/// A comment that looks like a key or an item without its `#`.
struct Code {
    column: usize,
    has_indent: bool,
    is_item: bool,
}

impl Code {
    fn of(places: &Places, comment: &Comment) -> Option<Code> {
        let text = places.comment_text(comment);
        let behind = text.trim_start_matches('#');
        let code = behind.trim_start_matches(' ');
        let is_item = code == "-" || code.starts_with("- ");
        let key = code
            .find(": ")
            .or(code.find(":\t"))
            .or(code.strip_suffix(':').map(str::len));
        let is_key = key.is_some_and(|end| {
            let key = slice(code, 0, end).trim_end();
            let is_quoted = key.len() > 1 && key.starts_with(['"', '\'']) && key.ends_with(['"', '\'']);
            !key.is_empty() && (is_quoted || !key.contains([' ', '\t']))
        });
        (is_item || is_key).then(|| Code {
            column: places.column(comment.span.start as usize) + text.len() - code.len(),
            has_indent: behind.len() > code.len() + 1,
            is_item,
        })
    }
}

/// The column of a key or an item in a comment such as `#    ports:`, if it still has its indentation.
pub(crate) fn switched_off_at(places: &Places, comment: &Comment) -> Option<usize> {
    let code = Code::of(places, comment).filter(|code| code.has_indent)?;
    Some(code.column)
}

/// The same for a comment such as `# ports:` too, where the key was in the column of the `#`.
pub(crate) fn code_column(places: &Places, comment: &Comment) -> Option<usize> {
    let code = Code::of(places, comment)?;
    let start = places.column(comment.span.start as usize);
    Some(if code.has_indent { code.column } else { start })
}

/// True for a line below a switched-off one that is indented at least as far as `column`, and for a `#` alone.
pub(crate) fn goes_on(places: &Places, comment: &Comment, column: usize) -> bool {
    let whole = places.comment_text(comment);
    let text = whole.trim_start_matches('#');
    let blanks = text.len() - text.trim_start_matches(' ').len();
    let start = places.column(comment.span.start as usize) + whole.len() - text.len() + blanks;
    whole == "#" || blanks > 1 && start >= column
}

/// The column of the entries in the value of an entry, or one that no line has.
fn column_inside(places: &Places, entry: &Entry) -> usize {
    let inner = places.entries(entry.value);
    inner.first().map_or(usize::MAX, |inner| places.column(inner.start))
}

/// The first line of a comment up to a colon or an equals sign. What is behind it could be a password.
pub(crate) fn without_value(comment: &str) -> String {
    let line = comment.lines().next().unwrap_or_default().trim_end();
    let code = line.trim_start_matches(['#', '/', '*', ' ', '\t']);
    if code.starts_with(['"', '\'']) && !has_key_in_quotes(code) {
        return format!("{}...", slice(line, 0, line.len() - code.len()));
    }
    let (from, rest) = match (line.find([':', '=']), code.strip_prefix("- ")) {
        (Some(at), _) => (at + 1, slice(line, at + 1, line.len())),
        (None, Some(item)) => (line.len() - item.len(), item),
        // a single word can be an old value too
        (None, None) if !code.trim().contains(' ') && !is_like_key(code.trim()) => (line.len() - code.len(), code),
        (None, None) => return line.to_string(),
    };
    if rest.trim().is_empty() {
        return line.to_string();
    }
    let blank = if rest.starts_with([' ', '\t']) { " " } else { "" };
    format!("{}{blank}...", slice(line, 0, from))
}

/// True for `"name": web`, and false for an item such as `"web",`.
fn has_key_in_quotes(code: &str) -> bool {
    let quote = code.chars().next();
    let mut is_escaped = false;
    let end = code.char_indices().skip(1).find(|(_, letter)| {
        let is_end = Some(*letter) == quote && !is_escaped;
        is_escaped = *letter == '\\' && !is_escaped;
        is_end
    });
    let behind = end.map_or("", |(at, _)| slice(code, at + 1, code.len()));
    behind.trim_start().starts_with([':', '='])
}

/// The same for a message, in quotes and not longer than a few words.
pub fn shown_comment(comment: &str) -> String {
    excerpt(&without_value(comment))
}

/// True for a switched-off line inside of the value of an entry, such as `#    restart: always` below a service.
fn is_off_in(places: &Places, entry: &Entry, comment: &Comment) -> bool {
    let Some(inner) = places.entries(entry.value).first().copied() else {
        return false;
    };
    let column = places.column(inner.start);
    let is_block = places.is_block_collection(entry.value);
    // the items of a list can stand in the column of its key
    let is_list_below = column == places.column(entry.start) && inner.key.is_none();
    is_block
        && Code::of(places, comment).is_some_and(|code| {
            code.has_indent && code.column >= column.max(1)
                || is_list_below && code.is_item && places.column(comment.span.start as usize) == column
        })
}

/// True for a switched-off entry below the last one, although its `#` stands further left.
fn is_off_beside(places: &Places, last: &Entry, column: usize, comment: &Comment) -> bool {
    Code::of(places, comment).is_some_and(|code| {
        code.has_indent && code.column >= column
            || last.key.is_none() && code.is_item && places.column(comment.span.start as usize) == column
    })
}

/// True if there is a blank line between the start of a line and a place on another line. It can also be the end of a text
/// behind `|+`.
fn has_blank_line(text: &str, mut at: usize, end: usize) -> bool {
    let above = without_last_break(slice(text, 0, at));
    if at > 0 && is_line_start(text, at) && is_blank_line(text, line_start(text, above.len())) {
        return true;
    }
    while at < end {
        if is_blank_line(text, at) && skip_blanks(text, at) < end {
            return true;
        }
        at = next_line(text, at);
    }
    false
}

/// The first comment of a document can be about all of it.
fn is_top_comment(places: &Places, entries: &[Entry], first: Option<&Between>) -> bool {
    let is_root = |entry: &Entry| places.tree.parent(entry.owner).is_none();
    entries.first().is_some_and(is_root) && first.is_some_and(|first| first.above.is_some() && !first.has_others)
}

pub(crate) fn without_last_break(text: &str) -> &str {
    let text = text.strip_suffix('\n').unwrap_or(text);
    text.strip_suffix('\r').unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change::Edit;
    use crate::expected::Expected;
    use crate::parse;

    /// Each entry with its lines, `|` between two groups, and the comments that stay.
    fn shown(text: &str, path: &str) -> String {
        let tree = parse(text).valid().unwrap();
        let places = Places::new(&tree);
        let owner = tree.find(0, &path.parse().unwrap()).unwrap().value;
        let layout = match Layout::of(&places, owner) {
            Ok(layout) => layout,
            Err(problem) => return problem.to_string(),
        };
        let part = |index| {
            let (start, text) = layout.lines(&places, index);
            (start + without_last_break(text)).replace('\n', "~")
        };
        let groups = layout
            .groups
            .iter()
            .map(|group| group.clone().map(part).collect::<Vec<_>>());
        let groups: Vec<String> = groups.map(|group| group.join(" + ")).collect();
        let fixed = layout.fixed.iter();
        let fixed: String = fixed
            .map(|fixed| format!(" {:?} {}", fixed.why, tree.raw(fixed.comment).replace('\n', "~")))
            .collect();
        groups.join(" | ") + &fixed
    }

    #[test]
    fn an_entry_has_its_comments() {
        for (text, path, expected) in [
            ("b: 1\na: 2\n", "", "b: 1 + a: 2"),
            ("b: 1 # b\n# a\na: 2\n", "", "b: 1 # b + # a~a: 2"),
            ("s:\n  # b\n  b: 1\n  a: 2\nz: 1\n", "s", "  # b~  b: 1 +   a: 2"),
            (
                "b:\n  x: 1\n  # x\n\n  # y\na: 2\n",
                "",
                "b:~  x: 1~  # x~~  # y + a: 2",
            ),
            // below, if a blank line follows
            ("b: 1\n# b\n\na: 2\n", "", "b: 1~# b + a: 2"),
            (
                "b: |\n  x\n\n\na: |+\n  y\n\nc: 1\n",
                "",
                "b: |~  x + a: |+~  y~ + c: 1",
            ),
            ("- b: 1\n  # a\n  a: 2\n", "[0]", "  b: 1 +   # a~  a: 2"),
            ("x: {b: 1, a: [1, 2]}\n", "x", "b: 1 + a: [1, 2]"),
            ("x: [b, , a: 1]\n", "x", "line 1, column 7: "),
        ] {
            if !expected.starts_with("line") {
                assert_eq!(shown(text, path), expected, "{text}");
            }
        }
        let unclear = shown("x: [b, # b\n  a]\n", "x");
        assert!(unclear.contains("a comment in brackets"), "{unclear}");
    }

    #[test]
    fn some_comments_stay_and_divide_the_entries() {
        for (text, path, expected) in [
            // alone
            ("b: 1\n\n# x\n\na: 2\n", "", "b: 1 | a: 2"),
            ("s:\n  b: 1\n# x\n\n  a: 2\n", "s", "  b: 1 |   a: 2"),
            // a heading above several entries
            ("c: 1\n\n# x\nb: 1\na: 2\n", "", "c: 1 | b: 1 + a: 2 Heading # x"),
            ("s:\n\n  # x\n  b: 1\n  a: 2\n", "s", "  b: 1 +   a: 2 Heading # x"),
            // the only entry, or each one has a comment
            ("c: 1\n\n# x\nb: 1\n\na: 2\n", "", "c: 1 + # x~b: 1 + a: 2"),
            ("c: 1\n\n# b\nb: 1\n# a\na: 2\n", "", "c: 1 + # b~b: 1 + # a~a: 2"),
            (
                "c: 1\n\n# x\nb: 1\na: 1\n\n# y\nd: 1\ne: 1\n",
                "",
                "c: 1 | b: 1 + a: 1 | d: 1 + e: 1 Heading # x Heading # y",
            ),
            // at the top and at the end
            ("# x\n# y\nb: 1\n\na: 2\n", "", "b: 1 + a: 2 Top # x~# y"),
            ("# x\n\n# y\nb: 1\n\na: 2\n", "", "# y~b: 1 + a: 2"),
            (
                "s:\n  b: 1\n  a: 2\n  # x: 3\nz: 1\n",
                "s",
                "  b: 1 +   a: 2 End # x: 3",
            ),
            ("---\n# x\nb: 1\na: 2\n...\n", "", "b: 1 + a: 2 Top # x"),
            // nothing goes past a merge key
            (
                "x: &x {}\ns:\n  c: 1\n  <<: *x\n  b: 1\n  a: 1\n",
                "s",
                "  c: 1 |   <<: *x |   b: 1 +   a: 1",
            ),
        ] {
            assert_eq!(shown(text, path), expected, "{text}");
        }
    }

    fn proven(before: &str, after: &str, order: &[usize]) -> Result<()> {
        let tree = parse(before).valid().unwrap();
        let places = Places::new(&tree);
        let mut expected = Expected::like(&places);
        expected.reorder(tree.first_root().unwrap(), order.to_vec());
        let whole = Edit {
            span: Span::new(0, before.len()),
            text: after.into(),
        };
        expected.prove(&places, &[whole]).map(drop)
    }

    #[test]
    fn the_proof_sees_a_line_or_a_comment_at_another_entry() {
        for (before, after, order) in [
            ("b: 1 # b\n# a\na: 2\n", "# a\na: 2\nb: 1 # b\n", [1, 0]),
            ("b: 1\n\na: 2\n", "a: 2\n\nb: 1\n", [1, 0]),
            ("b: 1\n# b\n\na: 2\n", "a: 2\n\nb: 1\n# b\n", [1, 0]),
            ("b: 1\na: 2", "a: 2\nb: 1", [1, 0]),
            ("{b: 1, a: 2}\n", "{a: 2, b: 1}\n", [1, 0]),
        ] {
            proven(before, after, &order).unwrap();
        }
        let two = "b: 1 # b\n# a\na: 2\n";
        for (before, after, order, code) in [
            // the comments change their entry
            (two, "# a\nb: 1\na: 2 # b\n", [0, 1], "other-lines"),
            (two, "a: 2\n# a\nb: 1 # b\n", [1, 0], "other-lines"),
            (two, "a: 2 # b\n# a\nb: 1\n", [1, 0], "other-lines"),
            ("b: 1\n# a\na: 2\n", "a: 2\nb: 1\n# a\n", [1, 0], "other-lines"),
            // another order than the one that was asked for
            (two, "# a\na: 2\nb: 1 # b\n", [0, 1], "other-data"),
            // other characters with the same meaning
            ("b: 1\na: 2\n", "a: 2\nb:  1\n", [1, 0], "other-lines"),
            ("b: 1\na: x\n", "a: 'x'\nb: 1\n", [1, 0], "other-lines"),
            ("b: 1\na: 2\n", "a: 2\n\nb: 1\n", [1, 0], "other-lines"),
            ("b: 1\na: 2\n", "a: 2\n", [1, 0], "other-data"),
            // the comment would be a part of the one at the top
            (
                "# x\nb: 1\n# a\na: 2\n",
                "# x\n# a\na: 2\nb: 1\n",
                [1, 0],
                "other-lines",
            ),
            // past a comment that stands alone
            ("b: 1\n\n# x\n\na: 2\n", "a: 2\n\n# x\n\nb: 1\n", [1, 0], "other-lines"),
        ] {
            let problem = proven(before, after, &order).unwrap_err();
            assert_eq!(problem.code, code, "{after}: {problem}");
        }
    }

    #[test]
    fn no_value_of_a_comment_is_shown() {
        for (comment, shown) in [
            ("#  password: hunter2", "#  password: ..."),
            ("# password : hunter2", "# password : ..."),
            ("# password:\thunter2", "# password: ..."),
            ("# PASSWORD=hunter2", "# PASSWORD=..."),
            ("# reg:5000: hunter2", "# reg:..."),
            ("# my password: hunter2", "# my password: ..."),
            ("# - hunter2", "# - ..."),
            ("# web:", "# web:"),
            ("# --- the data ---", "# --- the data ---"),
            ("/* \"hunter2\", */", "/* ..."),
            ("// 'hunter2',", "// ..."),
            ("# \"hunter:2\",", "# ..."),
            ("// \"password\": \"hunter2\"", "// \"password\": ..."),
            ("// see \"a\"", "// see \"a\""),
        ] {
            assert_eq!(without_value(comment), shown);
        }
    }
}
