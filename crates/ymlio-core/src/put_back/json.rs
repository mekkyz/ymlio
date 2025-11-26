//! Puts `.json` parts into a JSON text.

use super::{PartAction, PartChange, Work, entry_for};
use crate::change::{Action, Change, Edit};
use crate::cut::{JsonPart, Line, Remark};
use crate::editor::comma_after;
use crate::entries::{Entry, Places};
use crate::expected::{Checked, Expected, Item};
use crate::json;
use crate::lines::{
    blanks_before, is_blank_line, is_first_on_line, is_line_start, next_line, skip_blanks, slice, text_start,
};
use crate::path::{Path, Step};
use crate::plan::PlannedFile;
use crate::problem::{Problem, Result};
use crate::put::{edit, no_way};
use crate::sequence::common;
use crate::text::{BYTE_ORDER_MARK, Span};
use crate::tree::{NodeId, Tree};
use std::collections::BTreeSet;

impl Work<'_> {
    pub(super) fn put_json_parts(&mut self, places: &Places) -> Result<()> {
        let plan = self.plan;
        let old = plan.files().iter().filter(|file| self.given.contains_key(&file.name));
        let old: Vec<&PlannedFile> = old.collect();
        let paths: Vec<_> = old
            .iter()
            .map(|file| (file.name.clone(), file.part.path.clone()))
            .collect();
        for number in self.settle_parts(&paths)? {
            let Some((file, given)) = old
                .get(number)
                .and_then(|file| Some((file, self.given.get(&file.name)?)))
            else {
                continue;
            };
            self.changes.push(Change {
                document: file.part.document,
                path: file.part.path.clone(),
                action: Action::Replace(given.text.clone()),
            });
            self.parts.push(PartChange {
                name: file.name.clone(),
                action: PartAction::Replaced,
                document: file.part.document,
                path: file.part.path.clone(),
                place: Some(file.part.place),
            });
        }
        let replaced = self.parts.len();
        self.remove_parts(places)?;
        self.add_json_parts()?;
        if self.parts.len() == replaced {
            return Ok(());
        }
        // a comment can belong to another entry now
        let list = plan.origins().folders.values().find(|origin| origin.is_list);
        let left = paths.into_iter().enumerate().map(|(number, (name, path))| {
            // the items move up if one above them is gone
            let path = list.map_or(path, |origin| origin.path.join(Step::Index(number)));
            (name, path)
        });
        let added = self.parts.iter().filter(|part| part.action == PartAction::Added);
        let added = added.map(|part| (part.name.clone(), part.path.clone()));
        let all: Vec<_> = left.chain(added).collect();
        self.settle_parts(&all).map(|_| ())
    }

    /// Returns the numbers of the parts that were different.
    fn settle_parts(&mut self, paths: &[(String, Path)]) -> Result<Vec<usize>> {
        let mut wanted = Vec::new();
        for (name, path) in paths {
            let text = self.given.get(name).map_or("", |file| file.text.as_str());
            let path = path.clone();
            wanted.push(Wanted { name, path, text });
        }
        let settled = settle(&self.text, self.source, &wanted)?;
        self.text = settled.text;
        self.checked += settled.checked;
        Ok(settled.changed.into_iter().collect())
    }

    fn add_json_parts(&mut self) -> Result<()> {
        let files = self.new_files();
        let mut new = Vec::new();
        let mut path = None;
        for (name, file) in &files {
            let (origin, key) = entry_for(self.plan, &self.given, name, false)?;
            path.get_or_insert(&origin.path);
            new.push(New {
                name,
                key,
                text: &file.text,
            });
        }
        let Some(path) = path else { return Ok(()) };
        let added = |problem: Problem| {
            let alone = new.iter().find_map(|part| {
                let result = add(&self.text, self.source, path, std::slice::from_ref(part));
                Some((part.name, result.err()?))
            });
            let (name, problem) = alone.unwrap_or(("", problem));
            problem.during(format!("the new file {name} cannot be added"))
        };
        let (text, checked) = add(&self.text, self.source, path, &new).map_err(added)?;
        let before = self.source.read_part(&self.text);
        let count = before
            .find(0, path)
            .map_or(0, |found| before.children(found.value).count());
        let steps = new.into_iter().enumerate().map(|(number, part)| {
            let step = part.key.map_or(Step::Index(count + number), Step::Key);
            (part.name, path.join(step), part.text.to_string())
        });
        let steps: Vec<_> = steps.collect();
        for (name, path, value) in steps {
            self.note_added(name, 0, path, value);
        }
        self.text = text;
        self.checked += checked;
        Ok(())
    }
}

/// A part and its place in the text.
struct Wanted<'w> {
    name: &'w str,
    path: Path,
    text: &'w str,
}

/// A new part. Without a key it is a list item.
struct New<'w> {
    name: &'w str,
    key: Option<String>,
    text: &'w str,
}

struct Settled {
    text: String,
    checked: Checked,
    /// The numbers of the parts that were different.
    changed: BTreeSet<usize>,
}

/// Changes the text until every part has the value and the comments of its file.
fn settle(text: &str, like: &Tree, wanted: &[Wanted]) -> Result<Settled> {
    /// A comment can move to another entry, or two changes need the same line.
    const MOST_ROUNDS: usize = 6;
    let trees = read_all(like, wanted.iter().map(|part| (part.name, part.text)))?;
    let places: Vec<Places> = trees.iter().map(Places::new).collect();
    let parts = places.iter().map(|places| JsonPart::whole(places).ok_or_else(no_way));
    let parts: Vec<JsonPart> = parts.collect::<Result<_>>()?;
    let mut settled = Settled {
        text: text.to_string(),
        checked: Checked::default(),
        changed: BTreeSet::new(),
    };
    for _ in 0..MOST_ROUNDS {
        let tree = like.read_part(&settled.text);
        let base = Places::new(&tree);
        let mut changes = Vec::new();
        for (number, (part, new)) in wanted.iter().zip(&parts).enumerate() {
            let found = tree.find(0, &part.path)?;
            let entry = base.entry_of(found.value).ok_or_else(no_way)?;
            let new_tree = trees.get(number).ok_or_else(no_way)?;
            let pair = Pair::new(&base, entry, new);
            let edits = pair.edits();
            if !edits.is_empty() {
                changes.push(Different {
                    number,
                    name: part.name,
                    range: pair.range,
                    old: entry.value,
                    new: new_tree,
                    edits,
                });
            }
        }
        if changes.is_empty() {
            break;
        }
        keep_apart(&mut changes);
        let (text, checked) = prove(&base, &changes).map_err(|problem| {
            let mut alone = changes.iter();
            let first = alone.find_map(|one| Some((one.name, prove(&base, std::slice::from_ref(one)).err()?)));
            match first {
                Some((name, problem)) => problem.during(format!("{name} cannot be put back")),
                None => problem,
            }
        })?;
        settled.changed.extend(changes.iter().map(|one| one.number));
        settled.checked += checked;
        settled.text = text;
    }
    Ok(settled)
}

/// A part that the text does not have yet.
struct Different<'d> {
    number: usize,
    name: &'d str,
    /// Where its old comments are.
    range: Span,
    old: NodeId,
    new: &'d Tree<'d>,
    /// In the order of the text, never empty.
    edits: Vec<Edit>,
}

/// Leaves changes out that need the same place as another one. They wait for the next round.
fn keep_apart(changes: &mut Vec<Different>) {
    let start = |one: &Different| one.edits.first().map(|edit| edit.span.start);
    changes.sort_by_key(start);
    let mut end = None;
    changes.retain(|one| {
        let is_free = start(one) >= end;
        if is_free {
            end = one.edits.last().map(|edit| edit.span.end);
        }
        is_free
    });
}

fn prove(base: &Places, chosen: &[Different]) -> Result<(String, Checked)> {
    let mut expected = Expected::like(base);
    let mut edits = Vec::new();
    for one in chosen {
        expected.replace(one.old, Item::whole(one.new));
        let gone = base.comments_between(one.range.start as usize, one.range.end as usize);
        expected.drop_comments(base, gone.iter().map(|comment| comment.span));
        expected.comments.extend(one.new.comment_texts());
        expected.areas.push(one.range);
        edits.extend(one.edits.iter().cloned());
    }
    expected.prove(base, &edits)
}

fn read_all<'w>(like: &Tree, files: impl Iterator<Item = (&'w str, &'w str)>) -> Result<Vec<Tree<'w>>> {
    let read = |(name, text): (&str, &'w str)| {
        let tree = like.read_part(text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text));
        tree.valid().map_err(|problem| problem.during(name))
    };
    files.map(read).collect()
}

/// An entry of the text and what its file has.
struct Pair<'a, 't> {
    base: &'a Places<'t>,
    entry: Entry,
    is_last: bool,
    /// Where its comments are.
    range: Span,
    old: JsonPart<'t>,
    new: &'a JsonPart<'a>,
}

impl<'a, 't> Pair<'a, 't> {
    fn new(base: &'a Places<'t>, entry: Entry, new: &'a JsonPart<'a>) -> Pair<'a, 't> {
        let entries = base.entries(entry.owner);
        let range = base.comment_range(&entries, entry.index);
        Pair {
            base,
            entry,
            is_last: entry.index + 1 == entries.len(),
            range,
            old: JsonPart::of(base, entry.value, range),
            new,
        }
    }

    /// In the order of the text.
    fn edits(&self) -> Vec<Edit> {
        let mut edits = self.above();
        let is_same = self.old.lines.len() == self.new.lines.len()
            && self
                .old
                .lines
                .iter()
                .zip(&self.new.lines)
                .all(|(old, new)| old.text == new.text);
        let value = value_text(self.base, &self.old, self.new);
        let last_line = value
            .rsplit(['\n', '\r'])
            .next()
            .filter(|line| line.len() < value.len());
        let margin = last_line.map_or(self.old.first_margin, |line| slice(line, 0, skip_blanks(line, 0)));
        let below = self.below(margin);
        if !is_same {
            edits.push(edit(self.old.value.start as usize, self.old.value.end as usize, value));
        }
        edits.extend(below);
        edits.sort_by_key(|edit| edit.span);
        edits
    }

    /// The indentation for a new line beside the entry.
    fn margin(&self) -> String {
        margin_beside(self.base, self.entry.start)
    }

    fn above(&self) -> Vec<Edit> {
        let (old, new) = (&self.old.above, &self.new.above);
        let is_same = |(old, new): &(&Remark, &Remark)| old.lines == new.lines;
        let mut first = old.iter().zip(new).take_while(is_same).count();
        if first == old.len() && first == new.len() {
            return Vec::new();
        }
        let rest = old.len().min(new.len()) - first;
        let last = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(rest)
            .take_while(is_same)
            .count();
        let (old_end, new_end) = (old.len() - last, new.len() - last);
        if let Some(edits) = self.in_place(old.get(first..old_end), new.get(first..new_end)) {
            return edits;
        }
        // a new comment goes above the key, so those behind the key cannot stay in front of it
        let above_key = old.partition_point(|remark| (remark.span.start as usize) < self.entry.start);
        if new_end > first {
            first = first.min(above_key);
        }
        let mut gone: Vec<Span> = old
            .get(first..old_end)
            .unwrap_or_default()
            .iter()
            .map(|remark| remark.span)
            .collect();
        let come = new.get(first..new_end).unwrap_or_default();
        if come.is_empty() {
            return removals(self.base, &gone);
        }
        let next = old.get(old_end).filter(|_| old_end < above_key);
        let at = next.map_or(self.entry.start, |next| next.span.start as usize);
        let text = self.base.text;
        let mut from = blanks_before(text, at);
        while let Some(place) = gone.iter().position(|span| span.end as usize == from) {
            from = blanks_before(text, gone.remove(place).start as usize);
        }
        let is_first = is_line_start(text, from) || from == text_start(text);
        let margin = if is_first {
            slice(text, from, skip_blanks(text, from)).to_string()
        } else {
            self.margin()
        };
        let newline = self.base.newline;
        let mut written = String::new();
        if !is_first {
            written.push_str(newline);
        }
        written.push_str(&margin);
        for remark in come {
            written.push_str(&remark.written(&margin, newline));
            written.push_str(newline);
            written.push_str(&margin);
        }
        let mut edits = removals(self.base, &gone);
        edits.push(edit(from, at, written));
        edits
    }

    /// `None` if the new comments do not fit where the old ones are.
    fn in_place(&self, old: Option<&[Remark]>, new: Option<&[Remark]>) -> Option<Vec<Edit>> {
        let (old, new) = (old?, new?);
        let text = self.base.text;
        let fits = |(old, new): (&Remark, &Remark)| !new.ends_line() || is_blank_line(text, old.span.end as usize);
        if old.len() != new.len() || !old.iter().zip(new).all(fits) {
            return None;
        }
        let pairs = old.iter().zip(new).filter(|(old, new)| old.lines != new.lines);
        let replaced = pairs.map(|(old, new)| {
            let (start, end) = (old.span.start as usize, old.span.end as usize);
            let written = new.written(self.base.blanks_of_line(start), self.base.newline);
            edit(start, end, written)
        });
        Some(replaced.collect())
    }

    fn below(&self, value_margin: &str) -> Vec<Edit> {
        let (old, new) = (&self.old.below, &self.new.below);
        if old.len() == new.len() && old.iter().zip(new).all(|(old, new)| old.lines == new.lines) {
            return Vec::new();
        }
        if let Some(edits) = self.in_place(Some(old), Some(new)) {
            return edits;
        }
        let (text, newline) = (self.base.text, self.base.newline);
        let start = self.old.value.end as usize;
        let comma = comma_after(self.base, start, self.base.end(self.entry.owner));
        let last = old.last().map_or(start, |remark| remark.span.end as usize);
        // a comment of the next entry can stand in front of the comma
        let comma = comma.filter(|comma| self.base.comments_between(last, *comma).is_empty());
        let end = comma.map_or(last, |comma| last.max(comma + 1));
        let comma = if comma.is_some() { "," } else { "" };
        let is_followed = !is_blank_line(text, end);
        if is_followed && new.iter().all(|remark| remark.is_beside && !remark.ends_line()) {
            // behind the comma they would belong to the next entry
            let written: String = new
                .iter()
                .map(|remark| format!(" {}", remark.written(value_margin, newline)))
                .collect();
            return vec![edit(start, end, written + comma)];
        }
        let margin = self.margin();
        let mut written = comma.to_string();
        push_below(&mut written, new, value_margin, &margin, newline, self.is_last);
        let needs_gap = !self.is_last && new.iter().any(|remark| !remark.is_beside);
        if !is_followed {
            if needs_gap && !is_blank_line(text, next_line(text, end)) {
                written.push_str(newline);
            }
            return vec![edit(start, end, written)];
        }
        written.push_str(&newline.repeat(1 + usize::from(needs_gap)));
        written.push_str(if self.is_last { self.old.first_margin } else { &margin });
        vec![edit(start, skip_blanks(text, end), written)]
    }
}

/// Comments directly below an entry belong to it if an empty line follows.
fn push_below(
    written: &mut String,
    below: &[Remark],
    value_margin: &str,
    margin: &str,
    newline: &str,
    keeps_blank_lines: bool,
) {
    for remark in below {
        if remark.is_beside {
            written.push(' ');
            written.push_str(&remark.written(value_margin, newline));
            continue;
        }
        let blank_lines = if keeps_blank_lines { remark.blank_lines } else { 0 };
        written.push_str(&newline.repeat(1 + blank_lines));
        written.push_str(margin);
        written.push_str(&remark.written(margin, newline));
    }
}

/// The new value with the indentation of the old one. Lines that are the same stay as they were.
fn value_text(base: &Places, old: &JsonPart, new: &JsonPart) -> String {
    let [old_lines, new_lines] = [old, new].map(|part| part.lines.get(1..).unwrap_or_default());
    let texts = |lines: &[Line]| lines.iter().map(|line| line.text.to_string()).collect::<Vec<_>>();
    let mut same = common(&texts(old_lines), &texts(new_lines)).into_iter().peekable();
    let margin = old.margin.filter(|_| new.margin.is_some()).unwrap_or(old.first_margin);
    let mut written = new.lines.first().map_or("", |line| line.whole).to_string();
    let mut line_break = old.lines.first().map_or("", |line| line.line_break);
    for (number, line) in new_lines.iter().enumerate() {
        written.push_str(if line_break.is_empty() {
            base.newline
        } else {
            line_break
        });
        let kept = same.next_if(|(_, new)| *new == number);
        match kept.and_then(|(old, _)| old_lines.get(old)) {
            Some(old) => {
                written.push_str(old.whole);
                line_break = old.line_break;
            }
            None => {
                written.push_str(if line.text.is_empty() { "" } else { margin });
                written.push_str(line.text);
                line_break = "";
            }
        }
    }
    written
}

/// Takes comments out, with their line if nothing else is on it.
fn removals(base: &Places, gone: &[Span]) -> Vec<Edit> {
    let text = base.text;
    let mut joined: Vec<Span> = Vec::new();
    for span in gone {
        match joined.last_mut() {
            Some(last) if skip_blanks(text, last.end as usize) == span.start as usize => last.end = span.end,
            _ => joined.push(*span),
        }
    }
    let removal = |span: Span| {
        let (start, end) = (span.start as usize, span.end as usize);
        let (before, after) = (blanks_before(text, start), skip_blanks(text, end));
        let is_followed = !is_blank_line(text, after);
        if is_first_on_line(text, start) && !is_followed {
            return edit(before, next_line(text, after), "");
        }
        if is_followed && !slice(text, after, text.len()).starts_with(',') {
            return edit(start, after, "");
        }
        edit(before, after, "")
    };
    joined.into_iter().map(removal).collect()
}

/// The indentation of the entry, or one step more than the line that it shares with others.
fn margin_beside(base: &Places, start: usize) -> String {
    let margin = base.blanks_of_line(start);
    if is_first_on_line(base.text, start) {
        return margin.to_string();
    }
    format!("{margin}{}", step(base))
}

/// How much deeper the first entry in the outermost brackets is.
fn step<'t>(base: &Places<'t>) -> &'t str {
    let outer = base.root(0).map_or("", |root| base.blanks_of_line(base.start(root)));
    let first = base
        .root(0)
        .and_then(|root| base.entries(root).first().map(|entry| entry.start));
    let first = first.filter(|start| is_first_on_line(base.text, *start));
    let step = first.and_then(|start| base.blanks_of_line(start).strip_prefix(outer));
    let step = step.filter(|step| !step.is_empty());
    step.unwrap_or(if base.text.contains("\n\t") { "\t" } else { "  " })
}

/// Adds one entry with its comments at the end of a map.
pub(crate) fn add_entry(text: &str, like: &Tree, map: &Path, name: &str, part: &str) -> Result<(String, Checked)> {
    let key = Some(name.to_string());
    add(text, like, map, &[New { name, key, text: part }])
}

/// Adds new parts at the end of a map or a list.
fn add(text: &str, like: &Tree, path: &Path, new: &[New]) -> Result<(String, Checked)> {
    let trees = read_all(like, new.iter().map(|part| (part.name, part.text)))?;
    let places: Vec<Places> = trees.iter().map(Places::new).collect();
    let parts = places.iter().map(|places| JsonPart::whole(places).ok_or_else(no_way));
    let parts: Vec<JsonPart> = parts.collect::<Result<_>>()?;
    let tree = like.read_part(text);
    let base = Places::new(&tree);
    let collection = tree.find(0, path)?.value;
    let mut expected = Expected::like(&base);
    for (part, tree) in new.iter().zip(&trees) {
        expected.add(collection, part.key.as_deref().map(Item::Key));
        expected.add(collection, [Item::whole(tree)]);
        expected.comments.extend(tree.comment_texts());
    }
    let inside = base.node(collection).span;
    let (start, close) = (inside.start as usize + 1, inside.end as usize - 1);
    let newline = base.newline;
    let entries = base.entries(collection);
    let Some(last) = entries.last() else {
        if !base.comments_between(start, close).is_empty() {
            let message = "the brackets are empty except for a comment, and it would become a part of the new file";
            let hint = "add the first entry to the text yourself, or move the comment in front of the brackets";
            return Err(Problem::new("comment-in-brackets", message, hint).at(tree.place_of(collection)));
        }
        let outer = base.blanks_of_line(start);
        let written = entries_text(new, &parts, &format!("{outer}{}", step(&base)), newline, "");
        return expected.prove(&base, &[edit(start, close, format!("{written}{newline}{outer}"))]);
    };
    let old = JsonPart::of(&base, last.value, base.comment_range(&entries, last.index));
    let value_end = base.end(last.value);
    let comma = comma_after(&base, value_end, base.end(collection));
    let at = old.below.last().map_or(value_end, |remark| remark.span.end as usize);
    let at = comma.map_or(at, |comma| at.max(comma + 1));
    let last_comma = if comma.is_some() { "," } else { "" };
    let has_own_line = is_first_on_line(base.text, last.start);
    let mut edits = Vec::new();
    if comma.is_none() {
        edits.push(edit(value_end, value_end, ","));
    }
    let mut written = String::new();
    if !has_own_line && old.below.is_empty() && !parts.iter().any(JsonPart::has_comments) {
        let margin = base.blanks_of_line(at);
        for (part, new) in parts.iter().zip(new) {
            written.push_str(if written.is_empty() { " " } else { ", " });
            written.push_str(&entry_text(new, part, margin, newline));
        }
        written.push_str(last_comma);
        edits.push(edit(at, at, written));
        return expected.prove(&base, &edits);
    }
    let margin = margin_beside(&base, last.start);
    let mut from = at;
    if old
        .below
        .iter()
        .any(|remark| !remark.is_beside && remark.blank_lines > 0)
    {
        // behind an empty line the comments would belong to the new entry
        let value_margin = base.blanks_of_line(value_end);
        push_below(&mut written, &old.below, value_margin, &margin, newline, false);
        written.insert(0, ',');
        edits.clear();
        from = value_end;
    }
    if old.below.iter().any(|remark| !remark.is_beside) {
        written.push_str(newline);
    }
    written.push_str(&entries_text(new, &parts, &margin, newline, last_comma));
    if !is_blank_line(base.text, at) {
        written.push_str(newline);
        written.push_str(base.blanks_of_line(at));
    }
    edits.push(edit(from, at, written));
    expected.prove(&base, &edits)
}

/// Each entry on a line of its own, with a line break in front.
fn entries_text(new: &[New], parts: &[JsonPart], margin: &str, newline: &str, last_comma: &str) -> String {
    let mut text = String::new();
    for (number, (part, new)) in parts.iter().zip(new).enumerate() {
        let is_last = number + 1 == parts.len();
        text.push_str(newline);
        for remark in &part.above {
            text.push_str(margin);
            text.push_str(&remark.written(margin, newline));
            text.push_str(newline);
        }
        text.push_str(margin);
        text.push_str(&entry_text(new, part, margin, newline));
        text.push_str(if is_last { last_comma } else { "," });
        let value_margin = part.lines.last().filter(|_| part.lines.len() > 1);
        let value_margin = value_margin.map_or("", |line| slice(line.text, 0, skip_blanks(line.text, 0)));
        push_below(
            &mut text,
            &part.below,
            &format!("{margin}{value_margin}"),
            margin,
            newline,
            is_last,
        );
        if !is_last && part.below.iter().any(|remark| !remark.is_beside) {
            text.push_str(newline);
        }
    }
    text
}

/// The key and the value.
fn entry_text(new: &New, part: &JsonPart, margin: &str, newline: &str) -> String {
    let mut text = new
        .key
        .as_deref()
        .map_or(String::new(), |key| format!("{}: ", json::string_for_file(key)));
    for (number, line) in part.lines.iter().enumerate() {
        if number > 0 {
            text.push_str(newline);
            text.push_str(if line.text.is_empty() { "" } else { margin });
        }
        text.push_str(line.text);
    }
    text
}
