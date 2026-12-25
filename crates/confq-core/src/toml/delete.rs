//! Deletes many places of a text in TOML or HCL at once. Each one sees the text as if the ones before it were gone already.

use super::data::Data;
use super::edit::{Round, Table, change, comma_behind_from, compare, root, start_behind_dots, start_with_comments};
use super::packages::{Features, package_in};
use super::{Dialect, Origin, Statement};
use crate::change::{Action, Change, Edit, apply};
use crate::editor::Done;
use crate::find::plural;
use crate::lines::{
    blanks_before, is_first_on_line, is_line_start, line_end, line_start_of_text, next_line, slice, text_start,
};
use crate::path::{Path, Step};
use crate::problem::{Note, Problem, Result};
use crate::proof::mistake;
use crate::text::Span;
use crate::tree::{Comment, Kind, NodeId, Tree};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

const BLANKS: [char; 4] = [' ', '\t', '\r', '\n'];

/// Deletes these places in their order, up to the first one that needs the new text. The whole text is proven only then.
/// A problem comes with the number of its place. `None` if fewer places have to be tried.
pub(crate) fn delete(
    dialect: Dialect,
    text: &str,
    places: &[(usize, &Path)],
) -> std::result::Result<Option<Round>, (usize, Problem)> {
    let first = places.first().map_or(0, |(number, _)| *number);
    let at_first = |problem| (first, problem);
    let tree = dialect.parse(text).valid().map_err(at_first)?;
    let mut left = Left::new(&tree).map_err(at_first)?;
    let mut done: Vec<(usize, Change, Vec<Note>)> = Vec::new();
    for (number, path) in places {
        match left.delete(path) {
            Ok(notes) => done.push((*number, change(path, Action::Delete), notes)),
            // the text without the others decides
            Err(_) if !done.is_empty() => break,
            Err(problem) => return Err((*number, problem)),
        }
    }
    left.finish_blocks();
    let edits = left.cuts.edits();
    let proven = apply(text, &edits).and_then(|text| {
        let checked = compare(&tree, &edits, &left.expected, &text)?;
        Ok((text, checked))
    });
    let (text, checked) = match proven {
        Ok(proven) => proven,
        Err(_) if done.len() > 1 => return Ok(None),
        Err(problem) => return Err(at_first(why_not(&tree, places.first().map(|(_, path)| *path), problem))),
    };
    let is_left = |id| !left.cuts.has(tree.node(id).span.start as usize);
    if tree.is_toml()
        && let Some(features) = Features::new(&tree, &text, is_left)
    {
        // another table can have the same package, also one that goes after it
        let mut others = HashSet::new();
        for (_, change, notes) in done.iter_mut().rev() {
            let Some(name) = package_in(&change.path) else { continue };
            if others.insert(name.to_string()) {
                notes.extend(features.note(name));
            }
        }
    }
    Ok(Some(Round {
        text,
        checked,
        edits,
        rest: places.iter().skip(done.len()).map(|(number, _)| *number).collect(),
        done,
    }))
}

/// Deletes one place as a step of a larger change.
pub(super) fn delete_one(dialect: Dialect, text: &str, path: &Path) -> Result<Done> {
    let round = delete(dialect, text, &[(0, path)]).map_err(|(_, problem)| problem)?;
    let round = round.ok_or_else(|| Problem::new("other-data", "nothing was deleted", mistake()))?;
    let (changes, notes): (_, Vec<_>) = round.done.into_iter().map(|(_, change, notes)| (change, notes)).unzip();
    Ok(Done {
        text: round.text,
        checked: round.checked,
        changes,
        notes: notes.concat(),
    })
}

fn why_not(tree: &Tree, path: Option<&Path>, problem: Problem) -> Problem {
    let Some((path, found)) = path.and_then(|path| Some((path, tree.find(0, path).ok()?))) else {
        return problem;
    };
    let around = std::iter::successors(Some(found.value), |id| tree.parent(*id));
    let mut origins = around.filter_map(|id| tree.origin(id));
    // { a.b = 1, x = 2, a.c = 3 }
    if origins.any(|origin| origin == Origin::Dotted) && origins.any(|origin| origin == Origin::Inline) {
        let message = format!("{path} is in brackets where the keys of one table stand apart");
        return Problem::new("no-place", message, "delete it by hand").at(tree.place_of(found.value));
    }
    problem
}

/// The parts of a text that are gone. They never touch each other.
struct Cuts<'text> {
    text: &'text str,
    /// The end of each part by its start.
    spans: BTreeMap<usize, usize>,
}

impl Cuts<'_> {
    fn add(&mut self, mut start: usize, mut end: usize) {
        while let Some((first, last)) = self
            .spans
            .range(..=end)
            .next_back()
            .map(|(first, last)| (*first, *last))
        {
            if last < start {
                break;
            }
            self.spans.remove(&first);
            (start, end) = (start.min(first), end.max(last));
        }
        if start < end {
            self.spans.insert(start, end);
        }
    }

    fn edits(&self) -> Vec<Edit> {
        let edit = |(start, end): (&usize, &usize)| Edit {
            span: Span::new(*start, *end),
            text: String::new(),
        };
        self.spans.iter().map(edit).collect()
    }

    /// The same position, or the end of the part that is gone there.
    fn from(&self, at: usize) -> usize {
        let before = self.spans.range(..=at).next_back();
        before.map_or(at, |(_, end)| at.max(*end))
    }

    fn has(&self, at: usize) -> bool {
        self.from(at) > at
    }

    /// The start of the next part that is gone.
    fn next(&self, at: usize) -> usize {
        let next = self.spans.range(at..).next();
        next.map_or(self.text.len(), |(start, _)| *start)
    }

    /// The first position from here with another character than these.
    fn skip(&self, mut at: usize, blanks: &[char]) -> usize {
        loop {
            at = self.from(at);
            let end = self.next(at);
            let rest = slice(self.text, at, end).trim_start_matches(blanks);
            at = end - rest.len();
            if at < end || end == self.text.len() {
                return at;
            }
        }
    }

    /// The end of the last character before this position that is none of these.
    fn skip_back(&self, mut at: usize, blanks: &[char]) -> usize {
        loop {
            let last = self.spans.range(..at).next_back();
            let start = last.map_or(0, |(_, end)| *end);
            at = start + slice(self.text, start, at).trim_end_matches(blanks).len();
            match last {
                Some((start_of_cut, _)) if at == start => at = *start_of_cut,
                _ => return at,
            }
        }
    }
}

/// The entries of a map or the items of a list.
struct Entries {
    /// Empty for a list.
    keys: Vec<NodeId>,
    values: Vec<NodeId>,
    numbers: HashMap<NodeId, usize>,
    left: BTreeSet<usize>,
    /// The first one that is gone.
    first_gone: usize,
}

impl Entries {
    fn of(tree: &Tree, around: NodeId) -> Entries {
        let (keys, values): (Vec<_>, Vec<_>) = match tree.node(around).kind {
            Kind::Map => tree.entries(around).unzip(),
            _ => (Vec::new(), tree.children(around).collect()),
        };
        Entries {
            numbers: values.iter().enumerate().map(|(number, id)| (*id, number)).collect(),
            left: (0..values.len()).collect(),
            first_gone: values.len(),
            keys,
            values,
        }
    }
}

/// The headers and lines that make up a value.
#[derive(Clone, Copy)]
enum Part<'tree> {
    /// The number of a table with its header.
    Table(usize),
    Line(&'tree Statement),
}

/// What is left of a text.
struct Left<'tree, 'text> {
    tree: &'tree Tree<'text>,
    tables: Vec<Table<'tree, 'text>>,
    /// Empty for what is only a part of a line.
    parts: HashMap<NodeId, Vec<Part<'tree>>>,
    entries: HashMap<NodeId, Entries>,
    cuts: Cuts<'text>,
    expected: Data,
}

impl<'tree, 'text> Left<'tree, 'text> {
    fn new(tree: &'tree Tree<'text>) -> Result<Left<'tree, 'text>> {
        let tables = if tree.is_hcl() { Vec::new() } else { Table::all(tree) };
        let mut parts: HashMap<NodeId, Vec<Part>> = HashMap::new();
        let around = |id| std::iter::successors(Some(id), |id| tree.parent(*id));
        for (number, table) in tables.iter().enumerate() {
            let own = table.header.map(|header| header.node);
            for id in own.into_iter().flat_map(around) {
                parts.entry(id).or_default().push(Part::Table(number));
            }
            for line in table.entries {
                for id in around(line.node).take_while(|id| Some(*id) != own) {
                    parts.entry(id).or_default().push(Part::Line(line));
                }
            }
        }
        // the reader of HCL knows a block after everything in it
        let mut lines: Vec<&Statement> = tree.statements().iter().filter(|_| tree.is_hcl()).collect();
        lines.sort_by_key(|line| (line.span.start, Reverse(line.span.end)));
        let mut blocks: Vec<&Statement> = Vec::new();
        for line in lines {
            blocks.retain(|block| block.span.contains(line.span));
            let own = blocks.last().map(|block| block.node);
            for id in around(line.node).take_while(|id| Some(*id) != own) {
                parts.entry(id).or_default().push(Part::Line(line));
            }
            blocks.extend(line.is_header.then_some(line));
        }
        Ok(Left {
            tree,
            tables,
            parts,
            entries: HashMap::new(),
            cuts: Cuts {
                text: tree.text(),
                spans: BTreeMap::new(),
            },
            expected: Data::of(tree, root(tree)?),
        })
    }

    fn entries(&mut self, around: NodeId) -> &mut Entries {
        let tree = self.tree;
        self.entries.entry(around).or_insert_with(|| Entries::of(tree, around))
    }

    /// True if the path still leads to this value without the ones that are gone.
    fn has_same_path(&self, value: NodeId) -> bool {
        let steps = std::iter::successors(Some(value), |id| self.tree.parent(*id));
        let mut steps = steps.filter_map(|id| Some((id, self.entries.get(&self.tree.parent(id)?)?)));
        steps.all(|(id, entries)| {
            let is_list = entries.keys.is_empty();
            entries
                .numbers
                .get(&id)
                .is_some_and(|number| entries.left.contains(number) && !(is_list && entries.first_gone < *number))
        })
    }

    /// The path in the text that is left. Only the last block of its name is still an item of a list here.
    fn path_now(&mut self, value: NodeId) -> Path {
        let (mut steps, mut here) = (Vec::new(), value);
        while let Some(around) = self.tree.parent(here) {
            let tree = self.tree;
            let entries = self.entries(around);
            let number = entries.numbers.get(&here).copied().unwrap_or_default();
            steps.push(match entries.keys.get(number) {
                Some(key) => Step::Key(tree.key_name(*key).unwrap_or_default().into_owned()),
                None if number > entries.first_gone => Step::Index(entries.left.range(..number).count()),
                None => Step::Index(number),
            });
            here = around;
        }
        steps.into_iter().rev().collect()
    }

    /// A single block is no list in HCL. The inner ones come first, because then the paths of the others stay.
    fn finish_blocks(&mut self) {
        let tree = self.tree;
        let is_single = |(id, entries): &(&NodeId, &Entries)| {
            let has_lost = entries.left.len() < entries.values.len();
            has_lost && entries.left.len() == 1 && tree.is_list_of_blocks(**id)
        };
        let lists: Vec<NodeId> = self.entries.iter().filter(is_single).map(|(id, _)| *id).collect();
        let lists = lists.into_iter().filter(|id| self.is_left(*id));
        let lists: Vec<NodeId> = lists.collect();
        let mut paths: Vec<Path> = lists.into_iter().map(|id| self.path_now(id)).collect();
        paths.sort_by_key(|path| Reverse(path.steps().len()));
        for path in paths {
            self.expected.one_block(&path);
        }
    }

    fn is_left(&self, value: NodeId) -> bool {
        let steps = std::iter::successors(Some(value), |id| self.tree.parent(*id));
        let mut steps = steps.filter_map(|id| Some((id, self.entries.get(&self.tree.parent(id)?)?)));
        steps.all(|(id, entries)| {
            entries
                .numbers
                .get(&id)
                .is_some_and(|number| entries.left.contains(number))
        })
    }

    /// Changes nothing if there is a problem.
    fn delete(&mut self, path: &Path) -> Result<Vec<Note>> {
        if path.is_empty() {
            return Err(Problem::new(
                "whole-document",
                "the whole file cannot be deleted here",
                "delete the file",
            ));
        }
        let tree = self.tree;
        let asked = tree.find(0, path)?.value;
        let nothing = || Problem::new("no-such-key", format!("there is nothing at {path}"), "");
        if !self.has_same_path(asked) {
            return Err(nothing());
        }
        // a table that has nothing left and no line of its own is gone in TOML
        let (mut target, mut is_told) = (asked, false);
        while let Some(around) = tree.parent(target) {
            let origin = tree.origin(around);
            let has_no_line = matches!(origin, Some(Origin::Implied | Origin::Tables | Origin::Dotted));
            if !has_no_line || self.entries(around).left.len() > 1 {
                break;
            }
            // the name tool in [tool.black] has no line of its own that somebody could miss
            is_told |= !tree.is_hcl() && origin != Some(Origin::Implied);
            target = around;
        }
        let gone = self.path_now(target);
        if !self.expected.delete(&gone) {
            return Err(nothing());
        }
        let is_left = |part: &Part| !self.cuts.has(self.start_of(part));
        let parts = self.parts.get(&target).into_iter().flatten().copied();
        let parts: Vec<Part> = parts.filter(is_left).collect();
        let mut notes = Vec::new();
        if is_told {
            let message =
                format!("{gone} has nothing left, so it is gone too, because TOML writes no empty table there");
            notes.push(Note::new(message));
        }
        notes.extend(self.note_below(&gone, &parts));
        if parts.is_empty() {
            let (start, end) = self.in_brackets(asked, target);
            self.cuts.add(start, end);
        } else {
            for (start, end) in self.lines_of(&parts) {
                let has_whole_lines = !tree.is_hcl() || slice(self.cuts.text, 0, end).ends_with('\n');
                let (start, end) = if has_whole_lines {
                    self.without_gaps(start, end)
                } else {
                    (start, end)
                };
                self.cuts.add(start, end);
            }
        }
        if let Some(around) = tree.parent(target) {
            let entries = self.entries(around);
            if let Some(number) = entries.numbers.get(&target) {
                entries.left.remove(number);
                entries.first_gone = entries.first_gone.min(*number);
            }
        }
        Ok(notes)
    }

    fn start_of(&self, part: &Part) -> usize {
        let line = match part {
            Part::Table(number) => self.tables.get(*number).and_then(|table| table.header),
            Part::Line(line) => Some(*line),
        };
        line.map_or(0, |line| line.span.start as usize)
    }

    /// The last line of a table and the end of the comments directly below it.
    fn below(&self, number: usize) -> Option<(usize, usize)> {
        let last = self.tables.get(number)?.last_line()?;
        Some((last, end_with_comments(self.tree, last)))
    }

    /// The comments directly above a line go with it, but not the ones at the start of what is left.
    fn start_with_comments(&self, span: Span) -> usize {
        let text = self.cuts.text;
        let first = start_with_comments(self.tree, span);
        if self.cuts.from(text_start(text)) == first {
            line_start_of_text(text, span.start as usize)
        } else {
            first
        }
    }

    /// The lines of these parts with their comments. Parts with only blank lines between them are one.
    fn lines_of(&self, parts: &[Part]) -> Vec<(usize, usize)> {
        let mut joined: Vec<(usize, usize)> = Vec::new();
        let text = self.cuts.text;
        for part in parts {
            let (start, end) = match part {
                Part::Table(number) => {
                    let header = self.tables.get(*number).and_then(|table| table.header);
                    let start = header.map(|header| self.start_with_comments(header.span));
                    match start.zip(self.below(*number)) {
                        Some((start, (_, end))) => (start, end),
                        None => continue,
                    }
                }
                // the only entry of a block can be on its line
                Part::Line(line) if self.tree.is_hcl() && !self.has_own_line(line) => {
                    let start = blanks_before(text, line.span.start as usize);
                    joined.push((start, line.span.end as usize));
                    continue;
                }
                Part::Line(line) => (
                    self.start_with_comments(line.span),
                    next_line(text, line.span.end as usize),
                ),
            };
            match joined.last_mut() {
                Some(last) if last.1 <= start && self.cuts.skip(last.1, &BLANKS) >= start => last.1 = end,
                _ => joined.push((start, end)),
            }
        }
        joined
    }

    fn has_own_line(&self, line: &Statement) -> bool {
        let (text, end) = (self.cuts.text, line.span.end as usize);
        is_first_on_line(text, line.span.start as usize) && !slice(text, end, line_end(text, end)).contains('}')
    }

    /// Such a comment can also be a switched-off key, or be about something else.
    fn note_below(&self, path: &Path, parts: &[Part]) -> Option<Note> {
        let below = parts.iter().filter_map(|part| match part {
            Part::Table(number) => self.below(*number),
            Part::Line(_) => None,
        });
        let mut comments = below.flat_map(|(start, end)| comments_in(self.tree, start, end));
        let first = comments.next()?;
        let more = match comments.count() {
            0 => String::new(),
            count => format!(" and {}", plural(count, "more line")),
        };
        let shown = self.tree.raw(first.span).trim_end();
        let note = Note::new(format!("the comment below {path} goes with it: {shown}{more}"));
        Some(note.at(self.tree.place(first.span.start)))
    }

    /// The same without the empty lines that would be directly behind a `{` or in front of a `}` in HCL.
    fn without_gaps(&self, start: usize, end: usize) -> (usize, usize) {
        let (mut start, mut end) = self.without_double_gap(start, end);
        if self.tree.is_hcl() {
            let text = self.cuts.text;
            let above = self.cuts.skip_back(start, &BLANKS);
            let next = self.cuts.skip(end, &BLANKS);
            if slice(text, 0, above).ends_with('{') {
                end = end.max(line_start_of_text(text, next));
            }
            if slice(text, next, text.len()).starts_with('}') {
                start = start.min(next_line(text, above));
            }
        }
        (start, end)
    }

    /// Leaves one gap of empty lines where there would be two.
    fn without_double_gap(&self, start: usize, end: usize) -> (usize, usize) {
        let (text, cuts) = (self.cuts.text, &self.cuts);
        let above = cuts.skip_back(start, &BLANKS);
        let is_first = above <= text_start(text);
        if !is_first && cuts.from(next_line(text, above)) >= start {
            return (start, end);
        }
        let next = cuts.skip(end, &BLANKS);
        if next < text.len() {
            return (start, line_start_of_text(text, next).max(end));
        }
        // nothing follows, so the gap above goes
        let start = if is_first {
            text_start(text)
        } else {
            next_line(text, above)
        };
        (start, text.len())
    }

    /// The key or the item with everything in front of its dots.
    fn start_of_keys(&mut self, value: NodeId) -> usize {
        let start = self.tree.node(value).span.start;
        let key = self.tree.parent(value).and_then(|around| {
            let entries = self.entries(around);
            let number = *entries.numbers.get(&value)?;
            entries.keys.get(number).copied()
        });
        let start = start_behind_dots(self.tree, key.map_or(start, |key| self.tree.node(key).span.start));
        // the first one of { a.b = 1, a.c = 2 } can be gone
        if self.cuts.has(start) {
            self.cuts.skip(start, &BLANKS)
        } else {
            start
        }
    }

    /// The end of a value in brackets, also of one with longer keys.
    fn last_end(&mut self, value: NodeId) -> usize {
        let mut last = value;
        while self.tree.origin(last) == Some(Origin::Dotted) {
            let entries = self.entries(last);
            let child = entries.left.last().and_then(|number| entries.values.get(*number));
            let Some(child) = child else { break };
            last = *child;
        }
        self.tree.node(last).span.end as usize
    }

    fn has_comment(&self, mut start: usize, end: usize) -> bool {
        loop {
            start = self.cuts.from(start);
            match comments_in(self.tree, start, end).first() {
                None => return false,
                Some(comment) if self.cuts.has(comment.span.start as usize) => start = comment.span.end as usize,
                Some(_) => return true,
            }
        }
    }

    /// An item or a key inside of brackets, with its comma.
    fn in_brackets(&mut self, asked: NodeId, target: NodeId) -> (usize, usize) {
        let (tree, text) = (self.tree, self.cuts.text);
        let (start, end) = (self.start_of_keys(asked), self.last_end(asked));
        let comma = comma_behind_from(tree, end, |at| self.cuts.from(at)).unwrap_or(end);
        let first = self.cuts.skip_back(start, &[' ', '\t']);
        let behind = self.cuts.skip(comma, &[' ', '\t']);
        let is_first = is_line_start(text, first) || first == text_start(text);
        if is_first
            && slice(text, behind, text.len())
                .chars()
                .next()
                .is_none_or(|next| "\r\n#".contains(next))
        {
            return (
                self.start_with_comments(Span::new(start, end)),
                next_line(text, line_end(text, behind)),
            );
        }
        let Some(around) = tree.parent(target) else {
            return (start, comma);
        };
        let entries = self.entries(around);
        let number = entries.numbers.get(&target).copied().unwrap_or_default();
        let value = |number: Option<&usize>| number.and_then(|number| entries.values.get(*number)).copied();
        let next = value(entries.left.range(number + 1..).next());
        let before = value(entries.left.range(..number).next_back());
        if let Some(next) = next {
            let next = self.start_of_keys(next);
            return if self.has_comment(end, next) {
                (start, comma)
            } else {
                (start, next)
            };
        }
        if let Some(before) = before {
            let before = self.last_end(before);
            return if self.has_comment(before, start) {
                (start, comma)
            } else {
                (before, end)
            };
        }
        let span = tree.node(around).span;
        let (first, last) = (span.start as usize + 1, span.end as usize - 1);
        if self.has_comment(first, last) {
            (start.max(first), comma)
        } else {
            (first, last)
        }
    }
}

/// Takes the comments directly below a table, but not the ones of the next header.
fn end_with_comments(tree: &Tree, line_end: usize) -> usize {
    let text = tree.text();
    let mut end = next_line(text, line_end);
    let comments = tree.all_comments();
    let first = comments.partition_point(|comment| (comment.span.start as usize) < end);
    for comment in comments.iter().skip(first) {
        if !comment.has_own_line || line_start_of_text(text, comment.span.start as usize) != end {
            break;
        }
        end = next_line(text, comment.span.end as usize);
    }
    let lines = tree.statements();
    let next = lines.partition_point(|next| (next.span.start as usize) < end);
    let next = lines.iter().skip(next).find(|next| next.is_header);
    let belongs_to_next = next.is_some_and(|next| start_with_comments(tree, next.span) < end);
    if belongs_to_next {
        next_line(text, line_end)
    } else {
        end
    }
}

fn comments_in<'tree>(tree: &'tree Tree, start: usize, end: usize) -> &'tree [Comment] {
    super::edit::comments_in(tree, Span::new(start, end.max(start)))
}
