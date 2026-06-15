//! Sorts the entries of maps and lists. Each one moves with its lines and its comments.

use crate::change::{Action, Change, Edit};
use crate::editor::{Done, Editor, InDocument, notes_at_aliases, read_again};
use crate::entries::{Places, is_gap};
use crate::expected::Expected;
use crate::layout::{Fixed, Layout, Why, check_order, shown_comment, without_last_break};
use crate::lines::slice;
use crate::parser::template::find_actions;
use crate::path::Path;
use crate::problem::{Note, Problem, Result};
use crate::reader::{Meaning, read};
use crate::template;
use crate::text::{Place, Span, excerpt, listed};
use crate::toml;
use crate::tree::{Comment, Kind, NodeId, Token, TokenKind, Tree};
use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

/// The most keys that a message names.
const MOST_KEYS: usize = 8;

/// How to sort a list. A map is always sorted by its keys.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct SortOptions {
    /// Sort a list of maps by the value of this key.
    pub by: Option<Path>,
    /// Also sort a list of single values. Its order often has a meaning.
    pub values: bool,
}

impl Editor<'_> {
    /// Sorts the maps and lists at these paths, all of them or none. One can be inside of another one.
    pub fn sort(&mut self, places: &[(usize, Path)], options: &SortOptions) -> InDocument<&mut Self> {
        let mut rounds: BTreeMap<Reverse<usize>, Vec<&(usize, Path)>> = BTreeMap::new();
        for place in places {
            rounds.entry(Reverse(place.1.steps().len())).or_default().push(place);
        }
        for places in rounds.into_values() {
            if self.is_toml() {
                let places: Vec<_> = places.into_iter().cloned().collect();
                self.step_in_toml(&places, |text, _, path| toml::sort(text, path, options))?;
                continue;
            }
            self.step_in_documents(|text| sort(text, &places, options))?;
        }
        Ok(self)
    }
}

/// Rounded, and exact for a whole number.
#[derive(Clone, Copy)]
struct Number(f64, Option<i128>);

/// What an entry is sorted by.
pub(crate) struct Rank {
    /// Only for the value of a list, and only if it is a number.
    number: Option<Number>,
    pub(crate) text: String,
}

impl Rank {
    pub(crate) fn of_key(key: impl Into<String>) -> Rank {
        Rank {
            number: None,
            text: key.into(),
        }
    }

    fn of_value(tree: &Tree, id: NodeId) -> Rank {
        let meaning = if tree.is_toml() {
            read(&tree.raw(tree.node(id).span).replace('_', "")).yaml12
        } else {
            tree.reading(id).yaml12
        };
        let number = match meaning {
            Meaning::Integer(Some(number)) => Some(Number(number as f64, Some(number))),
            Meaning::Float(number) => Some(Number(number, None)),
            _ => None,
        };
        Rank {
            number,
            text: tree.value(id).into_owned(),
        }
    }

    /// Texts have the order of their characters, as yamllint wants it for keys. Numbers come before texts.
    pub(crate) fn compare(&self, other: &Rank) -> Ordering {
        let by_text = || self.text.cmp(&other.text);
        match (self.number, other.number) {
            (Some(one), Some(two)) => one.0.total_cmp(&two.0).then(one.1.cmp(&two.1)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => by_text(),
        }
    }
}

/// A map or a list in its new order.
struct Sorted {
    owner: NodeId,
    document: usize,
    path: Path,
    layout: Layout,
    ranks: Vec<Rank>,
    /// The old index of each entry.
    order: Vec<usize>,
    /// Entries that stay above another one, because it uses their anchor.
    kept: Vec<(usize, usize)>,
    blanks: Blanks,
}

/// Where the blank lines between the entries of a group go.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Blanks {
    Stay,
    /// With the entry above them.
    WithAbove,
    /// With the entry below them.
    WithBelow,
}

impl Blanks {
    fn next(self) -> Option<Blanks> {
        match self {
            Blanks::Stay => Some(Blanks::WithAbove),
            Blanks::WithAbove => Some(Blanks::WithBelow),
            Blanks::WithBelow => None,
        }
    }
}

fn sort(places: &Places, targets: &[&(usize, Path)], options: &SortOptions) -> InDocument<Done> {
    let mut all = Vec::new();
    let mut known = HashSet::new();
    for (document, path) in targets {
        let sorted = Sorted::of(places, *document, path, options).map_err(|problem| (*document, problem))?;
        if known.insert(sorted.owner) {
            all.push(sorted);
        }
    }
    let mut notes = Vec::new();
    for sorted in &all {
        notes.extend(sorted.note_about_groups(places));
        notes.extend(sorted.notes_about_anchors(places));
    }
    all.retain(|sorted| sorted.order.iter().enumerate().any(|(index, from)| index != *from));
    if all.is_empty() {
        return Ok(Done {
            text: places.text.to_string(),
            checked: Default::default(),
            changes: Vec::new(),
            notes,
        });
    }
    let edits = loop {
        let edits = |sorted: &Sorted| sorted.edits(places).map_err(|problem| (sorted.document, problem));
        let edits: Vec<Edit> = all.iter().map(edits).collect::<InDocument<Vec<_>>>()?.concat();
        let text = places.edited(&edits).map_err(|problem| (0, problem))?;
        let after = read_again(&text, places.tree.syntax);
        let after = Places::new(&after);
        let mut is_right = true;
        for sorted in &mut all {
            let Err(problem) = check_order(places, &after, sorted.owner, &sorted.order) else {
                continue;
            };
            is_right = false;
            let Some(next) = sorted.blanks.next() else {
                return Err((sorted.document, sorted.cannot(places, problem)));
            };
            sorted.blanks = next;
        }
        if is_right {
            break edits;
        }
    };
    let mut expected = Expected::like(places);
    for sorted in &all {
        expected.reorder(sorted.owner, sorted.order.clone());
    }
    let first = all.first().map_or(0, |sorted| sorted.document);
    let (text, checked) = expected.prove(places, &edits).map_err(|problem| (first, problem))?;
    for sorted in &all {
        notes.extend(sorted.notes(places));
    }
    let lists = all.iter().map(|sorted| sorted.owner);
    let lists: Vec<NodeId> = lists.filter(|owner| places.node(*owner).kind == Kind::List).collect();
    notes.extend(notes_at_aliases(places, &lists, None, "gets the new order too"));
    let change = |sorted: Sorted| Change {
        document: sorted.document,
        path: sorted.path,
        action: Action::Sort,
    };
    Ok(Done {
        text,
        checked,
        changes: all.into_iter().map(change).collect(),
        notes,
    })
}

impl Sorted {
    fn of(places: &Places, document: usize, path: &Path, options: &SortOptions) -> Result<Sorted> {
        let tree = places.tree;
        let owner = template::own_value(places, document, path)?.value;
        check_kind(places, owner, path, options)?;
        let ranks = match tree.node(owner).kind {
            Kind::Map => ranks_of_keys(places, owner, path)?,
            Kind::List if is_merged(places, owner) => {
                let message = format!(
                    "{} cannot be sorted: of the maps behind <<, the first one wins",
                    path.name()
                );
                return Err(Problem::new("wrong-sort", message, "").at(place_of_key(places, owner)));
            }
            _ => ranks_of_items(places, owner, path, options)?,
        };
        let layout = Layout::of(places, owner)?;
        check_actions(places, &layout)
            .map_err(|problem| problem.during(format!("{} cannot be sorted", path.name())))?;
        let needs = needs(places, &layout);
        let (mut order, mut kept) = (Vec::new(), Vec::new());
        for group in &layout.groups {
            let mut sorted: Vec<(usize, &Rank)> =
                ranks.iter().enumerate().skip(group.start).take(group.len()).collect();
            sorted.sort_by(|(_, one), (_, two)| one.compare(two));
            let sorted: Vec<usize> = sorted.into_iter().map(|(index, _)| index).collect();
            anchors_first(&sorted, group, &needs, &mut order, &mut kept);
        }
        check_blocks(places, &layout, &order, path)?;
        Ok(Sorted {
            owner,
            document,
            path: path.clone(),
            ranks,
            layout,
            order,
            kept,
            blanks: Blanks::Stay,
        })
    }

    /// One edit for each group that changes.
    fn edits(&self, places: &Places) -> Result<Vec<Edit>> {
        let is_changed = |group: &&Range<usize>| !self.old(group).iter().copied().eq((*group).clone());
        let edit = |group: &Range<usize>| {
            let part = |index: usize| self.layout.parts.get(index).copied().unwrap_or_default();
            let span = Span {
                start: part(group.start).start,
                end: part(group.end - 1).end,
            };
            let text = if self.layout.commas.is_some() {
                self.in_json(places, group)
            } else if places.is_flow(self.owner) {
                self.in_brackets(places, group, span.end)
            } else {
                self.lines(places, group, span)?
            };
            Ok(Edit { span, text })
        };
        self.layout.groups.iter().filter(is_changed).map(edit).collect()
    }

    /// The old indexes of the entries that are now in this group.
    fn old(&self, group: &Range<usize>) -> &[usize] {
        self.order.get(group.clone()).unwrap_or_default()
    }

    /// The last entry has a comma only if the old last one had one.
    fn in_json(&self, places: &Places, group: &Range<usize>) -> String {
        let commas = self.layout.commas.as_deref().unwrap_or_default();
        let has_last_comma = commas.last().is_some_and(Option::is_some);
        let mut text = String::new();
        for (index, from) in group.clone().zip(self.old(group)) {
            if index > group.start {
                text += self.blanks_above(places, group, index);
            }
            let has_comma = has_last_comma || index + 1 < commas.len();
            text += &self.layout.json_lines(places, *from, has_comma);
        }
        text
    }

    fn in_brackets(&self, places: &Places, group: &Range<usize>, end: u32) -> String {
        let mut text = String::new();
        for (index, from) in group.clone().zip(self.old(group)) {
            if index > group.start {
                text += self.layout.gap(places, index);
            }
            let part = self.layout.lines(places, *from).1;
            text += part;
            // {a:, b: 1} is unreadable for many programs
            let next = if index + 1 < group.end {
                self.layout.gap(places, index + 1)
            } else {
                slice(places.text, end as usize, places.text.len())
            };
            if part.ends_with(':') && !next.starts_with([' ', '\t', '\n', '\r']) {
                text += " ";
            }
        }
        text
    }

    fn lines(&self, places: &Places, group: &Range<usize>, span: Span) -> Result<String> {
        let old = self.old(group);
        let mut text = String::new();
        for (index, from) in group.clone().zip(old) {
            if index > group.start {
                text += self.blanks_above(places, group, index);
            }
            let (start, lines) = self.layout.lines(places, *from);
            let has_break = lines.ends_with(['\n', '\r']);
            let lines = start + lines;
            match self.layout.behind_dash.filter(|_| index == 0) {
                Some(column) => {
                    let (blanks, rest) = lines.split_at_checked(column).unwrap_or_default();
                    if !blanks.trim_start_matches(' ').is_empty() || rest.starts_with([' ', '#']) || rest.is_empty() {
                        let message = format!(
                            "the comment above {} would have to go to the line of the dash",
                            self.name(places, *from)
                        );
                        return Err(self.problem(places, *from, &message, "move the comment to another place first"));
                    }
                    text += rest;
                }
                None => text += &lines,
            }
            if !has_break {
                text += places.newline;
            }
        }
        let is_open = !slice(places.text, span.start as usize, span.end as usize).ends_with(['\n', '\r']);
        // a line break belongs to such a text
        let ends_with_text = |index: usize| {
            let value = self.layout.entries.get(index).map(|entry| entry.value);
            let last = value.and_then(|value| places.tree.below(value).last());
            last.is_some_and(|last| places.is_block_text(last))
        };
        let (last, now) = (group.end - 1, old.last().copied().unwrap_or_default());
        if is_open && last != now && (ends_with_text(last) || ends_with_text(now)) {
            let message = "the file has no line break at its end, and a text behind | or > would change";
            let hint = "add a line break at the end of the file first";
            return Err(self.problem(places, last, message, hint));
        }
        if is_open {
            text.truncate(without_last_break(&text).len());
        }
        Ok(text)
    }

    /// The blank lines above a place in the new text.
    fn blanks_above<'t>(&self, places: &Places<'t>, group: &Range<usize>, index: usize) -> &'t str {
        let old = |index: usize| self.order.get(index).copied().unwrap_or_default();
        // the entry at the other end of the group has none that could go with it
        let from = match self.blanks {
            Blanks::Stay => index,
            Blanks::WithAbove => match old(index - 1) + 1 {
                from if from == group.end => old(group.end - 1) + 1,
                from => from,
            },
            Blanks::WithBelow => match old(index) {
                from if from == group.start => old(group.start),
                from => from,
            },
        };
        self.layout.gap(places, from)
    }

    /// The value of an item can be a password.
    fn name(&self, places: &Places, index: usize) -> String {
        match self.layout.entries.get(index) {
            Some(item) if item.key.is_none() => {
                let start = u32::try_from(item.start).unwrap_or_default();
                format!("the item on line {}", places.true_line(start))
            }
            _ => excerpt(self.ranks.get(index).map_or("", |rank| &rank.text)),
        }
    }

    fn problem(&self, places: &Places, index: usize, reason: &str, hint: &str) -> Problem {
        let message = format!("{} cannot be sorted: {reason}", self.path.name());
        let entry = self.layout.entries.get(index);
        let problem = Problem::new("wrong-sort", message, hint);
        match entry {
            Some(entry) => problem.at(places.tree.place(u32::try_from(entry.start).unwrap_or_default())),
            None => problem,
        }
    }

    /// Why no place of the blank lines keeps every comment at its entry.
    fn cannot(&self, places: &Places, problem: Problem) -> Problem {
        let has_comment = |index: usize| {
            let part = self.layout.parts.get(index).copied().unwrap_or_default();
            let entry = self.layout.entries.get(index).map_or(0, |entry| entry.start);
            !places.comments_between(part.start as usize, entry).is_empty()
        };
        for fixed in &self.layout.fixed {
            let first = self.order.get(fixed.index).copied().unwrap_or(fixed.index);
            let what = match fixed.why {
                Why::Top => "the one at the top of the file",
                Why::Heading => "the heading above it",
                Why::End | Why::SwitchedOff => continue,
            };
            if first != fixed.index && has_comment(first) {
                let line = places.true_line(fixed.comment.end);
                let reason = format!("the comment above {} would touch {what}", self.name(places, first));
                return self.problem(
                    places,
                    first,
                    &reason,
                    &format!("add a blank line below line {line} first"),
                );
            }
        }
        let last = self.order.last().copied().unwrap_or_default();
        let end = self.layout.fixed.iter().find(|fixed| fixed.why == Why::End);
        let has_comment_below = |index: usize| {
            let part = self.layout.parts.get(index).map_or(0, |part| part.end as usize);
            let value = self
                .layout
                .entries
                .get(index)
                .map_or(part, |entry| places.end(entry.value));
            places
                .comments_between(value, part)
                .iter()
                .any(|comment| comment.has_own_line)
        };
        if let Some(end) = end.filter(|_| has_comment_below(last)) {
            let line = places.true_line(end.comment.start);
            let reason = format!(
                "the comment below {} would touch the one at the end",
                self.name(places, last)
            );
            return self.problem(
                places,
                last,
                &reason,
                &format!("add a blank line above line {line} first"),
            );
        }
        let entries = &self.layout.entries;
        if let Some(index) = entries.iter().position(|entry| places.keeps_empty_lines(entry.value)) {
            let reason = format!(
                "the blank lines below {} belong to its text behind |+ or >+",
                self.name(places, index)
            );
            return self.problem(places, index, &reason, "");
        }
        let above = self.layout.parts.first().map(|part| part.start as usize);
        let first_start = entries.first().map_or(0, |entry| entry.start);
        let is_deeper = |comment: &Comment| places.column(comment.span.start as usize) > places.column(first_start);
        if places
            .comments_between(above.unwrap_or(first_start), first_start)
            .iter()
            .any(is_deeper)
        {
            let reason = format!("the comment above {} is indented deeper", self.name(places, 0));
            let hint = "below another entry it would belong to that one, so give it the indentation of the entry first";
            return self.problem(places, 0, &reason, hint);
        }
        let at = problem.place.map(|place| place.offset);
        let index = entries
            .iter()
            .position(|entry| Some(entry.start) == at)
            .unwrap_or_default();
        let reason = format!(
            "{} or the entry next to it would get another comment",
            self.name(places, index)
        );
        self.problem(places, index, &reason, "put a blank line above the comment first")
    }

    /// Only if the entries are not in one order, because a part of them stays above another one.
    fn note_about_groups(&self, places: &Places) -> Option<Note> {
        let entries = &self.layout.entries;
        let is_merge = |index: usize| {
            let key = entries.get(index).and_then(|entry| entry.key);
            key.is_some_and(|key| places.tree.is_merge_key(key))
        };
        let groups = self.layout.groups.iter().filter(|group| !is_merge(group.start)).count();
        let ranks = self.order.iter().filter(|index| !is_merge(**index));
        let ranks: Vec<&Rank> = ranks.filter_map(|index| self.ranks.get(*index)).collect();
        let is_right = |pair: &[&Rank]| match pair {
            [one, two] => one.compare(two) != Ordering::Greater,
            _ => true,
        };
        if groups < 2 || ranks.windows(2).all(is_right) {
            return None;
        }
        let what = if self.layout.groups.iter().any(|group| is_merge(group.start)) {
            "a comment or a merge key"
        } else {
            "a comment"
        };
        let message = format!(
            "{} has {groups} parts with {what} between them, and each part is sorted on its own",
            self.path.name()
        );
        Some(Note::new(message).at(place_of_key(places, self.owner)))
    }

    fn notes(&self, places: &Places) -> Vec<Note> {
        let tree = places.tree;
        let mut notes = Vec::new();
        let mut places_now = vec![0; self.order.len()];
        for (index, from) in self.order.iter().enumerate() {
            if let Some(now) = places_now.get_mut(*from) {
                *now = index;
            }
        }
        for Fixed { comment, index, why } in &self.layout.fixed {
            let now = self.order.get(*index).copied().unwrap_or(*index);
            let below = places_now.get(*index).and_then(|now| self.order.get(now + 1));
            let next = Some(index + 1).filter(|next| *next < self.order.len());
            let is_same = match why {
                Why::SwitchedOff => below.copied() == next,
                _ => now == *index,
            };
            if is_same {
                continue;
            }
            let text = shown_comment(tree.raw(*comment));
            let (before, now) = (self.name(places, *index), self.name(places, now));
            let message = match why {
                Why::Top => {
                    let what = if self.document == 0 { "file" } else { "document" };
                    format!("the comment at the top stays, because it can be about the whole {what}")
                }
                Why::Heading => format!("{text} stays as a heading, it was above {before} and is now above {now}"),
                Why::End => format!("{text} stays at the end, it was below {before} and is now below {now}"),
                Why::SwitchedOff => format!("{text} counts as switched off and goes with {before}"),
            };
            notes.push(Note::new(message).at(tree.place(comment.start)));
        }
        notes
    }

    /// Also if nothing changes, because the entries are not in order then.
    fn notes_about_anchors(&self, places: &Places) -> Vec<Note> {
        let tree = places.tree;
        let mut notes = Vec::new();
        for (above, below) in &self.kept {
            let entry = self.layout.entries.get(*above);
            let place = entry.map(|entry| tree.place(u32::try_from(entry.start).unwrap_or_default()));
            let message = format!(
                "{} stays above {}, because an anchor in it is used there",
                self.name(places, *above),
                self.name(places, *below)
            );
            let note = Note::new(message);
            notes.push(place.map_or(note.clone(), |place| note.at(place)));
        }
        notes
    }
}

/// True if the list stands behind `<<`, itself or as an alias.
fn is_merged(places: &Places, list: NodeId) -> bool {
    let tree = places.tree;
    let is_behind_merge = |id: NodeId| {
        let key = places.entry_of(id).and_then(|entry| entry.key);
        key.is_some_and(|key| tree.is_merge_key(key))
    };
    let mut aliases = tree.roots().flat_map(|root| tree.aliases_below(root));
    is_behind_merge(list) || aliases.any(|alias| tree.anchors().target(alias) == Some(list) && is_behind_merge(alias))
}

/// The place of its key or its dash, which can be some lines above it.
fn place_of_key(places: &Places, id: NodeId) -> Place {
    let start = places.entry_of(id).map(|entry| entry.start);
    let start = start.and_then(|start| u32::try_from(start).ok());
    places.tree.place(start.unwrap_or(places.node(id).span.start))
}

fn ranks_of_keys(places: &Places, map: NodeId, path: &Path) -> Result<Vec<Rank>> {
    let tree = places.tree;
    let (mut known, mut known11) = (HashMap::new(), HashMap::new());
    let mut ranks = Vec::new();
    for (key, _) in tree.entries(map) {
        let node = tree.node(tree.resolve(key)?);
        if node.kind != Kind::Scalar || node.has_action {
            let message = format!("{} cannot be sorted: one of its keys is not a simple name", path.name());
            return Err(Problem::new("wrong-sort", message, "").at(tree.place_of(key)));
        }
        let text = tree.value(tree.resolve(key)?).into_owned();
        if let Some(first) = known.insert(text.clone(), key).filter(|_| !tree.is_merge_key(key)) {
            return Err(tree.double_key_problem(&format!("the key {}", excerpt(&text)), first, key));
        }
        // such as yes and on, and programs take the last one
        if let Some(value) = value_in_yaml11(tree, tree.resolve(key)?)
            && let Some(other) = known11.insert(value, text.clone())
        {
            let message = format!(
                "{} cannot be sorted: programs with YAML 1.1 read {} and {} as the same key",
                path.name(),
                excerpt(&other),
                excerpt(&text)
            );
            return Err(Problem::new("wrong-sort", message, "write one of them in quotes").at(tree.place_of(key)));
        }
        ranks.push(Rank::of_key(text));
    }
    Ok(ranks)
}

/// A key that is no text for programs with YAML 1.1, where true is also 1.
fn value_in_yaml11(tree: &Tree, key: NodeId) -> Option<i128> {
    match tree.reading(key).yaml11 {
        Meaning::Boolean(value) => Some(i128::from(value)),
        Meaning::Integer(value) => value,
        _ => None,
    }
}

/// Only maps and lists have an order, and only a list has items with a key that can decide.
pub(crate) fn check_kind(places: &Places, id: NodeId, path: &Path, options: &SortOptions) -> Result<()> {
    let name = path.name();
    let (message, hint) = match places.tree.node(id).kind {
        Kind::Map if options.by.is_some() => (
            format!("{name} is a map, and only a list is sorted by a key of its items"),
            "leave out --by, then its own keys are sorted",
        ),
        Kind::Map | Kind::List => return Ok(()),
        _ => {
            let what = places.tree.describe(id);
            let message = format!("{name} is {what}, and only a map or a list can be sorted");
            (message, "")
        }
    };
    Err(Problem::new("wrong-sort", message, hint).at(place_of_key(places, id)))
}

pub(crate) fn ranks_of_items(places: &Places, list: NodeId, path: &Path, options: &SortOptions) -> Result<Vec<Rank>> {
    let tree = places.tree;
    let items: Vec<NodeId> = tree
        .children(list)
        .map(|item| tree.resolve(item))
        .collect::<Result<_>>()?;
    let is = |kind: Kind| items.iter().all(|item| tree.node(*item).kind == kind);
    let wrong = |code, reason: String, at: NodeId| {
        Err(Problem::new(code, format!("{} {reason}", path.name()), "").at(place_of_key(places, at)))
    };
    if items.len() < 2 {
        // nothing to decide
        return Ok(items.into_iter().map(|item| Rank::of_value(tree, item)).collect());
    }
    if let Some(by) = &options.by {
        let mut ranks = Vec::new();
        for item in items.iter().copied() {
            let mut here = item;
            for step in by.steps() {
                let found = tree.child(here, step).and_then(|found| tree.resolve(found.value));
                here = match found {
                    Ok(value) => value,
                    Err(problem) if problem.code == "double-key" => return Err(problem),
                    Err(_) => {
                        let message = format!("{} cannot be sorted: an item has no {by}", path.name());
                        let hint = in_all(&keys_of_all(tree, &items));
                        return Err(Problem::new("wrong-sort", message, hint).at(place_of_key(places, item)));
                    }
                };
            }
            if tree.node(here).kind != Kind::Scalar || tree.node(here).has_action {
                return wrong(
                    "wrong-sort",
                    format!("cannot be sorted: {by} is not a single value in an item"),
                    here,
                );
            }
            ranks.push(Rank::of_value(tree, here));
        }
        return Ok(ranks);
    }
    if is(Kind::Scalar) {
        if !options.values {
            let reason = "is a list of single values, and their order can have a meaning".to_string();
            return wrong("list-of-values", reason, list);
        }
        return Ok(items.into_iter().map(|item| Rank::of_value(tree, item)).collect());
    }
    if is(Kind::Map) {
        let have = in_all(&keys_of_all(tree, &items));
        return wrong(
            "list-of-maps",
            format!("is a list of maps, and a key has to decide: {have}"),
            list,
        );
    }
    wrong(
        "wrong-sort",
        "cannot be sorted: its items are not all maps or all single values".into(),
        list,
    )
}

fn in_all(keys: &[String]) -> String {
    if keys.is_empty() {
        return "no key is a single value in all of them".into();
    }
    format!("all of them have {}", listed(keys, MOST_KEYS))
}

/// The keys with a single value in every item.
fn keys_of_all(tree: &Tree, items: &[NodeId]) -> Vec<String> {
    let keys = |item: NodeId| {
        let single = tree.entries(item).filter(|(key, value)| {
            let is_single = |id: NodeId| tree.resolve(id).is_ok_and(|id| tree.node(id).kind == Kind::Scalar);
            is_single(*key) && is_single(*value) && !tree.is_merge_key(*key)
        });
        single
            .filter_map(|(key, _)| Some(tree.value(tree.resolve(key).ok()?).into_owned()))
            .collect::<Vec<_>>()
    };
    let Some((first, rest)) = items.split_first() else {
        return Vec::new();
    };
    let rest: Vec<HashSet<String>> = rest.iter().map(|item| keys(*item).into_iter().collect()).collect();
    keys(*first)
        .into_iter()
        .filter(|key| rest.iter().all(|other| other.contains(key)))
        .collect()
}

/// The lines of a template can depend on the ones around them.
pub(crate) fn check_actions(places: &Places, layout: &Layout) -> Result<()> {
    let tree = places.tree;
    let (Some(first), Some(last)) = (layout.parts.first(), layout.parts.last()) else {
        return Ok(());
    };
    if !tree.is_template() {
        return Ok(());
    }
    let tokens = tree.tokens();
    // an action above or below can be a part of an entry too, such as {{- toYaml .Values.labels | nindent 4 }}
    let count = tokens.partition_point(|token| token.span.end <= first.start);
    let above = tokens.get(..count).unwrap_or_default().iter().rev();
    let above = above.take_while(|token| is_gap(token.kind)).last();
    let count = tokens.partition_point(|token| token.span.start < last.end);
    let below = tokens.get(count..).unwrap_or_default().iter();
    let below = below.take_while(|token| is_gap(token.kind)).last();
    let area = Span {
        start: above.map_or(first.start, |token| token.span.start),
        end: below.map_or(last.end, |token| token.span.end),
    };
    let is_inside = |token: &&Token| token.kind == TokenKind::Template && area.contains(token.span);
    let line = tokens.iter().find(is_inside).map(|token| token.span.start);
    let actions = find_actions(slice(places.text, area.start as usize, area.end as usize).as_bytes());
    let Some(start) = line.or(actions.first().map(|action| area.start + action.start)) else {
        return Ok(());
    };
    let message = "in a template, lines with {{ }} can depend on their place";
    Err(Problem::new("template-action", message, "move the lines in an editor").at(tree.place(start)))
}

/// A file that is also valid YAML can have actions in comments and texts. Half of a condition or a loop must not move, and
/// a variable is set for the lines below.
fn check_blocks(places: &Places, layout: &Layout, order: &[usize], path: &Path) -> Result<()> {
    if !places.text.contains("{{") && !places.text.contains("{%") {
        return Ok(());
    }
    let actions = find_actions(places.text.as_bytes());
    let is_changed = |group: &&Range<usize>| {
        !order
            .get((*group).clone())
            .unwrap_or_default()
            .iter()
            .copied()
            .eq((*group).clone())
    };
    for index in layout.groups.iter().filter(is_changed).cloned().flatten() {
        let part = layout.parts.get(index).copied().unwrap_or_default();
        let half = template::half_of_block(places, &actions, (part.start as usize, part.end as usize));
        let sets = |action: &&Span| {
            part.contains(**action) && template::part_of_block(places.tree.raw(**action)) == Some(template::Part::Sets)
        };
        let (action, what) = match (half, actions.iter().find(sets)) {
            (Some(action), _) => (
                action,
                "belongs to a condition or a loop that is not only about one entry",
            ),
            (None, Some(action)) => (*action, "sets a variable, and the entries below can use it"),
            (None, None) => continue,
        };
        let line = places.true_line(action.start);
        let message = format!(
            "{} cannot be sorted: the template action on line {line} {what}",
            path.name()
        );
        return Err(Problem::new("template-action", message, "").at(places.tree.place(action.start)));
    }
    Ok(())
}

/// The entries with an anchor that another entry of the same map or list uses, by the index of that one.
fn needs(places: &Places, layout: &Layout) -> HashMap<usize, Vec<usize>> {
    let tree = places.tree;
    let mut needs: HashMap<usize, Vec<usize>> = HashMap::new();
    if tree.anchors().are_unused() {
        return needs;
    }
    let first = |index: usize| layout.entries.get(index).map(|entry| entry.key.unwrap_or(entry.value));
    let start = first(0);
    // nodes are numbered in source order
    let entry_of = |node: NodeId| {
        layout
            .entries
            .partition_point(|entry| entry.key.unwrap_or(entry.value) <= node)
            .checked_sub(1)
    };
    for (index, entry) in layout.entries.iter().enumerate() {
        let nodes = entry
            .key
            .into_iter()
            .flat_map(|key| tree.below(key))
            .chain(tree.below(entry.value));
        for target in nodes.filter_map(|node| tree.anchors().target(node)) {
            let above = entry_of(target).filter(|above| start.is_some_and(|start| start <= target) && *above != index);
            if let Some(above) = above {
                needs.entry(index).or_default().push(above);
            }
        }
    }
    needs
}

/// Adds the entries of a group. An entry with an anchor goes above the first one that uses it.
fn anchors_first(
    sorted: &[usize],
    group: &Range<usize>,
    needs: &HashMap<usize, Vec<usize>>,
    order: &mut Vec<usize>,
    kept: &mut Vec<(usize, usize)>,
) {
    let place: HashMap<usize, usize> = sorted
        .iter()
        .enumerate()
        .map(|(place, index)| (*index, place))
        .collect();
    let mut done = HashSet::new();
    for index in sorted {
        let mut open = vec![*index];
        while let Some(index) = open.last().copied() {
            if done.contains(&index) {
                open.pop();
                continue;
            }
            let needed = needs.get(&index).map(Vec::as_slice).unwrap_or_default().iter();
            let missing = needed.filter(|above| group.contains(above) && !done.contains(*above));
            if let Some(above) = missing.min_by_key(|above| place.get(above)) {
                kept.push((*above, index));
                open.push(*above);
            } else {
                done.insert(index);
                order.push(index);
                open.pop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn sorted(text: &str, path: &str, options: &SortOptions) -> InDocument<(String, Vec<String>)> {
        let tree = parse(text);
        let mut editor = Editor::new(&tree).map_err(|problem| (0, problem))?;
        editor.sort(&[(0, path.parse().unwrap())], options)?;
        let changed = editor.finish().map_err(|problem| (0, problem))?;
        Ok((changed.text, changed.notes.iter().map(ToString::to_string).collect()))
    }

    /// The new text. A second time nothing changes.
    fn sort_twice(text: &str, path: &str, options: &SortOptions) -> (String, Vec<String>) {
        let (once, notes) = sorted(text, path, options)
            .map_err(|(_, problem)| format!("{text}: {problem}"))
            .unwrap();
        assert_eq!(sorted(&once, path, options).unwrap().0, once);
        (once, notes)
    }

    #[test]
    fn entries_move_with_their_comments() {
        for (text, path, expected) in [
            ("b: 1 # b\n# a\na: 2\nB: 3\n", "", "B: 3\n# a\na: 2\nb: 1 # b\n"),
            (
                "s:\n  b:\n    - 1\n\n  a: |\n    x\nz: 1\n",
                "s",
                "s:\n  a: |\n    x\n\n  b:\n    - 1\nz: 1\n",
            ),
            (
                "web10: 1\nweb2: 1\n\"web1\": 1\n",
                "",
                "\"web1\": 1\nweb10: 1\nweb2: 1\n",
            ),
            ("x: {b: 1, a: [1, 2], }\n", "x", "x: {a: [1, 2], b: 1, }\n"),
            (
                "{\n  \"b\": 1,\n  \"a\": {\n    \"x\": 1\n  }\n}\n",
                "",
                "{\n  \"a\": {\n    \"x\": 1\n  },\n  \"b\": 1\n}\n",
            ),
            ("- b: 1 # b\n  a: 2\n", "[0]", "- a: 2\n  b: 1 # b\n"),
            ("b: 1\r\na: 2", "", "a: 2\r\nb: 1"),
            // the blank line below a comment goes with it
            ("b: 1\n# b\n\na: 2\nc: 1\n", "", "a: 2\nb: 1\n# b\n\nc: 1\n"),
        ] {
            assert_eq!(sort_twice(text, path, &SortOptions::default()).0, expected, "{text}");
        }
    }

    #[test]
    fn lists_need_to_say_what_decides() {
        let by = |path: &str| SortOptions {
            by: Some(path.parse().unwrap()),
            values: false,
        };
        let values = SortOptions { by: None, values: true };
        let maps = "- name: b\n  port: 80\n# a\n- {name: a, port: 443}\n- name: c\n  port: 9\n";
        for (text, options, expected) in [
            (
                maps,
                by("name"),
                "# a\n- {name: a, port: 443}\n- name: b\n  port: 80\n- name: c\n  port: 9\n",
            ),
            (
                maps,
                by("port"),
                "- name: c\n  port: 9\n- name: b\n  port: 80\n# a\n- {name: a, port: 443}\n",
            ),
            ("- m: {n: b}\n- m: {n: a}\n", by("m.n"), "- m: {n: a}\n- m: {n: b}\n"),
            ("[b, 10, 9, \"9\", a]\n", values.clone(), "[9, 10, \"9\", a, b]\n"),
            ("- {b: 1, a: 1}\n", SortOptions::default(), "- {b: 1, a: 1}\n"),
        ] {
            assert_eq!(sort_twice(text, "", &options).0, expected, "{text}");
        }
        for (text, options, code, message) in [
            (
                maps,
                SortOptions::default(),
                "list-of-maps",
                "all of them have name, port",
            ),
            (maps, values.clone(), "list-of-maps", "all of them have name, port"),
            (maps, by("nam"), "wrong-sort", "an item has no nam"),
            (
                "[b, a]\n",
                SortOptions::default(),
                "list-of-values",
                "can have a meaning",
            ),
            (
                "[b, {a: 1}]\n",
                values.clone(),
                "wrong-sort",
                "not all maps or all single values",
            ),
            ("{b: 1, a: 1}\n", by("name"), "wrong-sort", "is a map"),
            ("text\n", values, "wrong-sort", "is a single value"),
        ] {
            let (_, problem) = sorted(text, "", &options).unwrap_err();
            assert!(
                problem.code == code && problem.message.contains(message),
                "{text}: {problem}"
            );
        }
    }

    #[test]
    fn borders_and_anchors_stay_and_notes_say_so() {
        for (text, path, expected, notes) in [
            (
                "z: 1\n\n# x\nb: 1\na: 2\n",
                "",
                "z: 1\n\n# x\na: 2\nb: 1\n",
                "stays as a heading, it was above",
            ),
            (
                "s:\n  b: 1\n  a: 2\n  # x: 3\n",
                "s",
                "s:\n  a: 2\n  b: 1\n  # x: 3\n",
                "stays at the end, it was below",
            ),
            (
                "# x\nb: 1\na: 2\n",
                "",
                "# x\na: 2\nb: 1\n",
                "the comment at the top stays",
            ),
            (
                "c: 1\nb: 1\n\n# x\n\na: 2\n",
                "",
                "b: 1\nc: 1\n\n# x\n\na: 2\n",
                "2 parts with a comment between",
            ),
            (
                "d: 1\nx: &x {k: 1}\nb: 1\na: *x\n",
                "",
                "x: &x {k: 1}\na: *x\nb: 1\nd: 1\n",
                "stays above",
            ),
            (
                "x: &x {k: 1}\ns:\n  c: 1\n  b: 1\n  <<: *x\n  a: 1\n",
                "s",
                "x: &x {k: 1}\ns:\n  b: 1\n  c: 1\n  <<: *x\n  a: 1\n",
                "a comment or a merge key",
            ),
        ] {
            let (text, found) = sort_twice(text, path, &SortOptions::default());
            assert_eq!(text, expected);
            assert!(found.join("\n").contains(notes), "{found:?}");
        }
    }

    /// Each of these was wrong once, without a word.
    #[test]
    fn switched_off_lines_and_headings_keep_their_entry() {
        for (text, path, expected, note) in [
            // a line that belongs to the last entry, one beside it, and one in a list at the column of its key
            (
                "s:\n  b:\n  a:\n    x: 1\n#    y: 1\nz: 1\n",
                "s",
                "s:\n  a:\n    x: 1\n#    y: 1\n  b:\nz: 1\n",
                "\"#    y: ...\" counts as switched off and goes with \"a\"",
            ),
            (
                "s:\n  b:\n  a: 1\n#  c: 1\nz: 1\n",
                "s",
                "s:\n  a: 1\n  b:\n#  c: 1\nz: 1\n",
                "\"#  c: ...\" stays at the end, it was below \"a\"",
            ),
            (
                "z:\n- y\n# - x\n#   more: 1\nb: 1\n",
                "",
                "b: 1\nz:\n- y\n# - x\n#   more: 1\n",
                "\"# - ...\" counts as switched off and goes with \"z\"",
            ),
            // the blank line belongs to the text above
            (
                "b: |+\n  x\n\n# y\nd: 1\nc: 1\n",
                "",
                "b: |+\n  x\n\n# y\nc: 1\nd: 1\n",
                "\"# y\" stays as a heading",
            ),
            // the first heading has no blank line above it
            (
                "s:\n  # x\n  d: 1\n  c: 1\n\n  # y\n  b: 1\n  a: 1\n",
                "s",
                "s:\n  # x\n  c: 1\n  d: 1\n\n  # y\n  a: 1\n  b: 1\n",
                "\"# x\" stays as a heading",
            ),
            (
                "---\n# x\nb: 1\na: 1\n",
                "",
                "---\n# x\na: 1\nb: 1\n",
                "the comment at the top stays",
            ),
            ("x: &x 1\na: *x\n", "", "x: &x 1\na: *x\n", "\"x\" stays above \"a\""),
        ] {
            let (text, notes) = sort_twice(text, path, &SortOptions::default());
            assert_eq!(text, expected);
            assert!(notes.join("\n").contains(note), "{notes:?}");
        }
        // the lines below a switched-off one belong to it
        let block = "#    c: >\n#      run now\n#    \"d e\": 1\n";
        let text = format!("z:\n  x: 1\n{block}b: 1\n");
        assert_eq!(
            sort_twice(&text, "", &SortOptions::default()).0,
            format!("b: 1\nz:\n  x: 1\n{block}")
        );
        // an explanation is no switched-off line
        let text = "z:\n  x: 1\n# Options:\n#   y: 1\nb: 1\n";
        assert_eq!(
            sort_twice(text, "", &SortOptions::default()).0,
            "# Options:\n#   y: 1\nb: 1\nz:\n  x: 1\n"
        );
        let mixed = sort_twice("b: 1\r\na: 2\nc: 3\n", "", &SortOptions::default());
        assert_eq!(mixed.0, "a: 2\nb: 1\r\nc: 3\n");
        let large = sort_twice(
            "[9007199254740993, 9007199254740992, 9007199254740992.0]\n",
            "",
            &SortOptions { by: None, values: true },
        );
        assert_eq!(large.0, "[9007199254740992.0, 9007199254740992, 9007199254740993]\n");
    }

    #[test]
    fn unclear_cases_stop() {
        for (text, path, message) in [
            (
                "# x\nb: 1\n# a\na: 2\n",
                "",
                "would touch the one at the top of the file",
            ),
            (
                "- b: 1\n  # a\n  a: 2\n",
                "[0]",
                "would have to go to the line of the dash",
            ),
            (
                "s:\n    # x\n  b: |2- # a+b\n    x\n  a: 1\n",
                "s",
                "the comment above \"b\" is indented deeper",
            ),
            ("b: 1\na: |\n  x", "", "the file has no line break at its end"),
            ("b: |\n  x\na: 1", "", "the file has no line break at its end"),
            ("a: 1\nb: 1\na: 2\n", "", "appears twice, on line 1 and on line 3"),
            ("b: 1\n? [a]\n: 1\n", "", "one of its keys is not a simple name"),
            ("x: &x {b: 1, a: 1}\ny: *x\n", "y.b", "comes from the alias"),
            ("{{- if .x }}\nb: 1\n{{- end }}\na: 2\n", "", "in a template"),
            (
                "m:\n  b: 1\n  a:\n    x: 1\n    {{- toYaml .y | nindent 4 }}\n",
                "m",
                "in a template",
            ),
            ("{{/* b */}}\nb: 1\na: 2\n", "", "in a template"),
            ("yes: 1\non: 2\n", "", "read \"yes\" and \"on\" as the same key"),
            ("a: &x 1\nc: *x\nb: &x 2\n", "", "would get another value"),
        ] {
            let (_, problem) = sorted(text, path, &SortOptions::default()).unwrap_err();
            assert!(problem.message.contains(message), "{text}: {problem}");
        }
    }

    #[test]
    fn entries_stay_in_their_condition() {
        let values = SortOptions { by: None, values: true };
        for (text, line) in [
            (
                "env:\n  LOG: info\n  # {% if debug %}\n  DEBUG: \"1\"\n  # {% endif %}\n  PORT: \"80\"\n",
                "on line 3 belongs to a condition",
            ),
            (
                "env:\n  LOG: info\n  DEBUG: 1 # {{- if .x }}\n  # {{- end }}\n  PORT: 80\n",
                "on line 3 belongs to a condition",
            ),
            (
                "env:\n  - --b\n    {{- if .Values.x }}\n  - --a\n    {{- end }}\n  - --c\n",
                "on line 3 belongs to a condition",
            ),
            (
                "env:\n  # {% set x = 1 %}\n  b: 1\n  a: \"{{ x }}\"\n",
                "on line 2 sets a variable",
            ),
        ] {
            let (_, problem) = sorted(text, "env", &values).unwrap_err();
            assert!(
                problem.code == "template-action" && problem.message.contains(line),
                "{text}: {problem}"
            );
        }
        // a whole condition goes with its entry, and entries between two halves stay there
        for (text, expected) in [
            (
                "env:\n  b: \"{% if x %}1{% endif %}\"\n  a: \"{{ y }}\"\n",
                "env:\n  a: \"{{ y }}\"\n  b: \"{% if x %}1{% endif %}\"\n",
            ),
            (
                "env:\n  c: 1\n\n  # {% if x %}\n\n  b: 1\n  a: 1\n\n  # {% endif %}\n",
                "env:\n  c: 1\n\n  # {% if x %}\n\n  a: 1\n  b: 1\n\n  # {% endif %}\n",
            ),
            (
                "env:\n  # {% if x %}\n  a: 1\n  # {% endif %}\n  b: 1\n",
                "env:\n  # {% if x %}\n  a: 1\n  # {% endif %}\n  b: 1\n",
            ),
        ] {
            assert_eq!(sort_twice(text, "env", &values).0, expected);
        }
    }

    #[test]
    fn the_order_of_a_list_can_count_in_other_places() {
        let values = SortOptions { by: None, values: true };
        let (text, notes) = sort_twice(
            "a: &a\n  m: {d: 1, c: 1}\n  l: [2, 1]\nb: *a\nc: {<<: *a}\n",
            "a.l",
            &values,
        );
        assert_eq!(text, "a: &a\n  m: {d: 1, c: 1}\n  l: [1, 2]\nb: *a\nc: {<<: *a}\n");
        let [one, two] = [(4, 4), (5, 9)]
            .map(|(line, column)| format!("line {line}, column {column}: the alias *a gets the new order too"));
        assert_eq!(notes, [one, two]);
        // the keys of a map have no order
        let (_, notes) = sort_twice("a: &a\n  m: {d: 1, c: 1}\nb: *a\n", "a.m", &values);
        assert!(notes.is_empty(), "{notes:?}");
        // and a list that is in order already stays as it is
        let (_, notes) = sort_twice("a: &a [1, 2]\nb: *a\n", "a", &values);
        assert!(notes.is_empty(), "{notes:?}");
        let by = SortOptions {
            by: Some("n".parse().unwrap()),
            values: false,
        };
        for (text, path) in [
            ("a: &a {n: 2}\nb: &b {n: 1}\nx:\n  <<: [*a, *b]\n", "x.<<"),
            ("a: &a {n: 2}\nb: &b {n: 1}\nl: &l [*a, *b]\nx:\n  <<: *l\n", "l"),
        ] {
            let (_, problem) = sorted(text, path, &by).unwrap_err();
            assert!(problem.message.contains("the first one wins"), "{problem}");
        }
    }

    /// It could be a password.
    #[test]
    fn no_message_shows_the_value_of_an_item() {
        let by = |key: &str| SortOptions {
            by: Some(key.parse().unwrap()),
            values: false,
        };
        let values = SortOptions { by: None, values: true };
        for (text, path, options, message) in [
            (
                "a: 1\ntokens:\n  - s3b\n  - s3a\n  # these are old\n",
                "tokens",
                &values,
                "below the item on line 4 and is now below the item on line 3",
            ),
            (
                "- {token: s3b, n: &x 1}\n- {token: s3a, n: *x}\n",
                "",
                &by("token"),
                "the item on line 1 stays above the item on line 2",
            ),
            (
                "- {token: s3b}\n- {token: s3a}\n# these are old\n",
                "",
                &by("token"),
                "below the item on line 2 and is now below the item on line 1",
            ),
        ] {
            let (_, notes) = sort_twice(text, path, options);
            let notes = notes.join("\n");
            assert!(notes.contains(message) && !notes.contains("s3"), "{notes}");
        }
        let text = "a:\n- - s3b\n  # x\n  - s3a\n";
        let (_, problem) = sorted(text, "a[0]", &values).unwrap_err();
        assert!(
            problem.message.contains("the comment above the item on line 4"),
            "{problem}"
        );
        assert!(!problem.to_string().contains("s3"), "{problem}");
    }

    #[test]
    fn inner_maps_and_outer_ones_are_sorted_in_one_call() {
        let tree = parse("b:\n  d: 1\n  c: 1\na: [1]\n");
        let mut editor = Editor::new(&tree).unwrap();
        let places = [(0, Path::default()), (0, "b".parse().unwrap())];
        editor.sort(&places, &SortOptions::default()).unwrap();
        assert_eq!(editor.finish().unwrap().text, "a: [1]\nb:\n  c: 1\n  d: 1\n");
    }
}
