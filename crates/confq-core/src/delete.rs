//! Deletes entries.

use crate::change::{Action, Change, Edit};
use crate::editor::{Done, alias_notes, comma_after, read_again};
use crate::entries::{Entry, Places};
use crate::expected::{Checked, Expected, Source};
use crate::find::plural;
use crate::layout::without_value;
use crate::lines::{
    blanks_before, count_breaks, is_blank_line, is_first_on_line, is_line_start, line_end, line_start_of_text, lines,
    next_line, skip_blanks, slice, text_start, without_break,
};
use crate::path::{Path, Position, Step};
use crate::problem::{Advice, Note, Problem, Result};
use crate::proof::mistake;
use crate::put::{edit, no_way};
use crate::rename::shown;
use crate::suggest::path_of;
use crate::template;
use crate::text::{Span, break_length, line_start, listed};
use crate::tree::{Comment, Kind, NodeId, Style, Tree};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Sorts and deduplicates paths so that deleting one does not shift the index of the next.
pub fn delete_order(paths: &[Path]) -> Vec<Path> {
    let mut sorted = paths.to_vec();
    sorted.sort_by_cached_key(|path| Reverse(place(path)));
    sorted.dedup_by_key(|path| place(path));
    sorted
}

/// The same for `[10]` and `/10`, and greater than for `/2`.
fn place(path: &Path) -> Vec<(Option<usize>, String)> {
    let names = path
        .steps()
        .iter()
        .map(|step| match (step.as_key(), step.as_position()) {
            (Some(key), _) => key.to_string(),
            (None, Some(Position::At(index))) => index.to_string(),
            (None, _) => String::new(),
        });
    names.map(|name| (name.parse().ok(), name)).collect()
}

pub(crate) fn delete(places: &Places, document: usize, path: &Path) -> Result<Done> {
    if path.is_empty() {
        let message = "this is the whole document";
        return Err(Problem::new("wrong-path", message, "name a key or an item in it"));
    }
    let found = template::target(places, document, path)?;
    delete_value(places, found.value, path)
}

/// Deletes the entry on a line, also if its map has the same key twice.
pub(crate) fn delete_on_line(places: &Places, line: usize, column: Option<usize>) -> Result<Done> {
    let tree = places.tree;
    let value = tree.value_on_line(line, column)?;
    let path = path_of(tree, value);
    let document = tree.node(value).document as usize;
    match tree.find(document, &path) {
        // both can be right in a template
        Err(problem) if problem.code == "double-key" && !tree.is_template() => {}
        Err(problem) => return Err(problem),
        Ok(_) => return delete(places, document, &path),
    }
    template::check(places, value, &path)?;
    let mut done = delete_value(places, value, &path)?;
    done.notes.extend(note_about_twin(places, value));
    Ok(done)
}

/// Says so if the last one of several equal keys goes, because many programs read only that one.
fn note_about_twin(places: &Places, value: NodeId) -> Option<Note> {
    let (tree, entry) = (places.tree, places.entry_of(value)?);
    let key = entry.key?;
    let last = *tree.twins(entry.owner, key).last()?;
    let (_, other) = tree.entries(entry.owner).find(|(key, _)| *key == last)?;
    if tree.node(last).span.start > tree.node(key).span.start
        || (Source { tree, node: value }).has_same_data(tree, other)
    {
        return None;
    }
    let [place, other] = [key, last].map(|key| tree.place_of(key));
    let other = if other.line == place.line {
        "the other one".to_string()
    } else {
        format!("the one on line {}", other.line)
    };
    let message = format!("until now this value counted for most programs, now {other} does");
    Some(Note::new(message).at(place))
}

fn delete_value(places: &Places, value: NodeId, path: &Path) -> Result<Done> {
    let document = places.tree.node(value).document as usize;
    let Some(entry) = places.entry_of(value) else {
        return Err(Problem::new("wrong-path", "this is not in a map or a list", ""));
    };
    let is_only = places.tree.children(entry.owner).count() <= 1 + usize::from(entry.key.is_some());
    if is_only && let Some((around, _)) = path.split_last() {
        template::check(places, entry.owner, &around)?;
    }
    let own = comments_of(places, &places.entries(entry.owner), entry.index, false);
    let top = comments_at_top_of_json(places, &entry, own);
    let own = own.get(top..).unwrap_or_default();
    let mut taken_in: &[Comment] = &[];
    let removed = remove(places, &entry, own).or_else(|problem| {
        taken_in = comments_of_text_above(places, &entry, own);
        let all = with_next(places, own, taken_in);
        let again = all
            .filter(|_| problem.hint == mistake())
            .map(|all| remove(places, &entry, all));
        again.and_then(Result::ok).ok_or(problem)
    });
    let (text, checked) = removed.map_err(|problem| problem.during(format!("{path} cannot be deleted")))?;
    let changes = vec![Change {
        document,
        path: path.clone(),
        action: Action::Delete,
    }];
    let key = entry.key.map(|key| places.tree.value(key));
    let mut notes = alias_notes(places, entry.owner, key.as_deref());
    if top > 0 || end_of_top_comment(places, &entry).is_some() {
        notes.push(note_top());
    }
    notes.extend(note_below(places, &entry, path));
    let name = places.true_path.of(path);
    let message = format!("the comment below {name} {TAKEN_IN}");
    notes.extend(note_about(places, taken_in.iter(), &message));
    Ok(Done {
        text,
        checked,
        changes,
        notes,
    })
}

/// The end of a note, see [`crate::Editor::has_lost_comment`].
pub(crate) const TAKEN_IN: &str = "goes too, because the text above would take it in";

/// The comments that would stay below the entry, but further to the right than it. A `|` or `>` above ends only at one that is not.
fn comments_of_text_above<'p>(places: &'p Places, entry: &Entry, own: &[Comment]) -> &'p [Comment] {
    let entries = places.entries(entry.owner);
    let end = places.range_in_document(&entries, entry.index).end as usize;
    let last = own.last().map_or(0, |last| last.span.end as usize);
    let below = places.comments_between(places.end(entry.value).max(last), end);
    let column = places.column(entry.start);
    let is_right = |comment: &Comment| comment.has_own_line && places.column(comment.span.start as usize) > column;
    let count = below.iter().take_while(|comment| is_right(comment)).count();
    below.get(..count).unwrap_or_default()
}

/// Both together, which stand one after the other. `None` if there are no more.
fn with_next<'p>(places: &'p Places, own: &[Comment], more: &[Comment]) -> Option<&'p [Comment]> {
    let last = more.last()?;
    let first = own.first().or(more.first())?;
    Some(places.comments_between(first.span.start as usize, last.span.end as usize))
}

pub(crate) fn note_top() -> Note {
    Note::new("the comment at the top stays, because it can be about the whole file")
}

/// A deleted service can still be in the `depends_on` of another one.
pub fn still_named<'path>(
    before: &Tree,
    after: &str,
    deleted: impl Iterator<Item = &'path (usize, Path)>,
) -> Vec<Note> {
    const MOST_SHOWN: usize = 3;
    if before.dialect().is_some() || before.is_settings() {
        return Vec::new();
    }
    // others name a service or a volume, but not a single value such as an image
    let name_of = |(document, path): &(usize, Path)| {
        let found = before.find(*document, path).ok()?;
        let node = before.node(found.value);
        let has_name = node.kind == Kind::Map || node.style == Style::Empty;
        let name = before.key_name(found.key?).filter(|_| has_name)?;
        Some(name.into_owned())
    };
    let names: HashSet<String> = deleted.filter_map(name_of).collect();
    if !names.iter().any(|name| after.contains(name.as_str())) {
        return Vec::new();
    }
    let after = &before.read_again(after);
    let is_key = |id: NodeId| {
        let around = after.parent(id);
        around.is_some_and(|map| after.entries(map).any(|(key, _)| key == id))
    };
    // depends_on can be a map too
    let is_reference = |path: &Path| {
        let around = path.steps().iter().rev().nth(1);
        around.and_then(Step::as_key) == Some("depends_on")
    };
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for id in after.roots().flat_map(|root| after.below(root)) {
        let node = after.node(id);
        if node.kind != Kind::Scalar || !names.contains(after.value(id).as_ref()) {
            continue;
        }
        let path = path_of(after, id);
        if !is_key(id) || is_reference(&path) {
            let places = found.entry(after.value(id).into_owned()).or_default();
            places.push(path.to_string());
        }
    }
    let note = |(name, places): (&String, &Vec<String>)| {
        let message = format!(
            "{} is gone, but it is still named at {}",
            shown(name),
            listed(places, MOST_SHOWN)
        );
        Note::new(message).advise(Advice::ChangeOthers)
    };
    found.iter().take(MOST_SHOWN).map(note).collect()
}

/// Such a comment can also be a switched-off entry, or be about the next one.
pub(crate) fn note_below(places: &Places, entry: &Entry, path: &Path) -> Option<Note> {
    let comments = comments_of(places, &places.entries(entry.owner), entry.index, false);
    note_below_with(places, entry, comments, path)
}

/// The same for an entry that goes with these comments.
pub(crate) fn note_below_with(places: &Places, entry: &Entry, comments: &[Comment], path: &Path) -> Option<Note> {
    let value = places.node(entry.value);
    let is_below = |comment: &&Comment| {
        let start = comment.span.start as usize;
        let column = places.column(start);
        // a comment in the column of the value belongs to its last entry
        let is_inside = value.style == Style::Block && column >= value.indent as usize;
        let is_inside = is_inside && column > places.column(entry.start);
        comment.has_own_line && start >= places.end(entry.value) && !is_inside
    };
    note_about(
        places,
        comments.iter().filter(is_below),
        &format!("the comment below {} goes with it", places.true_path.of(path)),
    )
}

/// Comments that go only because the whole part goes.
pub(crate) fn note_between(places: &Places, entry: &Entry, name: &str) -> Option<Note> {
    let entries = places.entries(entry.owner);
    let own = comments_of(places, &entries, entry.index, false);
    let all = comments_of(places, &entries, entry.index, true).iter();
    note_about(places, all.filter(|comment| !own.contains(comment)), &was_in(name))
}

/// The same for the comments that go with a document. The first one of the file can be about the whole file.
pub(crate) fn note_around(places: &Places, number: usize, comments: &[Comment], name: &str) -> Option<Note> {
    let root = places.root(number).filter(|root| !places.is_absent(*root));
    let end = places.text.len();
    // a comment can also stand between a tag and its value
    let value = |root| (places.node(root).span.start as usize, places.end(root));
    let (value_start, value_end) = root.map_or((end, end), value);
    let start = |comment: &Comment| comment.span.start as usize;
    let is_top = |comment: &Comment| number == 0 && places.comments.first() == Some(comment);
    let mut own = value_start;
    for comment in comments.iter().rev().filter(|comment| start(comment) < value_start) {
        if is_top(comment) || root.is_none() || places.has_blank_line(comment.span.end as usize, own) {
            break;
        }
        own = start(comment);
    }
    let is_named = |comment: &&Comment| start(comment) < own || start(comment) >= value_end && comment.has_own_line;
    note_about(places, comments.iter().filter(is_named), &was_in(name))
}

fn was_in(name: &str) -> String {
    format!("this comment goes too, because it was in {name}")
}

/// The comments in an old value that are not in the new text any more.
pub(crate) fn note_replaced(places: &Places, old: NodeId, text: &str) -> Option<Note> {
    let inside = places.comments_between(places.start(old), places.end(old));
    if inside.is_empty() {
        return None;
    }
    let after = read_again(text, places.tree.syntax);
    let mut lost: HashMap<&str, usize> = HashMap::new();
    places
        .tree
        .comment_texts()
        .for_each(|comment| *lost.entry(comment).or_default() += 1);
    for comment in after.comment_texts() {
        lost.entry(comment).and_modify(|count| *count = count.saturating_sub(1));
    }
    let mut is_lost = |comment: &&Comment| {
        let count = lost.get_mut(places.comment_text(comment)).filter(|count| **count > 0);
        count.map(|count| *count -= 1).is_some()
    };
    let lost: Vec<_> = inside.iter().filter(|comment| is_lost(comment)).collect();
    note_about(places, lost.into_iter(), "this comment goes with the old value")
}

/// Shows the first line and counts the others.
fn note_about<'c>(places: &Places, mut comments: impl Iterator<Item = &'c Comment>, message: &str) -> Option<Note> {
    let first = comments.next()?;
    let mut shown = lines(places.comment_text(first));
    let text = shown.next().map(without_break).unwrap_or_default();
    let others = comments.map(|comment| lines(places.comment_text(comment)).count());
    let more = match shown.count() + others.sum::<usize>() {
        0 => String::new(),
        count => format!(" and {}", plural(count, "more line")),
    };
    let note = Note::new(format!("{message}: {}{more}", without_value(text)));
    Some(note.at(places.tree.place(first.span.start)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EmptyLines {
    OneGapStays,
    AllStay,
    AllGo,
}

/// Takes out an entry with these comments.
pub(crate) fn remove(places: &Places, entry: &Entry, comments: &[Comment]) -> Result<(String, Checked)> {
    check_anchors(places, entry)?;
    let entries = places.entries(entry.owner);
    let mut expected = Expected::like(places);
    expected.delete(entry.key, entry.value);
    expected.drop_comments(places, comments.iter().map(|comment| comment.span));
    if places.is_flow(entry.owner)
        && let Some(previous) = entry.index.checked_sub(1).and_then(|index| entries.get(index))
        && let Some(comma) = comma_after(
            places,
            places.end(previous.value).max(previous.mark.unwrap_or(0)),
            entry.start,
        )
    {
        expected.areas.push(Span::new(comma, comma + 1));
    }
    let end = places.end(entry.value).max(entry.mark.unwrap_or(0));
    if places.is_flow(entry.owner)
        && let Some(comma) = comma_after(places, end, places.end(entry.owner))
    {
        expected.areas.push(Span::new(comma, comma + 1));
    }
    let mut first_problem = None;
    for way in [EmptyLines::OneGapStays, EmptyLines::AllStay, EmptyLines::AllGo] {
        let removal = Removal {
            places,
            entries: &entries,
            entry,
            comments,
        };
        let edits = if places.is_flow(entry.owner) {
            removal.in_brackets()
        } else if entries.len() == 1 {
            removal.only_one()
        } else {
            let mut edits = removal.beside();
            edits.push(removal.lines(way));
            edits
        };
        match expected.prove(places, &edits) {
            Ok(proven) => return Ok(proven),
            Err(problem) => first_problem = first_problem.or(Some(problem)),
        }
    }
    Err(first_problem.unwrap_or_else(no_way))
}

/// The ways to take out an entry with these comments, the best one first. The lines around it stay.
pub(crate) fn ways_to_remove(places: &Places, entry: &Entry, comments: &[Comment]) -> Vec<Vec<Edit>> {
    let entries = places.entries(entry.owner);
    let removal = Removal {
        places,
        entries: &entries,
        entry,
        comments,
    };
    if places.is_flow(entry.owner) {
        return vec![removal.in_brackets()];
    }
    if entries.len() == 1 {
        return vec![removal.only_one()];
    }
    let ways = [EmptyLines::OneGapStays, EmptyLines::AllStay, EmptyLines::AllGo];
    ways.map(|way| vec![removal.lines(way)]).to_vec()
}

fn check_anchors(places: &Places, entry: &Entry) -> Result<()> {
    let tree = places.tree;
    if tree.anchors().are_unused() {
        return Ok(());
    }
    let inside = |id: NodeId| {
        let outer = tree.node(id).outer();
        outer.start as usize >= entry.start && outer.end as usize <= places.end(entry.value)
    };
    let root = places.root(tree.node(entry.value).document as usize);
    for alias in root.into_iter().flat_map(|root| tree.below(root)) {
        let Some(target) = tree.anchors().target(alias) else {
            continue;
        };
        if inside(target) && !inside(alias) {
            let place = tree.place_of(alias);
            let line = places.true_line(tree.node(alias).span.start);
            let message = format!("line {line} uses the anchor &{} in it", tree.alias(alias));
            return Err(Problem::new("lost-anchor", message, "change that line first").at(place));
        }
    }
    Ok(())
}

/// The end of the comment at the top of the file if it touches this entry. It may describe the whole file.
pub(crate) fn end_of_top_comment(places: &Places, entry: &Entry) -> Option<usize> {
    let text = places.text;
    let is_first = entry.index == 0 && places.root(0) == Some(entry.owner) && !places.is_flow(entry.owner);
    let first = places.comments.first().filter(|first| is_first && first.has_own_line)?;
    if line_start_of_text(text, first.span.start as usize) != text_start(text) {
        return None;
    }
    let above = places.comments_between(0, entry.start);
    let starts = above
        .iter()
        .skip(1)
        .map(|comment| comment.span.start as usize)
        .chain([entry.start]);
    let mut pairs = above.iter().map(|comment| comment.span.end as usize).zip(starts);
    let is_whole = pairs.all(|(end, next)| !places.has_blank_line(end, next));
    above.last().filter(|_| is_whole).map(|last| last.span.end as usize)
}

/// How many of the comments above the first entry of a JSON file are the ones at its top. They are behind the bracket,
/// as in the `launch.json` that an editor makes.
fn comments_at_top_of_json(places: &Places, entry: &Entry, own: &[Comment]) -> usize {
    let is_first = entry.index == 0 && entry.key.is_some() && places.tree.parent(entry.owner).is_none();
    let is_at_top = is_first && places.true_path.is_document() && own.first() == places.comments.first();
    if !places.tree.is_json() || !is_at_top {
        return 0;
    }
    let is_above = |comment: &Comment| (comment.span.end as usize) < places.line_start(entry.start);
    if own
        .iter()
        .any(|comment| (comment.span.start as usize) < entry.start && !is_above(comment))
    {
        return 0;
    }
    own.partition_point(is_above)
}

/// The comments that go with an entry, or all up to the next one.
pub(crate) fn comments_of<'p>(places: &'p Places, entries: &[Entry], index: usize, takes_all: bool) -> &'p [Comment] {
    let range = if takes_all {
        places.comment_range(entries, index)
    } else {
        places.range_in_document(entries, index)
    };
    let found = places.comments_between(range.start as usize, range.end as usize);
    let Some(entry) = entries.get(index).filter(|_| !takes_all) else {
        return found;
    };
    let is_flow = places.is_flow(entry.owner);
    let found = if is_flow {
        // comments outside the brackets are about the whole collection
        places.comments_between(
            (range.start as usize).max(places.node(entry.owner).span.start as usize),
            (range.end as usize).min(places.end(entry.owner)),
        )
    } else {
        found
    };
    let start = |comment: &Comment| comment.span.start as usize;
    let top = end_of_top_comment(places, entry);
    let above = found.partition_point(|comment| start(comment) < entry.start);
    let (mut first, mut next) = (above, entry.start);
    while let Some(comment) = first.checked_sub(1).and_then(|index| found.get(index)) {
        let is_at_top = top.is_some_and(|top| start(comment) < top);
        if !comment.has_own_line || is_at_top || places.has_blank_line(comment.span.end as usize, next) {
            break;
        }
        (first, next) = (first - 1, start(comment));
    }
    let (mut last, mut end) = (above, places.end(entry.value));
    while let Some(comment) = found.get(last) {
        let is_apart = places.has_blank_line(end, start(comment)) || is_flow;
        let is_lower = places.column(start(comment)) < places.column(entry.start);
        if start(comment) >= end && comment.has_own_line && (is_apart || is_lower) {
            break;
        }
        (last, end) = (last + 1, end.max(comment.span.end as usize));
    }
    found.get(first..last).unwrap_or_default()
}

struct Removal<'a, 't> {
    places: &'a Places<'t>,
    entries: &'a [Entry],
    entry: &'a Entry,
    comments: &'a [Comment],
}

impl Removal<'_, '_> {
    /// Comments on the line of the key above, before the `---` or behind the `...`.
    fn beside(&self) -> Vec<Edit> {
        let is_beside = |comment: &&Comment| {
            !comment.has_own_line && (comment.span.start as usize) < self.entry.start || self.is_outside_marks(comment)
        };
        let beside = self.comments.iter().filter(is_beside);
        beside.map(|comment| self.places.removal(comment.span, 0)).collect()
    }

    fn is_outside_marks(&self, comment: &Comment) -> bool {
        let region = self.places.region(self.places.node(self.entry.owner).document as usize);
        !(region.content_start..region.content_end).contains(&(comment.span.start as usize))
    }

    fn lines(&self, way: EmptyLines) -> Edit {
        let (places, entry, text) = (self.places, self.entry, self.places.text);
        let (mut start, mut end) = self.range();
        let previous = entry.index.checked_sub(1).and_then(|index| self.entries.get(index));
        let next = self.entries.get(entry.index + 1);
        if let Some(next) = next.filter(|_| !is_first_on_line(text, entry.start)) {
            // the next entry moves up to the line of the dash
            let between = places.comments_between(places.end(entry.value), next.start);
            let kept = between.iter().find(|comment| !self.comments.contains(comment));
            return edit(
                entry.start,
                kept.map_or(next.start, |comment| comment.span.start as usize),
                "",
            );
        }
        let (mut before, mut after) = (start, end);
        while after < text.len() && is_blank_line(text, after) {
            after = next_line(text, after);
        }
        let floor = previous.map_or(0, |previous| places.end(previous.value));
        while before > 0 {
            let line = line_start(text, before - break_before(text, before));
            if line < floor || !is_blank_line(text, line) || before == line {
                break;
            }
            before = line;
        }
        let has_others_above = || {
            let range = places.comment_range(self.entries, entry.index);
            let above = places.comments_between(range.start as usize, entry.start).iter();
            above
                .filter(|comment| comment.has_own_line)
                .any(|comment| !self.comments.contains(comment))
        };
        if way == EmptyLines::AllGo || way == EmptyLines::OneGapStays && previous.is_none() && !has_others_above() {
            end = after;
        } else if way == EmptyLines::OneGapStays && (after > end || next.is_none()) {
            start = before;
        }
        edit(start, end, "")
    }

    fn range(&self) -> (usize, usize) {
        let (places, text) = (self.places, self.places.text);
        let mut start = line_start_of_text(text, self.entry.start);
        let mut end = places.end(self.entry.value).max(self.entry.mark.unwrap_or(0));
        for comment in self.comments.iter().filter(|comment| !self.is_outside_marks(comment)) {
            if comment.has_own_line && (comment.span.start as usize) < start {
                start = line_start_of_text(text, comment.span.start as usize);
            }
            end = end.max(comment.span.end as usize);
        }
        let is_complete = is_line_start(text, end) && end > self.entry.start;
        (start, if is_complete { end } else { next_line(text, end) })
    }

    /// An emptied collection is written as `{}` or `[]` on the line of its key.
    fn only_one(&self) -> Vec<Edit> {
        let (places, entry, text) = (self.places, self.entry, self.places.text);
        let owner = places.node(entry.owner);
        let empty = if owner.kind == Kind::List { "[]" } else { "{}" };
        let properties_end = owner
            .anchor
            .into_iter()
            .chain(owner.tag)
            .map(|span| span.end as usize)
            .max();
        let around = places
            .entry_of(entry.owner)
            .filter(|around| around.value == entry.owner);
        let mark = properties_end.or(around.and_then(|around| around.mark));
        let (mut start, mut end) = self.range();
        let has_own_line = is_first_on_line(text, entry.start);
        let Some(mark) = mark.filter(|_| has_own_line) else {
            end = (end - break_before(text, end)).max(entry.start);
            if !has_own_line {
                start = entry.start;
            }
            let indentation = if start == entry.start {
                ""
            } else {
                slice(text, line_start_of_text(text, entry.start), entry.start)
            };
            let mut edits = self.beside();
            edits.push(edit(start, end, format!("{indentation}{empty}")));
            return edits;
        };
        let mut edits = vec![edit(mark, mark, format!(" {empty}"))];
        edits.extend(self.beside());
        edits.push(edit(start, end, ""));
        edits
    }

    fn in_brackets(&self) -> Vec<Edit> {
        let (places, entry, text) = (self.places, self.entry, self.places.text);
        let owner_end = places.end(entry.owner);
        if places.node(entry.owner).is_bare {
            return vec![edit(places.start(entry.owner), owner_end, "{}")];
        }
        if self.leaves_empty_brackets() {
            return vec![edit(
                places.node(entry.owner).span.start as usize + 1,
                owner_end - 1,
                "",
            )];
        }
        let start = self.start_on_its_line();
        let end = places.end(entry.value).max(entry.mark.unwrap_or(0));
        let is_last = entry.index + 1 == self.entries.len();
        let comma = comma_after(places, end, owner_end);
        let mut edits = Vec::new();
        if let Some(comma) = comma
            && let between = places.comments_between(end, comma)
            && between.iter().any(|comment| !self.comments.contains(comment))
        {
            // the comma stands below a comment of the next entry
            let mut last = end;
            for comment in self.comments {
                let at = comment.span.start as usize;
                if at >= last && at < line_end(text, last) {
                    last = comment.span.end as usize;
                } else if at < start || at >= last {
                    edits.push(places.removal(comment.span, 0));
                }
            }
            edits.push(places.removal(Span::new(start, last), 0));
            edits.push(places.removal(Span::new(comma, comma + 1), 0));
            return edits;
        }
        let mut after = comma.map_or(end, |comma| comma + 1);
        for comment in self.joined_comments() {
            let at = comment.start as usize;
            if at >= after && at < line_end(text, after).min(owner_end) {
                after = comment.end as usize;
            } else if at < start || at >= after {
                edits.push(places.removal(comment, 0));
            }
        }
        if comma.is_some() {
            let next = skip_blanks(text, after);
            let length = break_length(text.as_bytes(), next);
            edits.push(if length > 0 && is_first_on_line(text, start) {
                edit(line_start_of_text(text, start), next + length, "")
            } else if is_last {
                edit(blanks_before(text, start), after, "")
            } else {
                // two braces would start a template action
                let would_join = slice(text, 0, start).ends_with('{') && text.as_bytes().get(next) == Some(&b'{');
                edit(start, next, if would_join { " " } else { "" })
            });
            return edits;
        }
        let previous = entry.index.checked_sub(1).and_then(|index| self.entries.get(index));
        let previous_end = previous.map(|previous| places.end(previous.value).max(previous.mark.unwrap_or(0)));
        let Some((previous_end, comma)) = previous_end.and_then(|end| Some((end, comma_after(places, end, start)?)))
        else {
            let is_alone = is_first_on_line(text, start) && is_blank_line(text, after);
            edits.push(if is_alone && places.tree.is_json() {
                places.removal(Span::new(start, after), 0)
            } else {
                edit(start, after, "")
            });
            return edits;
        };
        if places.comments_between(previous_end, start).is_empty() {
            let is_before_bracket = matches!(text.as_bytes().get(end), Some(b'}' | b']'));
            let previous = slice(text, 0, previous_end);
            let kept = if is_before_bracket && places.ends_with_tag(previous_end) {
                " "
            } else {
                places.comma_before_tab(entry.owner, previous, after)
            };
            edits.push(edit(comma, after, kept));
        } else {
            let is_alone = is_first_on_line(text, comma) && is_blank_line(text, comma + 1);
            edits.push(if is_alone && places.tree.is_json() {
                places.removal(Span::new(comma, comma + 1), 0)
            } else {
                edit(comma, comma + 1, "")
            });
            edits.push(places.removal(Span::new(start, after), 0));
        }
        edits
    }

    /// The only entry of a map or a list over several lines in JSON, with no comment that stays.
    fn leaves_empty_brackets(&self) -> bool {
        let places = self.places;
        let inside = places.node(self.entry.owner).span;
        places.tree.is_json()
            && self.entries.len() == 1
            && count_breaks(places.tree.raw(inside)) > 0
            && places
                .comments_between(inside.start as usize, inside.end as usize)
                .iter()
                .all(|comment| self.comments.contains(comment))
    }

    /// Comments with only blanks between them on one line count as one, because each removal takes its whole line.
    fn joined_comments(&self) -> Vec<Span> {
        let mut joined: Vec<Span> = Vec::new();
        for comment in self.comments {
            match joined.last_mut() {
                Some(last) if is_only_blanks_between(self.places.text, *last, comment.span) => {
                    last.end = comment.span.end
                }
                _ => joined.push(comment.span),
            }
        }
        joined
    }

    /// The start of the entry, or of its comments in front of it on the same line.
    fn start_on_its_line(&self) -> usize {
        let text = self.places.text;
        let mut start = self.entry.start;
        for comment in self.comments.iter().rev() {
            let end = comment.span.end as usize;
            if end > start {
                continue;
            }
            if count_breaks(slice(text, end, start)) > 0 || comma_after(self.places, end, start).is_some() {
                break;
            }
            start = comment.span.start as usize;
        }
        start
    }
}

fn is_only_blanks_between(text: &str, one: Span, two: Span) -> bool {
    slice(text, one.end as usize, two.start as usize)
        .bytes()
        .all(|byte| matches!(byte, b' ' | b'\t'))
}

fn break_before(text: &str, at: usize) -> usize {
    let before = slice(text, 0, at);
    if before.ends_with("\r\n") {
        2
    } else {
        usize::from(before.ends_with(['\n', '\r']))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Editor, parse};

    fn delete(text: &str, path: &str) -> Result<String> {
        let tree = parse(text).valid().unwrap();
        let mut editor = Editor::new(&tree)?;
        editor.delete(0, &path.parse()?)?;
        Ok(editor.finish()?.text)
    }

    #[test]
    fn one_of_two_equal_keys_goes_by_its_line() {
        let on_line = |text: &str, line, column| {
            let tree = parse(text);
            let mut editor = Editor::new(&tree)?;
            editor.delete_on_line(line, column)?;
            let changed = editor.finish()?;
            let notes = changed.notes.iter().map(|note| format!("{note}\n"));
            Ok::<_, Problem>(changed.text + &notes.collect::<String>())
        };
        let web = "web:\n  a: 1\n  # new\n  b: 2\nweb:\n  c: 3\n";
        for (text, line, column, expected) in [
            ("a: 1\nb: 2\na: 3\n", 1, None, "b: 2\na: 3\n"),
            ("a: 1\nb: 2\na: 1\n", 3, None, "a: 1\nb: 2\n"),
            (web, 1, None, "web:\n  c: 3\n"),
            (web, 4, None, "web:\n  a: 1\nweb:\n  c: 3\n"),
            (web, 6, None, "web:\n  a: 1\n  # new\n  b: 2\nweb: {}\n"),
            ("{a: 1, b: 2, a: 3}\n", 1, Some(2), "{b: 2, a: 3}\n"),
            ("a: 1\na: 2\na: 3\n", 2, None, "a: 1\na: 3\n"),
            (
                "x: &x {}\ny: {<<: *x, <<: {z: 1}}\n",
                2,
                Some(5),
                "x: &x {}\ny: {<<: {z: 1}}\n",
            ),
            // everything else as with a path
            ("a: 1\nb: [2, 3]\n", 2, Some(8), "a: 1\nb: [2]\n"),
        ] {
            assert_eq!(on_line(text, line, column).unwrap(), expected, "{text} {line}");
        }
        for (text, line, column, expected) in [
            (
                "a: 1\nb: 2\na: 3\n",
                3,
                None,
                "for most programs, now the one on line 1 does",
            ),
            (
                "a: 1\na: 2\na: 3\n",
                3,
                None,
                "for most programs, now the one on line 2 does",
            ),
            (
                "{a: 1, a: 3}\n",
                1,
                Some(8),
                "for most programs, now the other one does",
            ),
        ] {
            let found = on_line(text, line, column).unwrap();
            assert!(found.contains(expected), "{text} {line}: {found}");
        }
        let template = "{{- if .x }}\na: 1\n{{- else }}\na: 2\n{{- end }}\n";
        for (text, line, code) in [
            ("a: &x 1\na: 2\nb: *x\n", 1, "lost-anchor"),
            (template, 2, "double-key"),
        ] {
            assert_eq!(on_line(text, line, None).unwrap_err().code, code, "{text}");
        }
    }

    #[test]
    fn a_comment_below_in_the_column_of_the_entry_is_named() {
        for (text, path, expected) in [
            (
                "services:\n  web:\n    image: nginx\n  # cache:\n  #   image: redis\n\n  db: 1\n",
                "services.web",
                Some((
                    4,
                    "the comment below services.web goes with it: # cache: and 1 more line",
                )),
            ),
            (
                "- a\n# - b\n\n- c\n",
                "[0]",
                Some((2, "the comment below [0] goes with it: # - ...")),
            ),
            (
                "a: 1\nb: 2\n# c: 3\n",
                "b",
                Some((3, "the comment below b goes with it: # c: ...")),
            ),
            (
                "a: 1\n# above\nb: 2 # beside\n  # below\nc: 3\n",
                "b",
                Some((4, "the comment below b goes with it: # below")),
            ),
            (
                "a:\n- 1\n  # inside\n# - 2\n\nb: 1\n",
                "a",
                Some((4, "the comment below a goes with it: # - ...")),
            ),
            (
                "a:\n  b: 1\n    # further right\n # between\n# d\n\nc: 3\n",
                "a",
                Some((4, "the comment below a goes with it: # between and 1 more line")),
            ),
            ("a:\n  # inside\n  b: 1\n  # inside\n\nc: 3\n", "a", None),
            ("a: 1\n# about b\nb: 2\n", "a", None),
            ("a: 1\n\n# apart\n\nb: 2\n", "a", None),
            ("[a, # beside\n  b]\n", "[0]", None),
        ] {
            let tree = parse(text).valid().unwrap();
            let mut editor = Editor::new(&tree).unwrap();
            editor.delete(0, &path.parse().unwrap()).unwrap();
            let notes = editor.finish().unwrap().notes;
            let found = notes
                .iter()
                .map(|note| (note.place.unwrap().line, note.message.as_str()));
            assert_eq!(found.collect::<Vec<_>>(), Vec::from_iter(expected), "{text:?}");
        }
    }

    /// Everything after a blank line stays, but a text above would take in a line that is so far to the right.
    #[test]
    fn a_comment_that_would_become_a_text_goes_too() {
        const NOTE: &str = "the comment below d goes too, because the text above would take it in";
        for (text, path, after, note) in [
            ("b: >\n  one\nd: 1\n\n  # c\n", "d", "b: >\n  one\n", Some((5, ": # c"))),
            (
                "b: >\n  one\nd: 1\n\n  # c\ne: 2\n",
                "d",
                "b: >\n  one\ne: 2\n",
                Some((5, ": # c")),
            ),
            (
                "b: |\n  one\nd:\n  x: 1\n\n  # y: 2\n\n    # z\n# end\n",
                "d",
                "b: |\n  one\n# end\n",
                Some((6, ": # y: ... and 1 more line")),
            ),
            // the first one ends the text, so the next one can stay
            (
                "b: >\n  one\nd: 1\n\n# c\n  # further right\n",
                "d",
                "b: >\n  one\n\n# c\n  # further right\n",
                None,
            ),
            // the lines of this text go on only with a letter
            ("b: x\n  y\nd: 1\n\n  # c\n", "d", "b: x\n  y\n\n  # c\n", None),
            ("b: 1\nd: 1\n\n  # c\n", "d", "b: 1\n\n  # c\n", None),
        ] {
            let tree = parse(text).valid().unwrap();
            let mut editor = Editor::new(&tree).unwrap();
            editor
                .delete(0, &path.parse().unwrap())
                .unwrap_or_else(|problem| panic!("{text:?}: {problem}"));
            let changed = editor.finish().unwrap();
            assert_eq!(changed.text, after, "{text:?}");
            let found = changed
                .notes
                .iter()
                .map(|note| (note.place.unwrap().line, note.message.clone()));
            let wanted = note.map(|(line, end)| (line, format!("{NOTE}{end}")));
            assert_eq!(found.collect::<Vec<_>>(), Vec::from_iter(wanted), "{text:?}");
        }
        let item = delete("a:\n- |\n  one\n- x\n\n  # c\n", "a[1]").unwrap();
        assert_eq!(item, "a:\n- |\n  one\n");
    }

    #[test]
    fn entries_go_with_their_comments() {
        for (name, text, path, expected) in [
            ("first", "a: 1\nb: 2\nc: 3\n", "a", "b: 2\nc: 3\n"),
            ("middle", "a: 1\nb: 2\nc: 3\n", "b", "a: 1\nc: 3\n"),
            ("last", "a: 1\nb: 2\nc: 3\n", "c", "a: 1\nb: 2\n"),
            (
                "deep value",
                "a:\n  b:\n    c: 1\n    d: 2\n  e: 3\nf: 4\n",
                "a.b",
                "a:\n  e: 3\nf: 4\n",
            ),
            ("three dots with a comment", "a: 1\n... # c\n", "a", "{}\n... # c\n"),
            (
                "last above three dots",
                "a: 1\nb: 2 # b\n... # c\n# d\n",
                "b",
                "a: 1\n... # c\n# d\n",
            ),
            (
                "comments next to it",
                "a: 1\n# above\nb: 2 # beside\n  # below\nc: 3\n",
                "b",
                "a: 1\nc: 3\n",
            ),
            (
                "comments of others",
                "a: 1 # a\n# b\nb: 2\n# c\nc: 3\n",
                "b",
                "a: 1 # a\n# c\nc: 3\n",
            ),
            (
                "first lines of a file",
                "# Copyright\n\n# a\na: 1\nb: 2\n",
                "a",
                "# Copyright\n\nb: 2\n",
            ),
            (
                "last lines of a file",
                "a: 1\nb: 2\n\n# vim: ts=2\n",
                "b",
                "a: 1\n\n# vim: ts=2\n",
            ),
            ("blank lines around", "a: 1\n\nb: 2\n\nc: 3\n", "b", "a: 1\n\nc: 3\n"),
            ("blank line before", "a: 1\n\nb: 2\nc: 3\n", "b", "a: 1\n\nc: 3\n"),
            ("blank line after", "a: 1\nb: 2\n\nc: 3\n", "b", "a: 1\n\nc: 3\n"),
            (
                "blank line after the first",
                "a:\n  b: 1\n\n  c: 2\n",
                "a.b",
                "a:\n  c: 2\n",
            ),
            ("blank line before the last", "a: 1\n\nb: 2\n", "b", "a: 1\n"),
            (
                "before the last of a map",
                "a:\n  b: 1\n\n  c: 2\n\nd: 3\n",
                "a.c",
                "a:\n  b: 1\n\nd: 3\n",
            ),
            (
                "after kept blank lines",
                "a: |+\n  x\n\nb: 2\nc: 3\n",
                "b",
                "a: |+\n  x\n\nc: 3\n",
            ),
            (
                "between blank lines that count",
                "a: |+\n  x\nb: 2\n\nc: 3\n",
                "b",
                "a: |+\n  x\nc: 3\n",
            ),
            ("no line break at the end", "a: 1\nb: 2", "b", "a: 1\n"),
            (
                "above brackets",
                "# top\n{a: 1, b: 2} # side\n# end\n",
                "a",
                "# top\n{b: 2} # side\n# end\n",
            ),
            (
                "beside brackets",
                "a:\n  # above\n  [1, 2] # side\n  # below\nb: 1\n",
                "a[1]",
                "a:\n  # above\n  [1] # side\n  # below\nb: 1\n",
            ),
            (
                "last in brackets with a comment on each line",
                "{\n  a: 1, # a\n  b: 2 # b\n}\n",
                "b",
                "{\n  a: 1 # a\n}\n",
            ),
            (
                "last in brackets with a comment only on its own line",
                "{\n  a: 1,\n  b: 2 # b\n}\n",
                "b",
                "{\n  a: 1\n}\n",
            ),
            (
                "comment before the comma",
                "{\n  a: 1 # a\n  , b: 2 # b\n}\n",
                "a",
                "{\n  b: 2 # b\n}\n",
            ),
            ("the only one in brackets", "# top\n{a: 1}\n", "a", "# top\n{}\n"),
            ("after a tag", "{a: !!null, b: 1}\n", "b", "{a: !!null }\n"),
            ("after a tag in a list", "[!x, 1 ]\n", "[1]", "[!x ]\n"),
            ("after a tag that is a key", "{a, !x, b}\n", "b", "{a, !x }\n"),
            ("after a tag in a pair", "[a: !x, b]\n", "[1]", "[a: !x ]\n"),
            (
                "behind an anchor with a comment",
                "a: &x # why\n  {b: 1, c: 2}\n",
                "a.b",
                "a: &x # why\n  {c: 2}\n",
            ),
            (
                "a word before a tab that many programs refuse",
                "a: {\n\tb: 1,\n\tc: \"x\"\n\t}\n",
                "a.c",
                "a: {\n\tb: 1,\n\t}\n",
            ),
            (
                "a word before a tab that is no indentation",
                "{\n\tb: 1,\n\tc: \"x\"\n\t}\n",
                "c",
                "{\n\tb: 1\n\t}\n",
            ),
            (
                "windows line endings",
                "a: 1\r\n\r\nb: 2\r\n\r\nc: 3\r\n",
                "b",
                "a: 1\r\n\r\nc: 3\r\n",
            ),
            (
                "first after a byte order mark",
                "\u{FEFF}a: 1\nb: 2\n",
                "a",
                "\u{FEFF}b: 2\n",
            ),
            (
                "comment after a byte order mark",
                "\u{FEFF}# a\na: 1\nb: 2\n",
                "a",
                "\u{FEFF}# a\nb: 2\n",
            ),
            (
                "a comment further left behind a text below |",
                "a:\n  b: 1\n  c: |\n    x\n# end\n",
                "a.c",
                "a:\n  b: 1\n# end\n",
            ),
            (
                "a comment further left behind a text with its blank lines",
                "a:\n  b: 1\n  c: >+\n    x\n\n# end\n",
                "a.c",
                "a:\n  b: 1\n# end\n",
            ),
            (
                "comment at the top",
                "# one\n# two\na: 1 # a\nb: 2\n",
                "a",
                "# one\n# two\nb: 2\n",
            ),
            (
                "comment below the top",
                "# top\n\n# a\na: 1\nb: 2\n",
                "a",
                "# top\n\nb: 2\n",
            ),
            (
                "comment in a second document",
                "x: 1\n---\n# a\na: 1\nb: 2\n",
                "x",
                "{}\n---\n# a\na: 1\nb: 2\n",
            ),
            (
                "only key after a byte order mark",
                "\u{FEFF}# a\na: 1\n",
                "a",
                "\u{FEFF}# a\n{}\n",
            ),
            ("item", "a:\n  - 1\n  - 2 # two\n  - 3\n", "a[1]", "a:\n  - 1\n  - 3\n"),
            ("item with a map", "- a: 1\n  b: 2\n- c: 3\n", "[0]", "- c: 3\n"),
            (
                "key on the line of a dash",
                "- a: 1 # a\n  b: 2\n- c: 3\n",
                "[0].a",
                "- b: 2\n- c: 3\n",
            ),
            (
                "dash before a comment",
                "- a: 1\n  # b\n  b: 2\n",
                "[0].a",
                "- # b\n  b: 2\n",
            ),
            ("item on the line of a dash", "- - 1\n  - 2\n", "[0][0]", "- - 2\n"),
            ("question mark", "? a\n: 1\n? b\n: 2\n", "a", "? b\n: 2\n"),
            (
                "comment beside the key above",
                "a: # why\n  b: 1\n  c: 2\n",
                "a.b",
                "a: # why\n  c: 2\n",
            ),
            (
                "anchor only used inside",
                "a:\n  b: &x 1\n  c: *x\nd: 2\n",
                "a",
                "d: 2\n",
            ),
            ("block text", "a: |\n  x\n\nb: 1\n", "a", "b: 1\n"),
            ("only key", "a:\n  b: 1\nc: 2\n", "a.b", "a: {}\nc: 2\n"),
            (
                "only item",
                "a: # why\n  - 1 # one\nc: 2\n",
                "a[0]",
                "a: [] # why\nc: 2\n",
            ),
            (
                "only item without indentation",
                "a:\n- 1\nc: 2\n",
                "a[0]",
                "a: []\nc: 2\n",
            ),
            (
                "only key of an anchor",
                "a: &x\n  b: 1\nc: *x\n",
                "a.b",
                "a: &x {}\nc: *x\n",
            ),
            (
                "only key of a file",
                "# file\n\n# a\na:\n  b: 1\n",
                "a",
                "# file\n\n{}\n",
            ),
            (
                "only key on the line of a dash",
                "- a: 1 # c\n- 2\n",
                "[0].a",
                "- {}\n- 2\n",
            ),
            (
                "comments after a blank line",
                "a:\n  b: 1\n\n  # c: 2\nd: 3\n",
                "a.b",
                "a: {}\n\n  # c: 2\nd: 3\n",
            ),
            (
                "only key below a line with ---",
                "---\na: 1\n---\nb: 1\n",
                "a",
                "---\n{}\n---\nb: 1\n",
            ),
            (
                "first inside braces",
                "a: {b: 1, c: 2, d: 3}\n",
                "a.b",
                "a: {c: 2, d: 3}\n",
            ),
            (
                "middle inside braces",
                "a: {b: 1, c: 2, d: 3}\n",
                "a.c",
                "a: {b: 1, d: 3}\n",
            ),
            (
                "last inside braces",
                "a: {b: 1, c: 2, d: 3}\n",
                "a.d",
                "a: {b: 1, c: 2}\n",
            ),
            ("only one inside braces", "a: {b: 1}\n", "a.b", "a: {}\n"),
            ("only one with a comma", "a: [1,]\n", "a[0]", "a: []\n"),
            ("last with a comma", "a: [1, 2, ]\n", "a[1]", "a: [1, ]\n"),
            ("pair without braces", "a: [b: 1, c]\n", "a[0].b", "a: [{}, c]\n"),
            (
                "brackets over lines",
                "a: [\n  1, # one\n  2, # two\n  3\n]\n",
                "a[1]",
                "a: [\n  1, # one\n  3\n]\n",
            ),
            (
                "last in brackets over lines",
                "a: [\n  1, # one\n  2\n]\n",
                "a[1]",
                "a: [\n  1 # one\n]\n",
            ),
            ("json", "{\n  \"a\": 1,\n  \"b\": 2\n}\n", "b", "{\n  \"a\": 1\n}\n"),
            (
                "json first",
                "{\n  \"a\": 1,\n  \"b\": 2\n}\n",
                "a",
                "{\n  \"b\": 2\n}\n",
            ),
        ] {
            assert_eq!(
                delete(text, path).unwrap_or_else(|problem| problem.to_string()),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn what_is_still_needed_stays() {
        for (text, path, expected) in [
            (
                "a: &x 1\nb: *x\n",
                "a",
                "a cannot be deleted: line 2 uses the anchor &x in it",
            ),
            ("a: {b: &x 1}\nb: *x\n", "a.b", "line 2 uses the anchor &x"),
            (
                "a: &x {b: 1}\nc: *x\n",
                "c.b",
                "c.b comes from the alias on line 2, change it at the anchor &x on line 1",
            ),
            ("a: 1\n", "", "this is the whole document"),
            ("a: 1\n", "b", "there is nothing at b"),
            ("{{ if x }}\na: 1\n{{ end }}\n", "a", "belongs to this value"),
            (
                "{{ if y }}\na: 1\nb:\n  {{ x }}\n{{ end }}\n",
                "b",
                "only the template decides",
            ),
        ] {
            let problem = delete(text, path).unwrap_err().to_string();
            assert!(problem.contains(expected), "{text:?} without {path}: {problem}");
        }
    }

    #[test]
    fn items_are_deleted_from_the_end() {
        for (paths, expected) in [
            (
                vec!["a[0]", "b", "a[10]", "a[2]", "b"],
                vec!["b", "a[10]", "a[2]", "a[0]"],
            ),
            (vec!["/a/2", "/a/10", "/a/9/x"], vec!["/a/10", "/a/9/x", "/a/2"]),
            (vec!["/a/1", "a[2]", "a[10]"], vec!["a[10]", "a[2]", "/a/1"]),
            (vec!["a[2]", "/a/2", "/a", "a"], vec!["a[2]", "/a"]),
        ] {
            let paths: Vec<Path> = paths.iter().map(|path| path.parse().unwrap()).collect();
            let sorted: Vec<_> = delete_order(&paths).iter().map(ToString::to_string).collect();
            assert_eq!(sorted, expected);
        }
    }
}
