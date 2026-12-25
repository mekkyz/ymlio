//! Sorts the keys of a table or the items of a list. Each one moves with its lines and its comments.

use super::data::Data;
use super::edit::{Plan, change, comma_behind, prove, root, start_with_comments};
use super::rename::keys_of;
use super::{Origin, Statement, parse_toml};
use crate::change::{Action, Edit};
use crate::editor::Done;
use crate::entries::Places;
use crate::layout::{shown_comment, without_last_break};
use crate::lines::{blank_lines_between, first_break, is_blank_line, is_first_on_line, line_start_of_text};
use crate::lines::{next_line, skip_blanks, slice};
use crate::path::Path;
use crate::problem::{Note, Problem, Result};
use crate::proof::mistake;
use crate::sort::{Rank, SortOptions, check_kind, ranks_of_items};
use crate::suggest::path_of;
use crate::text::{Span, excerpt};
use crate::tree::{Kind, NodeId, Tree};
use std::cmp::Ordering;
use std::ops::Range;

pub(crate) fn sort(text: &str, path: &Path, options: &SortOptions) -> Result<Done> {
    let tree = parse_toml(text).valid()?;
    let places = Places::new(&tree);
    let owner = tree.find(0, path)?.value;
    check_kind(&places, owner, path, options)?;
    if tree.origin(owner) == Some(Origin::Tables) {
        let reason = "is a list of tables with a header, and whole tables stay where they are";
        let message = format!("{} {reason}", path.name());
        return Err(Problem::new("wrong-sort", message, "").at(tree.place_of(owner)));
    }
    let entries = if tree.node(owner).kind == Kind::List {
        let ranks = ranks_of_items(&places, owner, path, options)?;
        let spans = tree.children(owner).map(|item| tree.node(item).span);
        let entry = |(rank, span)| Entry::new(&tree, rank, span);
        ranks.into_iter().zip(spans).map(entry).collect()
    } else {
        entries_of(&tree, owner)
    };
    let mut table = Table {
        tree: &tree,
        owner,
        path,
        has_lines: entries.iter().all(|entry| entry.has_own_line(text)),
        entries,
        notes: Vec::new(),
    };
    if let Some((_, first)) = tree.entries(owner).next().filter(|_| table.entries.is_empty()) {
        let first = path_of(&tree, first);
        table.note(format!("whole tables such as [{first}] stay where they are"));
    }
    let groups = table.groups();
    let mut order: Vec<usize> = (0..table.entries.len()).collect();
    for group in &groups {
        let group = order.get_mut(group.clone()).unwrap_or_default();
        group.sort_by(|one, two| table.compare(*one, *two));
    }
    table.note_about_groups(&groups, &order);
    let mut plan = Plan {
        edits: Vec::new(),
        notes: Vec::new(),
        changes: Vec::new(),
        expected: Data::of(&tree, root(&tree)?),
    };
    if !order.is_sorted() {
        plan.expected.reorder(&path_of(&tree, owner), &order);
        plan.edits = table.edits(&groups, &order)?;
        plan.changes.push(change(path, Action::Sort));
    }
    plan.notes = table.notes;
    let done = prove(&tree, plan)?;
    // the proof looks only at the comments around the edits
    let after = parse_toml(&done.text);
    let [old, new] = [&tree, &after].map(|tree| {
        let mut comments: Vec<&str> = tree.comment_texts().collect();
        comments.sort_unstable();
        comments
    });
    if old != new {
        let message = "a comment would be lost or changed";
        return Err(Problem::new("other-comment", message, mistake()));
    }
    Ok(done)
}

/// A line of a table, or an item in brackets.
struct Entry {
    rank: Rank,
    span: Span,
    /// The end with its comma.
    end: usize,
    /// Where its lines start, with the comments directly above it.
    start: usize,
}

impl Entry {
    fn new(tree: &Tree, rank: Rank, span: Span) -> Entry {
        let end = span.end as usize;
        Entry {
            rank,
            span,
            end: comma_behind(tree, end).unwrap_or(end),
            start: start_with_comments(tree, span),
        }
    }

    fn has_own_line(&self, text: &str) -> bool {
        let is_comma_near = !slice(text, self.span.end as usize, self.end).contains(['\n', '\r']);
        let behind = skip_blanks(text, self.end);
        let is_last = slice(text, behind, behind + 1) == "#" || is_blank_line(text, behind);
        is_first_on_line(text, self.span.start as usize) && is_comma_near && is_last
    }
}

/// The lines of one table. `a.b = 1` belongs to `a` too.
fn entries_of(tree: &Tree, map: NodeId) -> Vec<Entry> {
    let lines = tree.statements().iter().filter(|line| !line.is_header);
    let entry = |line: &Statement| {
        let (_, value) = keys_of(tree, line).find(|(_, value)| tree.parent(*value) == Some(map))?;
        let (key, _) = tree.entries(map).find(|(_, other)| *other == value)?;
        Some(Entry::new(tree, Rank::of_key(tree.value(key)), line.span))
    };
    lines.chain(tree.pairs_in_brackets()).filter_map(entry).collect()
}

struct Table<'tree, 'text> {
    tree: &'tree Tree<'text>,
    owner: NodeId,
    path: &'tree Path,
    entries: Vec<Entry>,
    /// False if two of them share a line, such as in `[1, 2]`.
    has_lines: bool,
    notes: Vec<Note>,
}

impl Table<'_, '_> {
    fn compare(&self, one: usize, two: usize) -> Ordering {
        match (self.entries.get(one), self.entries.get(two)) {
            (Some(one), Some(two)) => one.rank.compare(&two.rank),
            _ => Ordering::Equal,
        }
    }

    /// The start of the first line behind an entry.
    fn next_line(&self, entry: &Entry) -> usize {
        next_line(self.tree.text(), entry.end)
    }

    /// Entries without a blank line or anything else between them.
    fn groups(&self) -> Vec<Range<usize>> {
        let is_border = |pair: &[Entry]| {
            let [above, below] = pair else { return false };
            if self.has_lines {
                return self.next_line(above) < below.start;
            }
            blank_lines_between(slice(self.tree.text(), above.end, below.span.start as usize)) > 0
        };
        let borders = self.entries.windows(2).enumerate();
        let borders = borders.filter(|(_, pair)| is_border(pair)).map(|(index, _)| index + 1);
        let mut start = 0;
        let ends = borders.chain([self.entries.len()]);
        ends.map(|end| std::mem::replace(&mut start, end)..end).collect()
    }

    fn note_about_groups(&mut self, groups: &[Range<usize>], order: &[usize]) {
        if order.is_sorted_by(|one, two| self.compare(*one, *two).is_le()) {
            return;
        }
        let message = format!(
            "{} has {} parts with a blank line or other lines between them, and each part is sorted on its own",
            self.path.name(),
            groups.len()
        );
        self.note(message);
    }

    fn note(&mut self, message: String) {
        self.notes.push(Note::new(message).at(self.tree.place_of(self.owner)));
    }

    /// The value of an item can be a password.
    fn name(&self, index: usize) -> String {
        match self.entries.get(index) {
            Some(entry) if self.tree.node(self.owner).kind == Kind::List => {
                format!("the item on line {}", self.tree.line(entry.span.start))
            }
            Some(entry) => excerpt(&entry.rank.text),
            None => String::new(),
        }
    }

    fn cannot(&self, reason: &str, hint: &str, at: u32) -> Problem {
        let message = format!("{} cannot be sorted: {reason}", self.path.name());
        Problem::new("wrong-sort", message, hint).at(self.tree.place(at))
    }

    fn edits(&mut self, groups: &[Range<usize>], order: &[usize]) -> Result<Vec<Edit>> {
        if self.has_lines {
            self.keep_headings(groups, order)?;
            return Ok(groups.iter().filter_map(|group| self.lines(group, order)).collect());
        }
        let area = self.tree.node(self.owner).span;
        let is_loose = |span: Span| area.contains(span) && !self.entries.iter().any(|entry| entry.span.contains(span));
        if let Some(comment) = self.tree.all_comments().iter().find(|comment| is_loose(comment.span)) {
            let reason = "it has a comment, and some items share a line";
            let hint = "write each item on a line of its own first";
            return Err(self.cannot(reason, hint, comment.span.start));
        }
        let moved = self.entries.iter().zip(order).filter_map(|(entry, from)| {
            let text = self.tree.raw(self.entries.get(*from)?.span).to_string();
            Some(Edit { span: entry.span, text })
        });
        Ok(moved.collect())
    }

    /// A comment above or below a whole group stays there, by the same rules as in YAML.
    fn keep_headings(&mut self, groups: &[Range<usize>], order: &[usize]) -> Result<()> {
        let text = self.tree.text();
        let line = |entry: &Entry| line_start_of_text(text, entry.span.start as usize);
        let is_named = |entry: &Entry| entry.start < line(entry);
        let mut has_heading = false;
        let mut notes = Vec::new();
        for group in groups.iter().rev() {
            let Some([first, rest @ ..]) = self.entries.get(group.clone()) else {
                continue;
            };
            let below = self.comment_below(rest.last().unwrap_or(first));
            notes.extend(below.and_then(|below| self.stays(below, ("at the end", "below"), group.end - 1, order)));
            let above = line_start_of_text(text, without_last_break(slice(text, 0, first.start)).len());
            let is_border = is_blank_line(text, above) || group.start == 0 && has_heading;
            let now = order.get(group.start).copied().unwrap_or_default();
            if !is_named(first) && self.comment_at(above).is_some() && now != group.start {
                if self.entries.get(now).is_some_and(is_named) {
                    let name = self.name(now);
                    let reason = format!("the comment above {name} would touch the one at the top of the file");
                    let hint = "add a blank line below the comment at the top first";
                    return Err(self.cannot(&reason, hint, first.span.start));
                }
                let message = "the comment at the top stays, because it can be about the whole file";
                notes.push(Note::new(message));
            } else if is_named(first) && is_border && !rest.is_empty() && !rest.iter().any(is_named) {
                has_heading = true;
                let heading = self.comment_at(first.start);
                notes.extend(heading.and_then(|own| self.stays(own, ("as a heading", "above"), group.start, order)));
                let start = line(first);
                if let Some(first) = self.entries.get_mut(group.start) {
                    first.start = start;
                }
            }
        }
        self.notes.extend(notes.into_iter().rev());
        Ok(())
    }

    /// Only if another entry is next to the comment now.
    fn stays(&self, comment: Span, (how, side): (&str, &str), index: usize, order: &[usize]) -> Option<Note> {
        let now = order.get(index).filter(|now| **now != index)?;
        let (text, before, now) = (shown_comment(self.tree.raw(comment)), self.name(index), self.name(*now));
        let message = format!("{text} stays {how}, it was {side} {before} and is now {side} {now}");
        Some(Note::new(message).at(self.tree.place(comment.start)))
    }

    /// A comment on a line of its own that starts here.
    fn comment_at(&self, line: usize) -> Option<Span> {
        let comments = self.tree.all_comments().iter();
        let mut spans = comments
            .filter(|comment| comment.has_own_line)
            .map(|comment| comment.span);
        spans.find(|span| line_start_of_text(self.tree.text(), span.start as usize) == line)
    }

    /// The one directly below an entry, if it does not belong to what follows.
    fn comment_below(&self, entry: &Entry) -> Option<Span> {
        let line = self.next_line(entry);
        let mut lines = self.tree.statements().iter();
        let next = lines.find(|next| next.span.start as usize >= line);
        let is_free = next.is_none_or(|next| start_with_comments(self.tree, next.span) > line);
        self.comment_at(line).filter(|_| is_free)
    }

    /// The new lines of a group. A comma belongs to its place, because the last item can have none.
    fn lines(&self, group: &Range<usize>, order: &[usize]) -> Option<Edit> {
        let text = self.tree.text();
        let (first, last) = (self.entries.get(group.start)?, self.entries.get(group.end - 1)?);
        let mut lines = String::new();
        for index in group.clone() {
            let has_comma = |entry: &Entry| entry.end > entry.span.end as usize;
            let entry = self.entries.get(*order.get(index)?)?;
            let end = entry.span.end as usize;
            lines += slice(text, entry.start, end);
            lines += match (has_comma(self.entries.get(index)?), has_comma(entry)) {
                (true, true) => slice(text, end, entry.end),
                (true, false) => ",",
                (false, _) => "",
            };
            lines += slice(text, entry.end, self.next_line(entry));
            if !lines.ends_with(['\n', '\r']) {
                lines += first_break(text);
            }
        }
        let span = Span::new(first.start, self.next_line(last));
        if !self.tree.raw(span).ends_with(['\n', '\r']) {
            lines.truncate(without_last_break(&lines).len());
        }
        Some(Edit { span, text: lines })
    }
}
