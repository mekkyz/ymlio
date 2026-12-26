//! Deletes many places of a text in TOML or HCL at once. Each one sees the text as if the ones before it were gone already.

use super::data::Data;
use super::edit::{Plan, Round, Table, Value, change, comma_behind, compare, entries_in_brackets};
use super::edit::{longer_key, prove, root, start_with_comments};
use super::packages::{Features, package_in};
use super::{Dialect, Origin, Statement, hcl};
use crate::change::{Action, Change, Edit, apply};
use crate::editor::Done;
use crate::find::plural;
use crate::lines::{
    blanks_before, is_blank_line, is_first_on_line, is_line_start, line_end, line_start_of_text, next_line,
    skip_blanks, slice, text_start,
};
use crate::path::{Path, Step};
use crate::problem::{Note, Problem, Result};
use crate::proof::mistake;
use crate::text::Span;
use crate::tree::{Comment, Kind, NodeId, Tree};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

const BLANKS: [char; 4] = [' ', '\t', '\r', '\n'];
/// The blanks that stay on a line.
const BESIDE: [char; 2] = [' ', '\t'];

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
    left.finish_brackets();
    let edits = left.cuts.edits();
    let proven = apply(text, &edits).and_then(|text| {
        let checked = compare(&tree, &edits, &left.expected, &text)?;
        Ok((text, checked))
    });
    let (text, checked) = match proven {
        Ok(proven) => proven,
        Err(_) if done.len() > 1 => return Ok(None),
        Err(problem) => return Err(at_first(problem)),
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

/// Deletes several places as one step of a larger change.
pub(super) fn delete_all(dialect: Dialect, text: &str, paths: &[Path]) -> Result<String> {
    let (mut text, mut open, mut most) = (text.to_string(), paths, paths.len());
    while !open.is_empty() {
        let places: Vec<_> = open.iter().take(most).map(|path| (0, path)).collect();
        match delete(dialect, &text, &places).map_err(|(_, problem)| problem)? {
            Some(round) => {
                open = open.get(round.done.len()..).unwrap_or_default();
                text = round.text;
            }
            // the one with the problem is found with half of them
            None => most = (places.len() / 2).max(1),
        }
    }
    Ok(text)
}

/// Writes a table such as `a` in `{ a.b = 1, a.c = 2 }` as `a = value`, in the place of its last part.
pub(super) fn one_key_instead(text: &str, path: &Path, value: Value) -> Result<String> {
    let tree = Dialect::Toml.parse(text).valid()?;
    let table = tree.find(0, path)?.value;
    let entries = entries_in_brackets(&tree, table);
    let nothing = || Problem::new("no-such-key", format!("there is nothing at {path}"), "");
    let ((last, _), others) = entries.split_last().ok_or_else(nothing)?;
    let mut left = Left::new(&tree)?;
    for (_, value) in others {
        left.delete_in_brackets(*value, *value);
    }
    left.finish_brackets();
    let mut edits = left.cuts.edits();
    edits.push(Edit {
        span: *last,
        text: format!("{} = {}", longer_key(&tree, table), value.text),
    });
    edits.sort_by_key(|edit| edit.span);
    left.expected.set(path, value.data);
    let plan = Plan {
        edits,
        notes: Vec::new(),
        changes: Vec::new(),
        expected: left.expected,
    };
    prove(&tree, plan).map(|done| done.text)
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

/// What is between the commas of a map or a list in brackets, in the order of the text.
struct Items {
    entries: Vec<(Span, NodeId)>,
    /// Where each value is. In `{ a.b = 1, x = 2, a.c = 3 }`, `a` is at two places.
    numbers: HashMap<NodeId, Vec<usize>>,
    left: BTreeSet<usize>,
    /// The end of each comma that is left.
    commas: BTreeSet<usize>,
    /// Each value that goes, with the numbers of its parts.
    gone: Vec<(NodeId, Vec<usize>)>,
}

/// A part of a value in brackets that goes, with what is beside it in the text that is left.
struct Gone {
    value: NodeId,
    span: Span,
    /// The number of the entry in front.
    before: Option<usize>,
    next: Option<Span>,
    comma_in_front: Option<usize>,
    comma: Option<usize>,
}

impl Items {
    fn of(tree: &Tree, around: NodeId) -> Items {
        let items = entries_in_brackets(tree, around);
        let mut numbers: HashMap<NodeId, Vec<usize>> = HashMap::new();
        for (number, (_, value)) in items.iter().enumerate() {
            let tables = std::iter::successors(Some(*value), |id| tree.parent(*id));
            for id in tables.take_while(|id| *id != around) {
                numbers.entry(id).or_default().push(number);
            }
        }
        let commas = items
            .iter()
            .filter_map(|(span, _)| comma_behind(tree, span.end as usize));
        Items {
            left: (0..items.len()).collect(),
            commas: commas.collect(),
            gone: Vec::new(),
            entries: items,
            numbers,
        }
    }

    /// If all parts of a table such as `a` in `{ a.b = 1, a.c = 2 }` go, the table goes, whatever was asked for.
    fn as_whole_tables(&self, tree: &Tree, gone: Vec<(NodeId, Vec<usize>)>) -> Vec<(NodeId, Vec<usize>)> {
        let above =
            |id| std::iter::successors(Some(id), |id| tree.parent(*id)).map_while(|id| self.numbers.get_key_value(&id));
        let all: BTreeSet<usize> = gone.iter().flat_map(|(_, parts)| parts).copied().collect();
        let mut counts: HashMap<NodeId, usize> = HashMap::new();
        for (_, value) in all.iter().filter_map(|number| self.entries.get(*number)) {
            for (id, _) in above(*value) {
                *counts.entry(*id).or_default() += 1;
            }
        }
        let mut known = HashSet::new();
        let whole = |(value, parts): (NodeId, Vec<usize>)| {
            let tables = above(value).take_while(|(id, parts)| counts.get(id) == Some(&parts.len()));
            let (id, parts) = tables.last().map_or((value, parts), |(id, parts)| (*id, parts.clone()));
            known.insert(id).then_some((id, parts))
        };
        gone.into_iter().filter_map(whole).collect()
    }

    fn span_of(&self, number: usize) -> Option<Span> {
        self.entries.get(number).map(|(span, _)| *span)
    }

    /// What is between two entries, with them.
    fn span(&self, first: usize, last: usize) -> Option<Span> {
        let (first, last) = self.span_of(first).zip(self.span_of(last))?;
        Some(Span::new(first.start as usize, last.end as usize))
    }

    /// Takes one part of a value out.
    fn take(&mut self, value: NodeId, number: usize) -> Option<Gone> {
        let own = self.span_of(number)?;
        if !self.left.remove(&number) {
            return None;
        }
        let next = self.left.range(number..).next();
        let next = next.and_then(|next| self.span_of(*next));
        let comma_in_front = self.commas.range(..=own.start as usize).next_back().copied();
        let comma = self.commas.range(own.end as usize..).next().copied();
        Some(Gone {
            value,
            span: own,
            before: self.left.range(..number).next_back().copied(),
            next,
            comma_in_front,
            comma: comma.filter(|comma| next.is_none_or(|next| *comma <= next.start as usize)),
        })
    }

    /// True if this value is directly behind its neighbour in the text. False for `y` in `{ a.b = 1, x = 2, a.c = 3, y = 4 }`, because
    /// `a` starts further up.
    fn is_neighbour(&self, tree: &Tree, before: usize, value: NodeId) -> bool {
        let is_together = |id: NodeId| {
            let parts = self.numbers.get(&id).into_iter().flatten();
            let mut parts = parts.filter(|part| self.left.contains(part));
            let first = parts.next();
            first.is_some_and(|first| self.left.range(first..=&before).count() == parts.count() + 1)
        };
        let before = self.entries.get(before).map(|(_, value)| *value);
        let around = std::iter::successors(before, |id| tree.parent(*id));
        around.take_while(|id| Some(*id) != tree.parent(value)).all(is_together)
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
    items: BTreeMap<NodeId, Items>,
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
            items: BTreeMap::new(),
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
            self.delete_in_brackets(asked, target);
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
        let (text, comments) = (self.cuts.text, self.tree.all_comments());
        let first = start_with_comments(self.tree, span);
        let mut line = self.cuts.skip_back(first, &[]);
        while line > text_start(text) {
            let before = comments.partition_point(|comment| (comment.span.start as usize) < line);
            let above = before.checked_sub(1).and_then(|last| comments.get(last));
            let is_above = |comment: &&Comment| {
                let end = comment.span.end as usize;
                comment.has_own_line && is_blank_line(text, end) && next_line(text, end) == line
            };
            let Some(above) = above.filter(is_above) else {
                return first;
            };
            let start = line_start_of_text(text, above.span.start as usize);
            line = self.cuts.skip_back(start, &[]);
        }
        line_start_of_text(text, span.start as usize)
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

    /// Only notes what goes, because the comments beside it depend on the others that go.
    fn delete_in_brackets(&mut self, asked: NodeId, target: NodeId) {
        let tree = self.tree;
        let mut above = std::iter::successors(tree.parent(target), |id| tree.parent(*id));
        let Some(around) = above.find(|id| tree.origin(*id) != Some(Origin::Dotted)) else {
            return;
        };
        let items = self.items.entry(around).or_insert_with(|| Items::of(tree, around));
        let parts = items.numbers.get(&asked).cloned().unwrap_or_default();
        items.gone.push((target, parts));
    }

    fn finish_brackets(&mut self) {
        let tree = self.tree;
        for (around, mut items) in std::mem::take(&mut self.items) {
            // the value around it can be gone too
            if self.cuts.has(tree.node(around).span.start as usize) {
                continue;
            }
            let gone = std::mem::take(&mut items.gone);
            let gone = items.as_whole_tables(tree, gone);
            self.cut_comments(&items, &gone);
            for (value, parts) in &gone {
                for number in parts {
                    let Some(gone) = items.take(*value, *number) else {
                        continue;
                    };
                    self.cut_item(&items, &gone, tree.node(around).span);
                    for comma in [gone.comma_in_front, gone.comma].into_iter().flatten() {
                        if self.cuts.has(comma - 1) {
                            items.commas.remove(&comma);
                        }
                    }
                }
                for beside in parts.windows(2) {
                    if let [one, next] = beside
                        && one + 1 == *next
                        && let Some((one, next)) = items.span_of(*one).zip(items.span_of(*next))
                    {
                        self.cut_empty_lines(one.end as usize, next.start as usize);
                    }
                }
            }
        }
    }

    /// Cuts the lines between two parts of a value if nothing is left there.
    fn cut_empty_lines(&mut self, end: usize, next: usize) {
        let text = self.cuts.text;
        // a line can be long
        if !slice(text, end, next).contains(['\r', '\n']) {
            return;
        }
        let (start, end) = (next_line(text, end), line_start_of_text(text, next));
        if start < end && self.cuts.skip(start, &BLANKS) >= end {
            self.cuts.add(start, end);
        }
    }

    /// Cuts the comments that go with these values. The parts of a value that stand side by side need their lines for themselves, and so
    /// do all its parts with nothing left between them. Values that go without a comment between them are one block.
    fn cut_comments(&mut self, items: &Items, gone: &[(NodeId, Vec<usize>)]) {
        let tree = self.tree;
        let all: BTreeSet<usize> = gone.iter().flat_map(|(_, parts)| parts).copied().collect();
        let has_comment = |one, next| {
            let between = items.span_of(one).zip(items.span_of(next));
            between.is_some_and(|(one, next)| !comments_in(tree, one.end as usize, next.start as usize).is_empty())
        };
        let is_alone = |parts: &[usize]| {
            let ends = parts.first().zip(parts.last());
            let span = ends.and_then(|(first, last)| items.span(*first, *last));
            span.is_some_and(|span| has_own_lines(tree, span))
        };
        let has_nothing_between = |one: &usize, next: &usize| (one + 1..*next).all(|number| all.contains(&number));
        let values = gone.iter().flat_map(|(_, parts)| parts.chunk_by(has_nothing_between));
        let mut values: Vec<&[usize]> = values.collect();
        values.sort_unstable();
        let mut blocks: Vec<([usize; 2], Vec<&[usize]>)> = Vec::new();
        for parts in values {
            let (Some(first), Some(last)) = (parts.first(), parts.last()) else {
                continue;
            };
            match blocks.last_mut() {
                Some(([_, end], block)) if first <= end || *first == *end + 1 && !has_comment(*end, *first) => {
                    *end = *last.max(end);
                    block.push(parts);
                }
                _ => blocks.push(([*first, *last], vec![parts])),
            }
        }
        // an entry that stays behind a block changes nothing for the comments of the ones further up
        let is_alone_as_block = |ends: &[usize; 2]| {
            let [first, last] = *ends;
            let is_first = |first: Span| is_first_on_line(tree.text(), first.start as usize);
            let has_next = last + 1 < items.entries.len();
            is_alone(ends) || has_next && items.span_of(first).is_some_and(is_first)
        };
        let blocks = blocks.into_iter().filter(|(ends, _)| is_alone_as_block(ends));
        let values = blocks.flat_map(|(_, values)| values).filter(|parts| is_alone(parts));
        let together = values.flat_map(|parts| parts.chunk_by(|one, next| one + 1 == *next));
        let parts = together.filter(|parts| is_alone(parts)).flatten();
        for part in parts.filter_map(|part| items.span_of(*part)) {
            self.cut_comments_of(part);
        }
    }

    /// Cuts the comments directly above an entry in brackets and the one at the end of its line.
    fn cut_comments_of(&mut self, entry: Span) {
        let (text, start, end) = (self.cuts.text, entry.start as usize, entry.end as usize);
        if is_first_on_line(text, start) {
            let first = start_with_comments(self.tree, entry);
            self.cuts.add(first, line_start_of_text(text, start));
        }
        for comment in comments_in(self.tree, end, line_end(text, end)) {
            self.cut_with_blanks(comment.span.start as usize, comment.span.end as usize);
        }
    }

    /// Cuts a key or an item with one comma.
    fn cut_item(&mut self, items: &Items, gone: &Gone, around: Span) {
        let (text, next) = (self.cuts.text, gone.next);
        let before = gone.before.and_then(|number| Some((number, items.span_of(number)?)));
        let (start, end) = (gone.span.start as usize, gone.span.end as usize);
        let line = self.cuts.skip_back(start, &BESIDE);
        let beside = self.cuts.skip(end, &BESIDE) + 1;
        let own_end = if gone.comma == Some(beside) { beside } else { end };
        let later_comma = gone.comma.filter(|comma| *comma != own_end);
        let is_last_on_line = self.is_line_end(own_end);
        let is_alone = is_line_start(text, line) && is_last_on_line;
        let is_alone = is_alone && later_comma.is_none_or(|comma| self.is_line_end(comma));
        let is_next_beside = next.is_some() && gone.comma == Some(beside) && !is_last_on_line;
        let has_comma_in_front = gone.comma_in_front == Some(line) && !is_next_beside;
        let next_has_comma = later_comma.is_some_and(|comma| !self.is_line_end(comma));
        let (first, last) = (around.start as usize + 1, around.end as usize - 1);
        match (before, next) {
            _ if has_comma_in_front => {
                let above = self.cuts.skip_back(line - 1, &BESIDE);
                if is_line_start(text, above) {
                    self.cut_with_blanks(line - 1, end);
                } else {
                    self.cuts.add(above, end);
                }
            }
            (None, None) if !is_alone && !self.has_comment(first, last) => self.cuts.add(first, last),
            (Some((number, before)), None)
                if !is_alone
                    && comments_in(self.tree, before.end as usize, start).is_empty()
                    && !self.joins_mark(before, end)
                    && items.is_neighbour(self.tree, number, gone.value) =>
            {
                self.cuts.add(before.end as usize, end);
            }
            // the line of the next one changes in any case
            (_, Some(next)) if next_has_comma && !self.has_comment(end, next.start as usize) => {
                self.cuts.add(start, next.start as usize);
            }
            _ => {
                self.cut_with_blanks(start, end);
                if let Some(comma) = gone.comma {
                    self.cut_with_blanks(comma - 1, comma);
                }
            }
        }
    }

    /// True if the end of a long text of HCL would lose the line break behind it.
    fn joins_mark(&self, before: Span, end: usize) -> bool {
        let rest = slice(self.cuts.text, end, self.cuts.text.len());
        self.tree.is_hcl() && !rest.starts_with(['\r', '\n']) && hcl::ends_with_mark(self.tree.raw(before))
    }

    /// Cuts a part with the blanks behind it, or with its line if nothing else is there.
    fn cut_with_blanks(&mut self, start: usize, end: usize) {
        let text = self.cuts.text;
        let (first, behind) = (self.cuts.skip_back(start, &BESIDE), self.cuts.skip(end, &BESIDE));
        let is_last = slice(text, behind, text.len()).starts_with(['\r', '\n']);
        let (start, end) = match (is_line_start(text, first), is_last) {
            (true, true) => (first, next_line(text, behind)),
            (false, true) => (first, behind),
            _ => (start, behind),
        };
        self.cuts.add(start, end);
    }

    /// True if only comments can follow on the line.
    fn is_line_end(&self, at: usize) -> bool {
        is_line_end(self.tree, at, |at| self.cuts.skip(at, &BESIDE))
    }
}

/// True if only comments follow on the line. HCL has three kinds of them.
fn is_line_end(tree: &Tree, at: usize, skip: impl Fn(usize) -> usize) -> bool {
    let (text, comments) = (tree.text(), tree.all_comments());
    let mut at = skip(at);
    loop {
        let rest = slice(text, at, text.len());
        if rest.is_empty() || rest.starts_with(['\r', '\n']) {
            return true;
        }
        let next = comments.partition_point(|comment| (comment.span.start as usize) < at);
        match comments.get(next).filter(|comment| comment.span.start as usize == at) {
            Some(comment) if tree.raw(comment.span).contains('\n') => return true,
            Some(comment) => at = skip(comment.span.end as usize),
            None => return false,
        }
    }
}

/// True if nothing else is on the lines of an entry in brackets, and nothing behind its comma.
fn has_own_lines(tree: &Tree, entry: Span) -> bool {
    let (text, end) = (tree.text(), entry.end as usize);
    let is_line_end = |at: usize| is_line_end(tree, at, |at| skip_blanks(text, at));
    let comma = comma_behind(tree, end);
    let is_beside = comma == Some(skip_blanks(text, end) + 1);
    is_first_on_line(text, entry.start as usize) && (is_beside || is_line_end(end)) && comma.is_none_or(is_line_end)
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
