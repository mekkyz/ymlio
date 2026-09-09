//! Cuts a part out of a text so that it is valid YAML on its own.

mod json;
mod pieces;
#[cfg(test)]
mod tests;

pub(crate) use json::{JsonPart, Line, Remark};
pub(crate) use pieces::{Piece, Pieces};

use crate::change::{Edit, apply};
use crate::entries::{Entry, Places, is_gap};
use crate::expected::{Aliases, Checked, Expected, Item, Source};
use crate::find::Found;
use crate::lines::{
    blanks_before, is_blank_line, is_line_start, is_mark, line_start_of_text, move_left, next_line, skip_blanks, slice,
};
use crate::path::Path;
use crate::problem::{Note, Problem, Result};
use crate::put::{Put, WAYS, Way, edit};
use crate::settings;
use crate::template;
use crate::text::{Span, break_length, listed, shown_name};
use crate::toml;
use crate::tree::{Comment, Kind, NodeId, Style, TokenKind, Tree};
use crate::write::parse_value;
use std::collections::{BTreeMap, HashMap, HashSet};

/// A part with everything needed to put it back.
#[derive(Clone, Debug)]
pub(crate) struct Cut<'t> {
    /// `None` for a document that is not in the tree.
    pub(crate) value: Option<NodeId>,
    pub(crate) pieces: Pieces<'t>,
    /// The text before any alias was expanded.
    pub(crate) with_aliases: String,
    pub(crate) text: String,
    pub(crate) notes: Vec<Note>,
    pub(crate) checked: Checked,
}

/// Limit for expanded aliases, on top of ten times the size of the text.
const MOST_WRITTEN: u64 = 10 << 20;

/// Expands each anchor only once, also when several parts need it.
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

    /// Refuses exploding aliases before the first part is cut.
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
        let place = self.places.tree.place_of(alias);
        let message = format!(
            "the aliases would become more than {} MiB if they were written out, so nothing is written",
            (MOST_WRITTEN + 10 * self.places.text.len() as u64) >> 20
        );
        Problem::new("too-large", message, "keep the anchors and their aliases in one part").at(place)
    }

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

    pub(crate) fn document(&mut self, number: usize) -> Result<Cut<'t>> {
        self.document_in(number, false)
    }

    /// Without `%` lines, so that the value can be placed in another text.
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

    /// An empty path means the whole document.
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
        let has_value = value.is_some() || !parse_value(&with_aliases, places.tree.syntax).documents().is_empty();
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
            let checked = expected.check(&parse_value(&with_aliases, places.tree.syntax))?;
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
        let notes = written.into_iter().map(|(name, (first, count))| {
            let in_places = if count == 1 {
                String::new()
            } else {
                format!(" in {count} places")
            };
            let name = shown_name(name);
            Note::new(format!(
                "the alias *{name} leads to another part, its value is written out in full{in_places}"
            ))
            .at(places.tree.place_of(first))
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
        problem
            .during("this value cannot be written as a text of its own without a change")
            .at(self.places.tree.place_of(value))
    }

    /// Expands the wanted aliases and proves the result.
    fn written_out(
        &mut self,
        text: &str,
        value: NodeId,
        is_wanted: impl Fn(NodeId) -> bool,
        expected: &Expected,
        // the first alias with this name, and how many there are
        written: &mut BTreeMap<&'t str, (NodeId, usize)>,
    ) -> Result<(String, Checked)> {
        let tree = parse_value(text, self.places.tree.syntax);
        let source = self.places.tree;
        if source.anchors().are_unused() {
            return Ok((text.to_string(), expected.check(&tree)?));
        }
        tree.check()?;
        let new = tree.first_root().into_iter().flat_map(|root| tree.aliases_below(root));
        let open: Vec<_> = source
            .aliases_below(value)
            .zip(new)
            .filter_map(|(old, new)| Some((old, source.anchors().target(old)?, new)))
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
                    // not every value can be written this way
                    first.or_else(|problem| {
                        if problem.code == "no-way" {
                            Put::new(&places, *new)
                                .edits(value, Way::InBraces)
                                .or_else(|_| Put::new(&places, *new).edits(value, Way::AsItIs))
                        } else {
                            Err(problem)
                        }
                    })
                })
                .collect();
            let result = edits.and_then(|edits| {
                let text = apply(text, &edits.concat())?;
                let tree = parse_value(&text, self.places.tree.syntax);
                let checked = expected.check(&tree)?;
                let is_empty = tree.documents().is_empty() && tree.comments().next().is_none();
                Ok((if is_empty { String::new() } else { text }, checked))
            });
            match result {
                Ok(result) => {
                    for (alias, ..) in &open {
                        written.entry(source.alias(*alias)).or_insert((*alias, 0)).1 += 1;
                    }
                    return Ok(result);
                }
                Err(problem) => first_problem = first_problem.or(Some(problem)),
            }
        }
        Err(first_problem.unwrap_or_else(unknown_part))
    }

    fn spend(&mut self, alias: NodeId, target: NodeId) -> Result<()> {
        let size = self.places.tree.anchors().size(target).bytes;
        self.budget = self
            .budget
            .checked_sub(size)
            .ok_or_else(|| self.too_large(alias, target))?;
        Ok(())
    }

    fn needed_anchors(&self, mut open: Vec<NodeId>) -> Result<HashSet<NodeId>> {
        let tree = self.places.tree;
        let mut wanted = HashSet::new();
        while let Some(target) = open.pop() {
            if self.values.contains_key(&target) || !wanted.insert(target) {
                continue;
            }
            let span = tree.node(target).outer();
            for alias in tree.aliases_below(target) {
                let inner = tree.resolve(alias)?;
                if tree.node(inner).outer().contains(span) || inner == target {
                    let message = format!(
                        "the anchor &{} contains itself, so it cannot be written out",
                        tree.alias(alias)
                    );
                    let place = tree.place_of(alias);
                    return Err(
                        Problem::new("endless-alias", message, "keep it in one part with all its aliases").at(place),
                    );
                }
                open.push(inner);
            }
        }
        Ok(wanted)
    }

    fn prepare(&mut self, open: Vec<NodeId>) -> Result<()> {
        let tree = self.places.tree;
        let mut wanted: Vec<_> = self.needed_anchors(open)?.into_iter().collect();
        // an anchor always ends before its aliases start
        wanted.sort_by_key(|target| tree.node(*target).span.end);
        for target in &wanted {
            self.spend(*target, *target)?;
        }
        for target in wanted {
            let text = self.copy(target)?;
            self.values.insert(target, text);
        }
        Ok(())
    }

    /// A second copy of a value: no anchors, aliases or comments.
    pub(crate) fn copy(&mut self, id: NodeId) -> Result<String> {
        let places = self.places;
        if places.node(id).style == Style::Empty && places.node(id).tag.is_none() {
            // the value was only an anchor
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

    /// Like [`Cutter::copy`], but with comments.
    pub(crate) fn shown(&mut self, id: NodeId) -> Result<(String, Checked)> {
        let places = self.places;
        self.budget = MOST_WRITTEN + 10 * places.text.len() as u64;
        let aliases: Vec<_> = places
            .tree
            .aliases_below(id)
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
            let is_key = around.is_some_and(|around| places.tree.entries(around).any(|(key, _)| key == node));
            edits.push(if is_alone && (places.is_in_brackets(node) || is_key) {
                // an item without any text would vanish, and many programs refuse an empty key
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
        edits.extend(places.tabs_before(id).into_iter().map(|span| {
            let line = slice(text, span.end as usize, text.len());
            let text = if is_mark(line) { " " } else { "" };
            Edit {
                span,
                text: text.into(),
            }
        }));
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

/// Merges adjacent removals, and takes trailing blanks along if the rest of the line is empty.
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
    /// Takes adjacent blanks along, or the whole line if nothing else is on it.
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

    /// A comment ends block text, so the empty lines below it go too. Otherwise they would join the text.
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

/// A value prepared for display.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shown {
    /// The YAML without surrounding comments. A one-line value has no trailing line break.
    pub text: String,
    /// The scalar as programs read it, `None` for a map or a list.
    pub single: Option<String>,
    /// How the text differs from the one in the file.
    pub notes: Vec<Note>,
}

impl Tree<'_> {
    /// The value at a path, with aliases and merge keys resolved.
    pub fn get(&self, document: usize, path: &Path) -> Result<Shown> {
        if self.dialect().is_some() {
            return toml::get(self, path);
        }
        if self.is_settings() {
            return settings::show(self, path);
        }
        let places = Places::new(self);
        let found = places.tree.find(document, path)?;
        template::check(&places, found.value, path)?;
        let target = self.resolve(found.value)?;
        let single = (self.node(target).kind == Kind::Scalar).then(|| self.value(target).into_owned());
        // nothing, or only an anchor
        let is_empty = self.node(target).style == Style::Empty && self.node(target).tag.is_none();
        let around = path.is_empty().then(|| note_around(&places, document, target));
        let mut notes: Vec<Note> = around.flatten().into_iter().collect();
        if self.is_template() || is_empty {
            let text = Cutter::new(&places).without(target, false);
            return Ok(Shown {
                text: one_line(text, &places, target),
                single,
                notes,
            });
        }
        let (text, _) = Cutter::new(&places).shown(target)?;
        notes.extend(note_about_aliases(self, target));
        Ok(Shown {
            text: one_line(text, &places, target),
            single,
            notes,
        })
    }
}

/// The aliases look as if they were gone, but only the shown text has their values.
fn note_about_aliases(tree: &Tree, value: NodeId) -> Option<Note> {
    const MOST_SHOWN: usize = 3;
    let first = tree.aliases_below(value).next()?;
    let mut names: Vec<String> = Vec::new();
    for alias in tree.aliases_below(value) {
        let name = format!("*{}", tree.alias(alias));
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let (word, verb) = if names.len() == 1 {
        ("alias", "is")
    } else {
        ("aliases", "are")
    };
    let names = listed(&names, MOST_SHOWN);
    let message = format!("the {word} {names} {verb} written out in full here, but not in the file");
    Some(Note::new(message).at(tree.place_of(first)))
}

/// The comments of a document that stand above or below its value.
fn note_around(places: &Places, document: usize, value: NodeId) -> Option<Note> {
    let region = places.region(document).span;
    let count = |start: usize, end: usize| places.comments_between(start, end).len();
    let above = count(region.start as usize, places.start(value));
    let below = count(places.end(value), region.end as usize);
    let (word, verb) = if above + below == 1 {
        ("comment", "is")
    } else {
        ("comments", "are")
    };
    let place = match (above, below) {
        (0, 0) => return None,
        (_, 0) => "at the top",
        (0, _) => "at the end",
        _ => "at the top and at the end",
    };
    Some(Note::new(format!("the {word} {place} {verb} left out here")))
}

fn one_line(text: String, places: &Places, id: NodeId) -> String {
    let is_block = matches!(places.node(id).style, Style::Block | Style::Literal | Style::Folded);
    if is_block {
        text
    } else {
        text.trim_end_matches(['\n', '\r']).to_string()
    }
}
