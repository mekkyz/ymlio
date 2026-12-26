//! The same step in many places: each piece of the text changes alone, and the whole text is proven once at the end.

use super::new_value::empty_value;
use super::{Done, Editor, ReadAs, SetOptions, SetStep, read_again, set};
use crate::change::{Action, Edit, apply};
use crate::delete;
use crate::entries::{Entry, Places};
use crate::expected::{Expected, Item, Source};
use crate::lines::{first_break, is_first_on_line, is_line_start, lines, next_line, skip_blanks, slice, spaces};
use crate::move_entry::move_entry;
use crate::parser::parse;
use crate::path::{Path, Position, Step};
use crate::problem::{Advice, Note, Problem};
use crate::put::no_way;
use crate::sequence;
use crate::settings;
use crate::text::{Lines, Place, Span, line_start};
use crate::toml;
use crate::tree::{Kind, NodeId, Tree, Visit};
use crate::write::is_json;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// A problem comes with the number of its document.
type Result<T> = std::result::Result<T, (usize, Problem)>;

type Change<'c> = &'c dyn Fn(&Places, &Target) -> crate::Result<Done>;

/// So many places change one after the other.
const FEW: usize = 8;

/// The true path of a place in a piece, for messages.
#[derive(Clone, Debug, Default)]
pub(crate) struct TruePath {
    start: Vec<Step>,
    /// How many steps of the other path stand for this start.
    replaced: usize,
}

impl TruePath {
    pub(crate) fn of(&self, path: &Path) -> Path {
        let steps = path.steps();
        let missing = self.replaced.saturating_sub(steps.len());
        let start = self.start.iter().take(self.start.len().saturating_sub(missing));
        start.chain(steps.iter().skip(self.replaced)).cloned().collect()
    }

    /// A true path in the same piece as `beside`, which is a path in the piece. `None` if it leads out of it.
    fn back(&self, path: &Path, beside: &Path) -> Option<Path> {
        let rest = path.steps().strip_prefix(self.start.as_slice())?;
        let start = beside.steps().get(..self.replaced)?;
        Some(start.iter().chain(rest).cloned().collect())
    }

    /// True if the piece is a whole document.
    pub(crate) fn is_document(&self) -> bool {
        self.of(&Path::default()).is_empty()
    }
}

#[derive(Clone, Debug)]
struct Target {
    /// Its place in the list of all targets.
    number: usize,
    document: usize,
    path: Path,
    true_path: TruePath,
    /// `None` if the whole text shows it.
    form: Option<Form>,
}

/// What the whole text shows before the first change. A piece can be too short for it.
#[derive(Clone, Copy, Debug)]
struct Form {
    indent_step: usize,
    is_json: bool,
    newline: &'static str,
}

/// What a step did besides the text, sorted by the number of its target at the end.
type Remarks = BTreeMap<usize, Done>;

impl Editor<'_> {
    /// Like [`Editor::set`] in several places, in all of them or in none.
    pub fn set_in_documents(
        &mut self,
        places: &[(usize, Path)],
        value: &str,
        options: SetOptions,
    ) -> Result<&mut Self> {
        self.set_step(SetStep {
            places: places.to_vec(),
            values: vec![value.to_string()],
            options,
        })
    }

    /// Like [`Editor::set_in_documents`], with a value for each place.
    pub fn set_each_in_documents(
        &mut self,
        values: Vec<((usize, Path), String)>,
        options: SetOptions,
    ) -> Result<&mut Self> {
        let (places, values) = values.into_iter().unzip();
        self.set_step(SetStep {
            places,
            values,
            options,
        })
    }

    /// Without `--text`, a text has the line breaks that every program knows, also if it comes from a Windows file.
    pub(super) fn set_step(&mut self, mut step: SetStep) -> Result<&mut Self> {
        const WINDOWS: &str = "\r\n";
        let is_open = step.options.read_as == ReadAs::LikeBefore;
        if !is_open || !step.values.iter().any(|value| value.contains(WINDOWS)) {
            return self.set_values(step);
        }
        let is_collection = |value: &String| {
            let tree = parse(value);
            let root = tree.first_root();
            match self.original.dialect() {
                Some(_) => value.trim_start().starts_with(['[', '{']),
                None if self.settings().is_some() => false,
                None => root.is_some_and(|root| tree.node(root).is_collection()),
            }
        };
        let has_text = step
            .values
            .iter()
            .any(|value| value.contains(WINDOWS) && !is_collection(value));
        let (before, typed) = (self.text.clone(), step.values.clone());
        for value in &mut step.values {
            *value = value.replace(WINDOWS, "\n");
        }
        self.set_values(step)?;
        // whoever makes the same steps again needs the same note
        if let Some(last) = self.sets.as_mut().and_then(|sets| sets.last_mut()) {
            last.values = typed;
        }
        if has_text && self.text != before {
            let message = "the line breaks of Windows in the new value are written as normal ones";
            self.notes.push(Note::new(message).advise(Advice::KeepLines));
        }
        Ok(self)
    }

    fn set_values(&mut self, step: SetStep) -> Result<&mut Self> {
        if self.is_toml() {
            return self.set_in_toml(&step, usize::MAX);
        }
        if let Some(dialect) = self.original.dialect() {
            return self.step_in_lines(&step.places, |text, number, path| {
                let value = step.values.get(number).or(step.values.first());
                toml::set_typed_in_hcl(dialect, text, path, value.ok_or_else(empty_value)?, step.options)
            });
        }
        if let Some(settings) = self.settings() {
            return self.step_in_lines(&step.places, |text, number, path| {
                let value = step.values.get(number).or(step.values.first());
                let value = value.ok_or_else(empty_value)?;
                settings::set(settings, text, path, value, step.options.creates_path)
            });
        }
        let values: Vec<_> = step.values.iter().map(|value| self.given(value)).collect();
        let change = |text: &Places, target: &Target| {
            let value = values.get(target.number).or(values.first()).ok_or_else(empty_value)?;
            set(text, target.document, &target.path, value, step.options)
        };
        // the new key in a merged map would look like one that is there in the others
        let order = |tree: &Tree| merge_depths(tree, &step.places);
        self.step_in_places(&step.places, &change, FEW, &order)?;
        if let Some(sets) = &mut self.sets {
            sets.push(step);
        }
        Ok(self)
    }

    fn set_in_toml(&mut self, step: &SetStep, most: usize) -> Result<&mut Self> {
        let target = |number: &usize| {
            let (_, path) = step.places.get(*number)?;
            let value = step.values.get(*number).or(step.values.first())?;
            Some(toml::Target {
                number: *number,
                path,
                value,
            })
        };
        self.in_rounds(&step.places, most, |text, now| {
            let targets: Vec<_> = now.iter().filter_map(target).collect();
            if targets.len() < now.len() {
                return Err((0, empty_value()));
            }
            toml::set(text, &targets, step.options)
        })
    }

    fn delete_at_once(&mut self, dialect: toml::Dialect, places: &[(usize, Path)], most: usize) -> Result<&mut Self> {
        self.in_rounds(places, most, |text, now| {
            let paths = now.iter().filter_map(|number| Some((*number, &places.get(*number)?.1)));
            toml::delete(dialect, text, &paths.collect::<Vec<_>>())
        })
    }

    /// Up to `most` places change at once, and the ones that need the new text in the next round. After a problem, nothing is
    /// changed.
    fn in_rounds(
        &mut self,
        places: &[(usize, Path)],
        mut most: usize,
        change: impl Fn(&str, &[usize]) -> Result<Option<toml::Round>>,
    ) -> Result<&mut Self> {
        let before = self.clone();
        let mut remarks = BTreeMap::new();
        let mut open: Vec<usize> = (0..places.len()).collect();
        while !open.is_empty() {
            let count = most.min(open.len());
            match change(&self.text, open.get(..count).unwrap_or_default()) {
                Ok(Some(round)) => {
                    for (number, change, mut notes) in round.done {
                        for note in &mut notes {
                            note.place = note.place.map(|place| self.moves.true_place(place));
                        }
                        remarks.insert(number, (change, notes));
                    }
                    self.moves.add(&self.text, &round.edits);
                    self.text = round.text;
                    self.checked += round.checked;
                    open = round.rest.into_iter().chain(open.into_iter().skip(count)).collect();
                }
                // the one with the problem is found with half of them
                Ok(None) => most = (count / 2).max(1),
                Err((number, problem)) => {
                    let problem = self.moves.true_problem(problem);
                    *self = before;
                    let document = places.get(number).map_or(0, |(document, _)| *document);
                    return Err((document, problem));
                }
            }
        }
        for (change, notes) in remarks.into_values() {
            self.changes.push(change);
            self.notes.extend(notes);
        }
        Ok(self)
    }

    /// Like [`Editor::delete`] in several places, in all of them or in none. Items of a list need the order of [`crate::delete_order`].
    pub fn delete_in_documents(&mut self, places: &[(usize, Path)]) -> Result<&mut Self> {
        if let Some(dialect) = self.original.dialect() {
            // what is in a table goes with it
            let all: HashSet<&[Step]> = places.iter().map(|(_, path)| path.steps()).collect();
            let is_outer = |(_, path): &&(usize, Path)| {
                let mut around = (0..path.steps().len()).filter_map(|depth| path.steps().get(..depth));
                !around.any(|around| all.contains(around))
            };
            let places: Vec<_> = places.iter().filter(is_outer).cloned().collect();
            return self.delete_at_once(dialect, &places, usize::MAX);
        }
        if let Some(settings) = self.settings() {
            return self.step_in_lines(places, |text, _, path| settings::delete(settings, text, path));
        }
        self.step_in_places(places, &delete_target, FEW, &|_| Vec::new())?;
        self.sets = self.sets.take().filter(|_| places.is_empty());
        Ok(self)
    }

    /// Like [`Editor::move_entry`] for several entries, all of them or none. Each one has its document, its path and the new path.
    pub fn move_in_documents(&mut self, moves: &[(usize, Path, Path)]) -> Result<&mut Self> {
        self.move_with(moves, FEW)
    }

    fn move_with(&mut self, moves: &[(usize, Path, Path)], few: usize) -> Result<&mut Self> {
        let places: Vec<_> = moves
            .iter()
            .map(|(document, path, _)| (*document, path.clone()))
            .collect();
        let change = |text: &Places, target: &Target| {
            let to = moves
                .get(target.number)
                .and_then(|(_, _, to)| target.true_path.back(to, &target.path));
            // the other map or an anchor can be outside of this piece, and then the whole text is needed
            let is_rename =
                |to: &Path| to.split_last().map(|(map, _)| map) == target.path.split_last().map(|(map, _)| map);
            let has_all = |to: &Path| {
                target.true_path.start.is_empty() || text.tree.anchors().unknown().is_empty() && !is_rename(to)
            };
            let to = to.filter(has_all).ok_or_else(no_way)?;
            move_entry(text, target.document, &target.path, &to)
        };
        self.step_in_places(&places, &change, few, &|_| Vec::new())?;
        self.sets = self.sets.take().filter(|_| moves.is_empty());
        Ok(self)
    }

    /// `order` has a number for each place, and places with a higher one change first.
    fn step_in_places(
        &mut self,
        places: &[(usize, Path)],
        change: Change,
        few: usize,
        order: &dyn Fn(&Tree) -> Vec<usize>,
    ) -> Result<&mut Self> {
        self.refuse_other_languages().map_err(|problem| (0, problem))?;
        let tree = (places.len() > 1).then(|| self.tree());
        let text = tree.as_deref().map(Places::new);
        let target = |(number, (document, path)): (usize, &(usize, Path))| Target {
            number,
            document: *document,
            path: path.clone(),
            true_path: TruePath::default(),
            form: text.as_ref().map(|text| Form {
                indent_step: text.indent_step(*document),
                is_json: is_json(text),
                newline: ["\r\n", "\r"]
                    .into_iter()
                    .find(|newline| *newline == text.newline)
                    .unwrap_or("\n"),
            }),
        };
        let depths = tree.as_deref().map(order).unwrap_or_default();
        let mut groups: BTreeMap<Reverse<usize>, Vec<Target>> = BTreeMap::new();
        for target in places.iter().enumerate().map(target) {
            let depth = depths.get(target.number).copied().unwrap_or(0);
            groups.entry(Reverse(depth)).or_default().push(target);
        }
        let before = self.clone();
        let mut remarks = Remarks::new();
        let mut stopped = None;
        let steps = || {
            for mut open in groups.into_values() {
                while open.len() > few && !self.original.is_template() {
                    let Some(rest) = self.pieces(&open, change, &mut remarks, &mut stopped)? else {
                        break;
                    };
                    open = rest;
                }
                for target in &open {
                    let done = self.one(target, change);
                    let done = done.map_err(|problem| {
                        stopped = Some(target.clone());
                        (target.document, problem)
                    })?;
                    remarks.insert(target.number, done);
                }
            }
            Ok(())
        };
        if let Err((document, problem)) = steps() {
            *self = before;
            // the way through the alias has to be the one before this step
            let again = stopped.filter(|_| problem.code == "through-alias").and_then(|target| {
                let tree = self.tree();
                let places = Places::new(&tree).with_moves(&self.moves);
                let problem = change(&places, &target).err()?;
                Some(self.moves.true_problem(problem))
            });
            return Err((document, again.unwrap_or(problem)));
        }
        for done in remarks.into_values() {
            self.changes.extend(done.changes);
            self.notes.extend(done.notes);
        }
        Ok(self)
    }

    /// Changes one place in the whole text. Returns the changes and the notes with their true paths and lines.
    fn one(&mut self, target: &Target, change: Change) -> crate::Result<Done> {
        let tree = self.tree();
        let mut places = Places::new(&tree).with_moves(&self.moves);
        places.true_path = target.true_path.clone();
        if let Some(form) = target.form {
            places.keep_indent_step(target.document, form.indent_step);
            places.keep_is_like_json(form.is_json);
            places.newline = form.newline;
        }
        let done = change(&places, target);
        let mut done = done.map_err(|problem| self.moves.true_problem(problem))?;
        self.write(&mut done);
        for change in &mut done.changes {
            change.path = target.true_path.of(&change.path);
            if let Action::Move(to) = &mut change.action {
                *to = target.true_path.of(to);
            }
        }
        Ok(done)
    }

    /// Takes over the text, and gives the notes the lines of the text before the call.
    pub(super) fn write(&mut self, done: &mut Done) {
        for note in &mut done.notes {
            note.place = note.place.map(|place| self.moves.true_place(place));
        }
        self.moves.add(&self.text, &[changed_lines(&self.text, &done.text)]);
        self.text = std::mem::take(&mut done.text);
        self.checked += done.checked;
    }

    /// Changes places in pieces of the text and returns the others. `None` if the pieces do not fit together.
    fn pieces(
        &mut self,
        open: &[Target],
        change: Change,
        remarks: &mut Remarks,
        stopped: &mut Option<Target>,
    ) -> Result<Option<Vec<Target>>> {
        let tree = self.tree();
        let places = Places::new(&tree).with_moves(&self.moves);
        let Some(Plan { pieces, mut rest }) = Plan::of(&places, open) else {
            return Ok(None);
        };
        let mut finished: Vec<(&Piece, Finished)> = Vec::new();
        let (mut end, mut failed) = (0, 0);
        for piece in &pieces {
            let done = match piece.change(&places, change, &self.moves) {
                Ok(done) => done,
                Err(target) => {
                    // the message is about the first place that cannot change
                    let left = rest.iter().map(|(target, _): &(Target, Way)| target);
                    let first = left.min_by_key(|left| left.number);
                    let first = first.filter(|first| first.number < target.number).cloned();
                    for target in first.into_iter().chain([target]) {
                        *stopped = Some(target.clone());
                        let whole = change(&places, &target);
                        whole.map_err(|problem| (target.document, self.moves.true_problem(problem)))?;
                    }
                    // this one needs the whole text
                    failed += 1;
                    if failed > FEW {
                        return Ok(None);
                    }
                    None
                }
            };
            // two entries can both change what is between them
            match done.filter(|done| done.edit.span.start as usize >= end) {
                Some(done) => {
                    end = done.edit.span.end as usize;
                    finished.push((piece, done));
                }
                None => rest.extend(
                    piece
                        .targets
                        .iter()
                        .map(|(target, _)| (target.clone(), piece.way.clone())),
                ),
            }
        }
        if finished.is_empty() {
            return Ok(None);
        }
        let edits: Vec<Edit> = finished.iter().map(|(_, done)| done.edit.clone()).collect();
        let Ok(text) = apply(&self.text, &edits) else {
            return Ok(None);
        };
        let trees: Vec<_> = finished
            .iter()
            .map(|(_, done)| {
                (
                    read_again(&done.before, self.syntax()),
                    read_again(&done.after, self.syntax()),
                )
            })
            .collect();
        let mut expected = Expected::like(&places);
        let mut removed: HashMap<NodeId, Vec<usize>> = HashMap::new();
        for ((piece, _), (before, after)) in finished.iter().zip(&trees) {
            expected.comments_change(before, after);
            for alias in after.roots().flat_map(|root| after.below(root)) {
                if let Some(target) = piece.aliases.get(after.alias(alias)) {
                    expected.lead(after, alias, *target);
                }
            }
            match piece.result(after) {
                Some(PieceResult::Document(number, item)) => {
                    let Some(document) = expected.documents.get_mut(number) else {
                        return Ok(None);
                    };
                    *document = item;
                }
                Some(PieceResult::Entry(entry, Some(item))) => expected.replace(entry.value, item),
                Some(PieceResult::Entry(entry, None)) => {
                    expected.delete(entry.key, entry.value);
                    removed.entry(entry.owner).or_default().push(entry.index);
                }
                None => return Ok(None),
            }
        }
        let Ok(checked) = expected.check(&read_again(&text, self.syntax())) else {
            return Ok(None);
        };
        rest.sort_by_key(|(target, _)| target.number);
        let rest = rest
            .into_iter()
            .map(|(target, way)| target.after_removal(&places, &way, &removed));
        let rest = rest.collect();
        remarks.extend(finished.into_iter().flat_map(|(_, done)| done.remarks));
        self.moves.add(&self.text, &edits);
        self.text = text;
        self.checked += checked;
        Ok(Some(rest))
    }
}

fn delete_target(places: &Places, target: &Target) -> crate::Result<Done> {
    delete::delete(places, target.document, &target.path)
}

/// For each place, how many merge keys lie between the map that gets a new key there and the last map it takes in.
fn merge_depths(tree: &Tree, places: &[(usize, Path)]) -> Vec<usize> {
    if tree.anchors().are_unused() {
        return Vec::new();
    }
    let mut depths: HashMap<NodeId, usize> = HashMap::new();
    // an anchor comes before its aliases, so the merged maps are known already
    for visit in tree.roots().flat_map(|root| tree.walk(root)) {
        let Visit::Leave(map) = visit else { continue };
        let merged = tree.entries(map).filter(|(key, _)| tree.is_merge_key(*key));
        let merged = merged.flat_map(|(_, value)| tree.merged_maps(value));
        let deepest = merged.map(|map| depths.get(&map).copied().unwrap_or(0)).max();
        if let Some(deepest) = deepest {
            depths.insert(map, deepest + 1);
        }
    }
    let depth = |(document, path): &(usize, Path)| {
        let mut here = tree.documents().get(*document)?.root?;
        for step in path.steps() {
            match tree.child(here, step) {
                Ok(found) if found.alias.is_none() => here = found.value,
                _ => break,
            }
        }
        depths.get(&here).copied()
    };
    places.iter().map(|place| depth(place).unwrap_or(0)).collect()
}

/// Leads from the text as it is now back to the text before the call, because messages name lines of that one.
#[derive(Clone, Debug)]
pub(crate) struct Moves<'o> {
    original: &'o str,
    lines: Arc<Lines>,
    /// What each round has replaced, as the span now and the span before, in the order of the text.
    rounds: Vec<Vec<(Span, Span)>>,
}

impl<'o> Moves<'o> {
    pub(crate) fn of(original: &'o str) -> Moves<'o> {
        Moves {
            original,
            lines: Arc::new(Lines::new(original)),
            rounds: Vec::new(),
        }
    }

    /// Leads from `after` back too, the text that `before` has become.
    pub(crate) fn and(mut self, before: &str, after: &str) -> Moves<'o> {
        self.add(before, &[changed_lines(before, after)]);
        self
    }

    /// The edits of `text` are sorted.
    fn add(&mut self, text: &str, edits: &[Edit]) {
        let (mut old, mut new) = (0, 0);
        let changed = edits.iter().flat_map(|edit| word_by_word(text, edit));
        let spans = changed.map(|(span, length)| {
            let start = new + span.start as usize - old;
            (old, new) = (span.end as usize, start + length);
            (Span::new(start, new), span)
        });
        self.rounds.push(spans.collect());
    }

    pub(super) fn origin(&self, at: usize) -> Place {
        let back = |at: usize, spans: &Vec<(Span, Span)>| {
            let count = spans.partition_point(|(now, _)| now.start as usize <= at);
            let Some((now, before)) = count.checked_sub(1).and_then(|last| spans.get(last)) else {
                return at;
            };
            let [now, before] = [now.range(), before.range()];
            match at.checked_sub(now.end) {
                Some(behind) => before.end + behind,
                // the end is already the next line
                None => (before.end.max(before.start + 1) - 1).min(before.start + at - now.start),
            }
        };
        let at = self.rounds.iter().rev().fold(at, back);
        self.lines.place(self.original, at)
    }

    /// A place can also be one in the new value, so it only changes if it has to.
    pub(crate) fn true_place(&self, place: Place) -> Place {
        if self.rounds.is_empty() {
            place
        } else {
            self.origin(place.offset)
        }
    }

    pub(crate) fn true_problem(&self, problem: Problem) -> Problem {
        let place = problem.place.map(|place| self.true_place(place));
        Problem { place, ..problem }
    }
}

/// What an edit replaces, and the length of the new text. In changed lines, the words that stay have a place of their own.
fn word_by_word(text: &str, edit: &Edit) -> Vec<(Span, usize)> {
    let before: Vec<&str> = lines(slice(text, edit.span.start as usize, edit.span.end as usize)).collect();
    let after: Vec<&str> = lines(&edit.text).collect();
    let mut found = Vec::new();
    for (at, old, new) in different(&before, &after) {
        let [old, new] = [old, new].map(|lines| lines.iter().flat_map(|line| words(line)).collect::<Vec<_>>());
        for (inside, old, new) in different(&old, &new) {
            let start = edit.span.start as usize + at + inside;
            found.push((Span::new(start, start + length(old)), length(new)));
        }
    }
    found
}

/// Each run that is different, with the length of the old text before it.
fn different<'p, 't>(before: &'p [&'t str], after: &'p [&'t str]) -> Vec<(usize, &'p [&'t str], &'p [&'t str])> {
    let (mut at, mut last) = (0, 0);
    let run = |change: sequence::Change| {
        at += length(before.get(last..change.old.start).unwrap_or_default());
        last = change.old.start;
        let old = before.get(change.old).unwrap_or_default();
        (at, old, after.get(change.new).unwrap_or_default())
    };
    sequence::changes(before, after).into_iter().map(run).collect()
}

fn length(parts: &[&str]) -> usize {
    parts.iter().map(|part| part.len()).sum()
}

/// The words of a line, each with the blanks behind it.
fn words(line: &str) -> impl Iterator<Item = &str> {
    line.split_inclusive([' ', '\n'])
}

/// The entries that lead to a place, each with its map or list.
type Way = Vec<(NodeId, usize)>;

impl Target {
    /// The same place if items before it are gone.
    fn after_removal(mut self, places: &Places, way: &Way, removed: &HashMap<NodeId, Vec<usize>>) -> Target {
        if removed.is_empty() {
            return self;
        }
        let start: Path = self.path.steps().iter().take(way.len()).cloned().collect();
        if way.len() > self.true_path.replaced {
            self.true_path = TruePath {
                start: self.true_path.of(&start).steps().to_vec(),
                replaced: way.len(),
            };
        }
        let steps = self.path.steps().iter().enumerate().map(|(depth, step)| {
            let list = way
                .get(depth)
                .filter(|(owner, _)| places.node(*owner).kind == Kind::List);
            let Some((owner, index)) = list else {
                return step.clone();
            };
            let gone = removed.get(owner).into_iter().flatten().filter(|gone| *gone < index);
            Step::Index(index - gone.count())
        });
        self.path = steps.collect();
        self
    }
}

/// A part of the text that can change alone.
struct Piece {
    targets: Vec<(Target, Target)>,
    way: Way,
    /// `None` for a whole document.
    entry: Option<Entry>,
    /// The piece is only the value of the entry, as in JSON.
    is_value: bool,
    is_in_brackets: bool,
    document: usize,
    /// What the piece needs in front of it and behind it to be read as in the whole text.
    before: String,
    after: String,
    span: Span,
    /// Where the aliases of the entry lead to.
    aliases: HashMap<String, NodeId>,
}

struct Finished {
    before: String,
    after: String,
    /// In the whole text.
    edit: Edit,
    remarks: Remarks,
}

enum PieceResult<'t> {
    Document(usize, Item<'t>),
    /// `None` if it is gone.
    Entry(Entry, Option<Item<'t>>),
}

impl Piece {
    /// A document between two others.
    fn document(places: &Places, number: usize, targets: Vec<Target>) -> Piece {
        let documents = places.tree.documents();
        let newline = places.newline;
        let mark = |number: usize| documents.get(number).is_some_and(|document| document.has_end_mark);
        let before = match number.checked_sub(1) {
            None => String::new(),
            Some(previous) if mark(previous) => format!("--- 1{newline}..."),
            Some(_) => format!("--- 1{newline}"),
        };
        let span = places.region(number).span;
        let is_last = number + 1 == documents.len();
        let is_complete = is_line_start(places.text, span.end as usize);
        let after = match (is_last, is_complete) {
            (true, _) => String::new(),
            (false, true) => format!("--- 1{newline}"),
            (false, false) => format!("{newline}--- 1{newline}"),
        };
        let inside = |target: Target| {
            let document = usize::from(number > 0);
            (target.clone(), Target { document, ..target })
        };
        Piece {
            targets: targets.into_iter().map(inside).collect(),
            way: Way::new(),
            entry: None,
            is_value: false,
            is_in_brackets: false,
            document: number,
            before,
            after,
            span,
            aliases: HashMap::new(),
        }
    }

    /// An entry between two others. `None` if it is the first or the last one, or if something outside is needed to read it.
    fn entry(places: &Places, entries: &[Entry], index: usize, way: &Way, targets: &[Target]) -> Option<Piece> {
        let entry = entries.get(index)?;
        let (previous, next) = (entries.get(index.checked_sub(1)?)?, entries.get(index + 1)?);
        let aliases = aliases_in(places, entry, targets)?;
        let is_in_brackets = places.is_flow(entry.owner);
        let (start, before) = if is_first_on_line(places.text, previous.start) {
            (line_start(places.text, previous.start), String::new())
        } else if is_in_brackets {
            (previous.start, String::new())
        } else {
            (previous.start, spaces(places.column(previous.start)))
        };
        let end = places.end(next.value).max(next.mark.unwrap_or(0));
        let (end, before, after) = if is_in_brackets {
            let [open, close] = if entry.key.is_some() { ["{", "}"] } else { ["[", "]"] };
            let has_lines = slice(places.text, start, end).contains(['\n', '\r']);
            let newline = if has_lines { places.newline } else { "" };
            (end, format!("{open}{newline}{before}"), format!("{newline}{close}"))
        } else if is_line_start(places.text, end) {
            (end, before, String::new())
        } else {
            (next_line(places.text, end), before, String::new())
        };
        let inside = |target: &Target| {
            let depth = way.len();
            let start: Path = target.path.steps().iter().take(depth).cloned().collect();
            let (step, rest) = target.path.steps().get(depth - 1..)?.split_first()?;
            let step = if entry.key.is_some() {
                step.clone()
            } else {
                Step::Index(1)
            };
            let sub = Target {
                number: target.number,
                document: 0,
                path: [step].into_iter().chain(rest.iter().cloned()).collect(),
                true_path: target.true_path.behind(&start),
                form: target.form,
            };
            Some((target.clone(), sub))
        };
        Some(Piece {
            targets: targets.iter().map(inside).collect::<Option<_>>()?,
            way: way.clone(),
            entry: Some(*entry),
            is_value: false,
            is_in_brackets,
            document: places.node(entry.value).document as usize,
            before,
            after,
            span: Span::new(start, end),
            aliases,
        })
    }

    /// A map or a list in brackets can be read alone. Without an entry it is the whole document.
    fn value(places: &Places, value: NodeId, entry: Option<Entry>, way: &Way, targets: &[Target]) -> Option<Piece> {
        let aliases = match &entry {
            Some(entry) => aliases_in(places, entry, targets)?,
            None => HashMap::new(),
        };
        let start = places.start(value);
        let line = places.line_start(start);
        let inside = |target: &Target| {
            let (start, rest) = target.path.steps().split_at_checked(way.len()).unwrap_or_default();
            let start: Path = start.iter().cloned().collect();
            let sub = Target {
                document: 0,
                path: rest.iter().cloned().collect(),
                true_path: TruePath {
                    start: target.true_path.of(&start).steps().to_vec(),
                    replaced: 0,
                },
                ..target.clone()
            };
            (target.clone(), sub)
        };
        Some(Piece {
            targets: targets.iter().map(inside).collect(),
            way: way.clone(),
            entry,
            is_value: true,
            is_in_brackets: true,
            document: places.node(value).document as usize,
            before: slice(places.text, line, skip_blanks(places.text, line).min(start)).to_string(),
            after: String::new(),
            span: Span::new(start, places.end(value)),
            aliases,
        })
    }

    /// Makes all changes of this piece. `Ok(None)` if they do not fit into it, and the target that fails as an error.
    fn change(&self, places: &Places, change: Change, moves: &Moves) -> std::result::Result<Option<Finished>, Target> {
        let inside = places.tree.raw(self.span);
        let before = format!("{}{inside}{}", self.before, self.after);
        let has_no_break = self.is_in_brackets && !before.contains(['\n', '\r']);
        if !has_no_break && first_break(&before) != places.newline {
            return Ok(None);
        }
        let tree = read_again(&before, places.tree.syntax);
        let mut editor = Editor::of(&tree);
        let in_text = |at: usize| at.saturating_sub(self.before.len()) + self.span.start as usize;
        let mut remarks = Remarks::new();
        for (target, sub) in &self.targets {
            let done = editor.one(sub, change);
            let mut done = done.map_err(|_| target.clone())?;
            for change in &mut done.changes {
                change.document = target.document;
            }
            for note in &mut done.notes {
                note.place = note.place.map(|place| moves.origin(in_text(place.offset)));
            }
            remarks.insert(target.number, done);
        }
        let after = editor.text;
        let edit = if before == after {
            let place = self.entry.map_or(self.span.start as usize, |entry| entry.start);
            Edit {
                span: Span::new(place, place),
                text: String::new(),
            }
        } else {
            let mut edit = changed_lines(&before, &after);
            let margin = self.before.get(edit.span.start as usize..).unwrap_or_default();
            if self.is_in_brackets
                && let Some(rest) = edit.text.strip_prefix(margin)
            {
                edit = Edit {
                    span: Span::new(edit.span.start as usize + margin.len(), edit.span.end as usize),
                    text: rest.to_string(),
                };
            }
            let limit = self.before.len() + inside.len();
            let over = (edit.span.end as usize).saturating_sub(limit);
            if let Some(rest) = self.after.get(..over).and_then(|end| edit.text.strip_suffix(end)) {
                edit = Edit {
                    span: Span::new(edit.span.start as usize, edit.span.end as usize - over),
                    text: rest.to_string(),
                };
            }
            let (start, end) = (edit.span.start as usize, edit.span.end as usize);
            if start < self.before.len() || end > self.before.len() + inside.len() {
                return Ok(None);
            }
            Edit {
                span: Span::new(in_text(start), in_text(end)),
                text: edit.text,
            }
        };
        Ok(Some(Finished {
            before,
            after,
            edit,
            remarks,
        }))
    }

    /// What is there now, in the changed text of this piece.
    fn result<'t>(&self, tree: &'t Tree<'t>) -> Option<PieceResult<'t>> {
        let value = |node| Item::Value(Source { tree, node });
        let Some(entry) = self.entry else {
            let number = usize::from(self.document > 0 && !self.is_value);
            let root = tree.documents().get(number)?.root?;
            return Some(PieceResult::Document(self.document, value(root)));
        };
        if self.is_value {
            return Some(PieceResult::Entry(entry, Some(value(tree.first_root()?))));
        }
        let places = Places::new(tree);
        let item = match places.entries(tree.first_root()?).as_ref() {
            [_, _] => None,
            [_, found, _] => Some(value(found.value)),
            _ => return None,
        };
        Some(PieceResult::Entry(entry, item))
    }
}

/// False if a part of the way to the place comes through an alias or a merge key, also if the rest is missing.
fn is_own(tree: &Tree, target: &Target) -> bool {
    let root = tree.documents().get(target.document).and_then(|document| document.root);
    let Some(mut here) = root else { return false };
    for step in target.path.steps() {
        match tree.child(here, step) {
            Ok(found) if found.alias.is_none() && tree.node(found.value).kind != Kind::Alias => here = found.value,
            Ok(_) => return false,
            Err(problem) => return problem.is_missing(),
        }
    }
    true
}

/// Where the aliases of an entry lead to. `None` if an anchor or an alias connects it with other places.
fn aliases_in(places: &Places, entry: &Entry, targets: &[Target]) -> Option<HashMap<String, NodeId>> {
    let (tree, mut aliases) = (places.tree, HashMap::new());
    if tree.anchors().are_unused() && tree.anchors().unknown().is_empty() {
        return Some(aliases);
    }
    for id in entry.key.into_iter().chain(tree.below(entry.value)) {
        if tree.node(id).anchor.is_some() || entry.key == Some(id) && tree.node(id).kind == Kind::Alias {
            return None;
        }
        if let Some(target) = tree.anchors().target(id) {
            aliases.insert(tree.alias(id).to_string(), target);
        }
    }
    (aliases.is_empty() || targets.iter().all(|target| is_own(tree, target))).then_some(aliases)
}

impl TruePath {
    /// For a path that begins with the last step of `start`.
    fn behind(&self, start: &Path) -> TruePath {
        TruePath {
            start: self.of(start).steps().to_vec(),
            replaced: 1,
        }
    }
}

/// A change in a value with an anchor is also one for its aliases.
fn can_be_divided(places: &Places, id: NodeId) -> bool {
    (places.is_block_collection(id) || places.is_flow(id))
        && !places.node(id).is_bare
        && (places.node(id).anchor.is_none() || places.tree.anchors().are_unused())
}

/// The lines from the first to the last one that is different.
fn changed_lines(before: &str, after: &str) -> Edit {
    let same = lines(before).zip(lines(after)).take_while(|(old, new)| old == new);
    let start: usize = same.map(|(line, _)| line.len()).sum();
    let (old, new) = (slice(before, start, before.len()), slice(after, start, after.len()));
    let [old_lines, new_lines] = [old, new].map(|text| lines(text).collect::<Vec<_>>());
    let same = old_lines
        .iter()
        .rev()
        .zip(new_lines.iter().rev())
        .take_while(|(old, new)| old == new);
    let end: usize = same.map(|(line, _)| line.len()).sum();
    Edit {
        span: Span::new(start, before.len() - end),
        text: slice(new, 0, new.len() - end).to_string(),
    }
}

/// Which places change in a piece, and which ones need the whole text.
struct Plan {
    /// In the order of the text.
    pieces: Vec<Piece>,
    rest: Vec<(Target, Way)>,
}

impl Plan {
    /// `None` if one place is inside of another one.
    fn of(places: &Places, open: &[Target]) -> Option<Plan> {
        let mut plan = Plan {
            pieces: Vec::new(),
            rest: Vec::new(),
        };
        let documents = places.tree.documents().len();
        let mut groups: BTreeMap<usize, Vec<Target>> = BTreeMap::new();
        for target in open {
            groups.entry(target.document).or_default().push(target.clone());
        }
        let mut collections = Vec::new();
        for (document, targets) in groups {
            let has_own_text = places.newline == first_break(places.tree.raw(places.region(document).span));
            match places.root(document) {
                Some(root) if documents > 1 && targets.len() <= FEW && places.tree.is_json() => {
                    plan.pieces
                        .extend(Piece::value(places, root, None, &Way::new(), &targets));
                }
                Some(_) if documents > 1 && targets.len() <= FEW && has_own_text => {
                    plan.pieces.push(Piece::document(places, document, targets));
                }
                Some(root) if can_be_divided(places, root) => {
                    collections.push((root, Way::new(), targets));
                }
                _ => plan.leave(targets, &Way::new()),
            }
        }
        while let Some((collection, way, targets)) = collections.pop() {
            let entries = places.entries(collection);
            for (index, targets) in plan.by_entry(places, collection, &way, targets)? {
                let Some(entry) = entries.get(index) else { continue };
                let way: Way = way.iter().copied().chain([(collection, index)]).collect();
                let is_below = targets.iter().all(|target| target.path.steps().len() > way.len());
                let is_open = is_below && can_be_divided(places, entry.value);
                let piece = || match is_open && places.is_flow(collection) {
                    true => Piece::value(places, entry.value, Some(*entry), &way, &targets),
                    false => Piece::entry(places, &entries, index, &way, &targets),
                };
                match (is_open, targets.len() <= FEW) {
                    (true, false) => collections.push((entry.value, way, targets)),
                    (can_go_down, _) => match piece() {
                        Some(piece) => plan.pieces.push(piece),
                        None if can_go_down => collections.push((entry.value, way, targets)),
                        None => plan.leave(targets, &way),
                    },
                }
            }
        }
        plan.pieces.sort_by_key(|piece| piece.span.start);
        Some(plan)
    }

    fn leave(&mut self, targets: Vec<Target>, way: &Way) {
        self.rest
            .extend(targets.into_iter().map(|target| (target, way.clone())));
    }

    /// The targets of each entry. Those without an entry of this map or list need the whole text.
    fn by_entry(
        &mut self,
        places: &Places,
        collection: NodeId,
        way: &Way,
        targets: Vec<Target>,
    ) -> Option<BTreeMap<usize, Vec<Target>>> {
        let entries = places.entries(collection);
        let is_map = places.node(collection).kind == Kind::Map;
        let mut names: HashMap<String, Option<usize>> = HashMap::new();
        for entry in entries.iter() {
            let key = entry.key.filter(|key| places.node(*key).kind == Kind::Scalar);
            if let Some(key) = key {
                // a key that appears twice is a problem
                let name = places.tree.value(key).into_owned();
                names
                    .entry(name)
                    .and_modify(|index| *index = None)
                    .or_insert(Some(entry.index));
            }
        }
        let mut groups: BTreeMap<usize, Vec<Target>> = BTreeMap::new();
        for target in targets {
            let step = target.path.steps().get(way.len())?;
            let index = match (is_map, step.as_key(), step.as_position()) {
                (true, Some(key), _) => names.get(key).copied().flatten(),
                (false, _, Some(Position::At(index))) => Some(index).filter(|index| *index < entries.len()),
                _ => None,
            };
            match index {
                Some(index) => groups.entry(index).or_default().push(target),
                None => self.leave(vec![target], way),
            }
        }
        Some(groups)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Address, Changed, Json, parse, parse_as};
    use std::cell::Cell;

    const OPTIONS: SetOptions = SetOptions {
        read_as: crate::ReadAs::LikeBefore,
        creates_path: true,
    };

    fn targets(path: &str, documents: impl IntoIterator<Item = usize>) -> Vec<(usize, Path)> {
        let path: Path = path.parse().unwrap();
        documents.into_iter().map(|document| (document, path.clone())).collect()
    }

    /// Everything that a path with a star leads to, from the end.
    fn every(tree: &Tree, path: &str) -> Vec<(usize, Path)> {
        let address: Address = path.parse().unwrap();
        let (_, rest) = address.split_at_star(address.count_stars());
        let mut found = Vec::new();
        for document in 0..tree.documents().len() {
            for place in tree.matches(document, &address).unwrap_or_default() {
                let whole = Address::from(place.path.clone()).join(&rest);
                let path = if place.found.is_some() {
                    place.path
                } else {
                    tree.locate(document, &whole).unwrap()
                };
                found.push((document, path));
            }
        }
        found.reverse();
        found
    }

    fn read(text: &str) -> Tree<'_> {
        if text.starts_with("{\"image") {
            parse_as(text, Json::Lines)
        } else if text.starts_with('{') {
            parse_as(text, Json::WithComments)
        } else {
            parse(text)
        }
    }

    /// In pieces if there are more than `few` places. A value of `None` deletes.
    fn changed(text: &str, targets: &[(usize, Path)], value: Option<&str>, few: usize) -> crate::Result<Changed> {
        let tree = read(text).valid()?;
        let mut editor = Editor::new(&tree)?;
        let new = value.unwrap_or_default().into();
        let set = |text: &Places, target: &Target| set(text, target.document, &target.path, &new, OPTIONS);
        let change: Change = if value.is_some() { &set } else { &delete_target };
        editor
            .step_in_places(targets, change, few, &|_| Vec::new())
            .map_err(|(_, problem)| problem)?;
        editor.finish()
    }

    const TEXTS: [&str; 18] = [
        "# the shop\nservices:\n  # one\n  web:\n    image: a # x\n    ports: [80, 443]\n    restart: no\n\n  # two\n  db:\n    \
         image: 'b'\n    # below\n\n  log:\n    image: \"c\"\n    run: |+\n      a\n      b\n\n  # last\n  end:\n    image: d\nnetworks: {a: 1}\n",
        "- name: a\n  image: x\n- name: b\n  image: y\n  # c\n\n- name: c\n-\n  image: z\n- {name: d, image: q}\n- &e\n  image: w\n- *e\n",
        "a: &a {image: 1}\nb:\n  <<: *a\n  image: 2\nc: {image: *a}\nd:\n  image: 3\ne:\n  image: 4\nf:\n  image: 5\n",
        "x:\r\n    a:\r\n        image: 1\r\n    b:\r\n        image: 2\r\n    c:\r\n        image: >\r\n            one\r\n            two\r\n    \
         d:\r\n        image: 4",
        "\u{FEFF}# first\na: 1 # one\nimage: |+\n  x\n\n---\n# second\na: &x 1\nimage: *x\n...\n# between\n%YAML 1.2\n---\na: 3\nimage: 1\n--- \
         {a: 4, image: 'e'}\n---\n# only a comment\n---\na: 5\nimage: 6 # last",
        "l:\n- - image: 1\n  - image: 2\n  - image: 3\n- [{image: 1}, {image: 2}, {image: 3}]\n- a: 1\n  image: 2\n  b: 3\n",
        "a:\n  b:\n    c:\n      image: 1\n      d: 2\n      image2: 3\n    e: {image: 1}\n  f: 1\ng: {image: 2}\n",
        "{\r\n  \"a\": {\"image\": 1, \"b\": {\"image\": 2}},\r\n  \"services\": {\"image\": {\"ports\": [1, 2]},\"c\":{}},\r\n  \"d\": [{\"image\": \
         3}, {\"image\":4 }]\r\n}\r\n",
        "{\"image\": 1, \"a\": {\"image\": 2}}\r\n\r\n  {\"image\":{\"b\":[1]},\"services\":{\"x\":{\"ports\":[1, 2]}}}\r\n[{\"image\": 1}]\r\n[]\r\n7",
        "{\n  // one\n  \"a\": 1, // two\n\n  /* three */ \"b\": {\"image\": 2},\n  // four\n\n  \"c\": [1, 2, 3, 4, 5], \"d\": [\n    1, // \
         five\n    2,\n    {\"image\": 3} // six\n    , 4,\n  ],\n  \"image\": null, // seven\n  // eight\n}\n",
        "{\"services\": {\n    \"a\" : {\"ports\": [1,2,3,4]}\n  , \"b\" : {\"ports\": [\n1\n,2\n,3\n]}\n  , \"c\" : {}\n  , \"image\" : \"x\" }}",
        "# JSON that is read as YAML\n{\n    \"a\": {\n        \"image\": 1,\n        \"b\": {\n            \"image\": \"x\"\n        }\n    },\n    \
         \"services\": [\n        {\n            \"image\": \"x\",\n            \"ports\": [\n                80,\n                443\n            ]\n        \
         },\n        {\n            \"ports\": [\n                80\n            ],\n            \"image\": null\n        },\n        {}\n    ]\n}\n",
        "# x\n{a: {image: 1, b: 2}, services: [{ports: [1, 2], image: x}, {ports: []}, {image: 'y'}], c: {}, d: [], image: {image: 1}}",
        "x: 1\nservices: [ # one\n  {image: 1, ports: [1, 2]}, # two\n  # three\n  {image: a b, # four\n    ports: [\n 1, 2, 3]}\n  , {image: 1},\n  \
         [image: 1, a: 2, \"b\":3],\n  image: 3, 7, ]\ny: 1\n",
        "a: &a {image: 1}\nservices: [{<<: *a, b: 1}, {image: *a, ports: *a}, *a, &b {image: 1}, *b, {c: &c 1, image: *c, ports: [1, *c]}, {<<: *a, \
         image: 1}]\nl: &l [{image: 1}, {image: 2}, {image: 3}]\nm: *l\n",
        "a: &a {image: 1, ports: [1]}\nservices: [{<<: *a, b: 1}, {<<: *a, b: 1}, {b: 1, <<: *a}, {<<: *a}]\n",
        "a: 1\r\nservices: [{image: 1}, {image: 2, ports: [1, 2]},\r\n  {image: 3}, {\r\n    image: 4}]\r\nb: [1, 2, 3]\r\n",
        "- {image: 1, a: [1, 2]}\n- [{image: 1}, !t {image: 2}, {? image : 3}, {image}, { image: \"a\n  b\" }]\n- services: {a: {ports: [1, 2, 3]}, b: \
         {ports: [&p 4, 5]}}\n--- [1, {image: 2}, 3]\n--- {a: 1, image: 2, b: 3}\n",
    ];

    /// The others read the whole text for each place.
    #[test]
    fn many_places_in_brackets_change_in_pieces() {
        let list = |item: &str| format!("[{}]", vec![item; 100].join(",\n  "));
        let with_comment = list("{a: 1, b: 2}").replace("},", "}, # c\n  # d");
        let in_lines = list("  {\n      \"a\": 1,\n      \"b\": 2\n    }");
        for (text, path) in [
            (
                format!("# YAML\n{{\"l\": {}}}\n", list("{\"a\": 1, \"b\": {\"c\": 1}}")),
                "l[*].b.c",
            ),
            (format!("{{\n  \"l\": {in_lines}\n}}\n"), "l[*].b"),
            (format!("k: 1\nl: {}\n", list("{a: 1, b: 2}")), "l[*].b"),
            (format!("l: {with_comment}\nk: 1\n"), "l[*].b"),
            (format!("l:\n  - {}\n", list("{a: 1, b: 2}")), "l[0][*].new"),
            (format!("{}\n", list("1")), "[*]"),
            (format!("{}\n", list("\n    1")), "[*]"),
            (format!("x: &x 1\nl: {}\n", list("{a: *x, b: 1}")), "l[*].b"),
        ] {
            let tree = parse(&text).valid().unwrap();
            let places = every(&tree, path);
            assert_eq!(places.len(), 100, "{path}");
            for value in [Some("9"), None]
                .into_iter()
                .filter(|value| value.is_some() || !path.ends_with("new"))
            {
                let of_whole = Cell::new(0);
                let change = |places: &Places, target: &Target| {
                    if places.text.len() > text.len() / 2 {
                        of_whole.set(of_whole.get() + 1);
                    }
                    match value {
                        Some(value) => set(places, target.document, &target.path, &value.into(), OPTIONS),
                        None => delete_target(places, target),
                    }
                };
                let mut editor = Editor::new(&tree).unwrap();
                editor.step_in_places(&places, &change, FEW, &|_| Vec::new()).unwrap();
                assert!(of_whole.get() <= 2, "{value:?}: {} at {path} in {text}", of_whole.get());
            }
        }
    }

    #[test]
    fn a_map_that_takes_in_another_one_gets_a_key_of_its_own() {
        let entry = |number: usize, extra: &str| format!("  s{number}: &s{number}\n{extra}    a: 1\n");
        for count in [2, 5, 20] {
            // each one takes in the one before it
            let extra = |number: usize| match number.checked_sub(1) {
                Some(previous) => format!("    <<: *s{previous}\n"),
                None => String::new(),
            };
            let text = |new: &str| {
                let entries = (0..count).map(|number| entry(number, &extra(number)) + new);
                format!("m:\n{}", entries.collect::<String>())
            };
            let place = |number: usize| (0, format!("m.s{number}.b").parse().unwrap());
            let places: Vec<(usize, Path)> = (0..count).map(place).collect();
            let old = text("");
            let tree = parse(&old).valid().unwrap();
            let mut editor = Editor::new(&tree).unwrap();
            editor.set_in_documents(&places, "2", OPTIONS).unwrap();
            assert_eq!(editor.finish().unwrap().text, text("    b: 2\n"));
        }
    }

    #[test]
    fn each_place_gets_its_own_value() {
        // the same paths are in every document
        let document = |new: &dyn Fn(usize) -> String| {
            let entry = |number: usize| format!("  s{number}: {{a: 1, image: {}}} # c\n", new(number));
            format!("top: {}\nm:\n{}", new(20), (0..20).map(entry).collect::<String>())
        };
        for documents in [1, 3, 20] {
            let all = |new: &dyn Fn(usize, usize) -> String| {
                let text = |number| document(&|entry| new(number, entry));
                (0..documents).map(text).collect::<Vec<_>>().join("---\n")
            };
            let text = all(&|_, _| "old".into());
            let tree = parse(&text).valid().unwrap();
            let places = [every(&tree, "m[*].image"), targets("top", 0..documents)].concat();
            let value = |(document, path): &(usize, Path)| {
                let entry = path.steps().get(1).and_then(Step::as_key).unwrap_or("s20");
                format!("v{document}-{}", entry.trim_start_matches('s'))
            };
            let values: Vec<_> = places.iter().map(|place| (place.clone(), value(place))).collect();
            let mut editor = Editor::new(&tree).unwrap();
            editor.set_each_in_documents(values.clone(), OPTIONS).unwrap();
            let done = editor.finish().unwrap();
            assert_eq!(done.text, all(&|document, entry| format!("v{document}-{entry}")));
            let changed: Vec<_> = done
                .changes
                .into_iter()
                .map(|one| match one.action {
                    crate::Action::Replace(value) => ((one.document, one.path), value),
                    other => panic!("{other:?}"),
                })
                .collect();
            assert_eq!(changed, values);
        }
    }

    #[test]
    fn pieces_give_the_same_text_as_one_place_after_the_other() {
        let mut count = 0;
        for text in TEXTS {
            let tree = read(text).valid().unwrap();
            for path in [
                "[**].image",
                "[*]",
                "[*][*]",
                "[*][*][*]",
                "[*].image",
                "[*][*].new",
                "[*][*].image",
                "services[*].ports[*]",
                "services[*].ports",
            ] {
                let targets = every(&tree, path);
                for value in [
                    None,
                    Some("9"),
                    Some("[1, 2]"),
                    Some("x: |+\n  1\n\ny: 2"),
                    Some("one\ntwo\n"),
                ] {
                    if value.is_none() && path.ends_with("new") {
                        continue;
                    }
                    let one = changed(text, &targets, value, usize::MAX);
                    let other = changed(text, &targets, value, 1);
                    let shown = format!("{path} {value:?} in {text:?}");
                    match (one, other) {
                        (Ok(one), Ok(other)) => {
                            assert_eq!(one.text, other.text, "{shown}");
                            assert_eq!(one.changes, other.changes, "{shown}");
                            let messages = |changed: &Changed| -> Vec<String> {
                                changed.notes.iter().map(ToString::to_string).collect()
                            };
                            assert_eq!(messages(&one), messages(&other), "{shown}");
                            count += targets.len();
                        }
                        (one, other) => assert_eq!(one.is_err(), other.is_err(), "{shown}"),
                    }
                }
            }
        }
        assert!(count > 400, "{count} places");
    }

    const TOML: [&str; 8] = [
        "# top\nx = 1\n[package]\nname = 'a' # n\nversion = \"1.0\"\n\n# deps\n[dependencies]\na = \"1\"\nb = { version = \"=1.2\", features = [\"x\"] } # b\n\
         c.version = \"2\"\nc.path = \"c\"\n\n[dependencies.d]\nversion = \"3\"\n# below\n\n[target.'cfg(unix)'.dependencies]\nlibc = \"0.2\"\n",
        "[[item]]\nname = \"a\"\nl = [1, 2]\n[item.sub]\nname = 1\n\n[[item]]\n# only this\n\n[[item]]\nname = \"c\"\nl = [\n  1, # one\n  2 # two\n]\n\n\
         [[item.sub.deep]]\nname = 2",
        "l = [{ a = 1 }, { a = 2, b.c = 1, b.d = 2 }, {}, { # c\n  a = 3,\n  b = [1]\n}]\nm = [[1, 2], [3], []]\nn = { a = { a = 1 }, b = { a = 2 } }\n",
        "a.b.c = 1\r\na.b.d = 2\r\na.e.c = 3\r\n\r\n[z]\r\ny.c = 1\r\n  y.d = 2\r\n[z.w.v]\r\nc = 1\r\n",
        "[a.b.c]\nx = 1\n[a.b.d]\nx = 2\n[q.r]\nx = 3\n[a.z]\n[a]\nx = 4\n",
        "[dependency-groups]\ndev = [\"b>=1\", \"d\"]\ntest = ['x', 'y']\nnone = []\n[tool.a]\nk=1\n[tool.b]\n\tk = 1979-05-27 # day\n",
        "",
        "a = 1",
    ];

    #[test]
    fn many_places_in_toml_give_the_same_text_as_one_after_the_other() {
        let mut count = 0;
        let paths = [
            "[*]",
            "[**].name",
            "[**].a",
            "[**].version",
            "[*].new",
            "[*][*]",
            "[*][*].new",
            "[*][*].optional",
            "[*][*].a.b",
            "[*][*][*]",
            "[*][*][*].new",
            "[*][+]",
            "[*][*][+]",
            "item[*].l[+]",
            "[**].c",
            "a.new",
        ];
        for text in TOML {
            let tree = crate::toml::parse_toml(text).valid().unwrap();
            for path in paths {
                let mut places = every(&tree, path);
                places.reverse();
                for value in [
                    "2",
                    "1.5",
                    "abc",
                    "'q'",
                    "[1, 2]",
                    "{ k = 1 }",
                    "{\"k\": [1]}",
                    "[broken",
                ] {
                    for read_as in [crate::ReadAs::LikeBefore, crate::ReadAs::Text, crate::ReadAs::Yaml] {
                        let options = SetOptions {
                            read_as,
                            creates_path: !path.ends_with("optional"),
                        };
                        let step = SetStep {
                            places: places.clone(),
                            values: vec![value.into()],
                            options,
                        };
                        let [one, many] = [1, usize::MAX].map(|most| {
                            let mut editor = Editor::new(&tree).unwrap();
                            let done = editor.set_in_toml(&step, most).map(drop);
                            done.map_err(|(document, problem)| (document, problem.to_string(), problem.code))?;
                            let done = editor.finish().unwrap();
                            let notes: Vec<_> = done.notes.iter().map(ToString::to_string).collect();
                            count += done.changes.len();
                            Ok::<_, (usize, String, &str)>((done.text, done.changes, notes))
                        });
                        assert_eq!(one, many, "{path} {value} {read_as:?} in {text:?}");
                    }
                }
            }
        }
        assert!(count > 1000, "{count} places");
    }

    #[test]
    fn many_deletes_give_the_same_text_as_one_after_the_other() {
        use crate::toml::Dialect;
        const HCL: [&str; 6] = [
            "# mine\na = 1\n# b\nb \"x\" {}\n\n# c\nc = 1\n# name\nname = 2\n",
            "# mine\na = 1\n\n# b\nb \"x\" \"y\" {\n\n  a = 1 # one\n\n  c {\n    x = 1\n  }\n  c {\n    x = 2\n    a = 2\n  }\n\n  c {}\n\n}\n\nb \"x\" \"z\" { a = 1 }\nd = [1, 2]\n",
            "a {\n  x = {\n    a = 1\n    c = \"b\", x = 3\n    # name\n    name = [1, 2, 3]\n  }\n  l = [\n    1, # one\n    { a = 1, x = 2 },\n  ]\n}\na {\n  x = 1\n}\n",
            "a {\n  a {\n    a { x = 1 }\n    a { x = 2 }\n  }\n  a {\n    x = 1\n\n    # last\n  }\n}\n\n\na { x = 1 }\n\n# end\n",
            "a = <<E\n  x\nE\nx = <<-E\n  a\n  E\n\n/* c */ c = 1\nname = \"a${1}\" // name\n",
            "l = {\n  /* a */ a = 1\n  x = <<E\n  x\nE\n  c = 1, /* name */ name = 2, // two\n}\n",
        ];
        const MORE: [&str; 10] = [
            "# mine\na = 1\n# b\nb = 2\n# c\nc = 3\n[d]\n# x\nx = 1\n# name\nname = 1\n",
            "# mine\na = 1\nb = 2\n\n# c\nc = 3\n\n\nd = 4 # d\n\n# e\n\ne = 5\nf = 6\n\n# end\n",
            "[t]\n\na = 1\n\nb = 2\nc = 3\n\n\n# d\nd = 4\n\n[u]\na = 1\n# below\n[v]\n# w\n\n# x\n[w.a]\nb = 1\n\n\n",
            "l = [1, 2, # two\n  3, 4,\n  # five\n  5,\n  6, 7 # seven\n]\nm = [ 1 , 2 , 3 ]\nn = [\n  1,\n\n  2\n]\n",
            "l = [\n  # one\n  1 # 1\n  , 2,\n  3 # 3\n  , 4 # 4\n  ,\n  5\n]\n",
            "a = { b.c = 1, b.d = 2, e = 3, f.g.h = 4, f.g.i = 5 }\nb.a.c = 1\nb.a.d = 2\n\nb.b = 1\n",
            "a = { b.c = 1, x = 2, b.a = 3 }\nc = [{ a.x = 1, b.c.a = 2, a.c = 3, b.x = 4, b.c.x = 5 }, {\n  a.x = 1, # one\n\n  # x\n  x = 2, a.c = 3,\n  # name\n  name = 4, # four\n  a.a = 5\n}]\n",
            "a = {\n  # c\n  b.c = 1 # 1\n  # x\n  , # more\n  x = 2 # 2\n  # a\n  , b.a = 3,\n  # name\n  name = 4 # 4\n  # x\n  ,\n  b.x = 5 # 5\n  , y = 6, d.c = 7,\n  d.a = 8 }\n",
            "[[i]]\nx = 1\n\n[[i]]\nx = 2\n[i.y]\nz = 1\n# z\n\n[[i]]\n# only\n\n[k.i]\nx = 1\n\n[k]\nx = 2\n",
            "\r\n[a]\r\nx = 1\r\n\r\n\r\n[b]\r\ny = [1, 2]\r\nz = { a = 1, b = 2 }\r\n",
        ];
        let paths = [
            "[*]",
            "[*][*]",
            "[*][*][*]",
            "[*][*][*][*]",
            "[**].a",
            "[**].x",
            "[**].name",
            "[**].c",
        ];
        // a comment beside or above two entries of a line only stays if both go at once
        fn is_like(dialect: Dialect, one: &str, many: &str) -> bool {
            use crate::TokenKind::{Break, Comment, Space};
            let tokens = |text: &str, are_comments: bool| -> Vec<String> {
                let tree = dialect.parse(text).valid().unwrap();
                let tokens = tree.tokens().iter().filter(|token| match token.kind {
                    Break | Space => false,
                    kind => (kind == Comment) == are_comments,
                });
                tokens.map(|token| tree.raw(token.span).to_string()).collect()
            };
            let (fewer, more) = (tokens(one, true), tokens(many, true));
            let mut rest = more.iter();
            one == many
                || fewer.len() < more.len()
                    && fewer.iter().all(|comment| rest.any(|other| other == comment))
                    && tokens(one, false) == tokens(many, false)
        }
        let (mut count, mut same) = (0, 0);
        let toml = MORE.iter().chain(&TOML).map(|text| (Dialect::Toml, text));
        let hcl = HCL.iter().map(|text| (Dialect::Hcl(crate::Hcl::Plain), text));
        for (dialect, text) in toml.chain(hcl) {
            let tree = dialect.parse(text).valid().unwrap();
            for path in paths {
                let from_start = every(&tree, path);
                let from_end: Vec<_> = from_start.iter().rev().cloned().collect();
                let half = |start: usize| from_end.iter().skip(start).step_by(2).cloned().collect::<Vec<_>>();
                let mixed = [half(1), half(0)].concat();
                for places in [half(0), half(1), from_end, mixed, from_start] {
                    let [one, some, many] = [1, 3, usize::MAX].map(|most| {
                        let mut editor = Editor::new(&tree).unwrap();
                        let done = editor.delete_at_once(dialect, &places, most).map(drop);
                        done.map_err(|(document, problem)| (document, problem.to_string(), problem.code))?;
                        let done = editor.finish().unwrap();
                        let notes: Vec<_> = done.notes.iter().map(ToString::to_string).collect();
                        Ok::<_, (usize, String, &str)>((done.text, done.changes, notes))
                    });
                    for other in [some, many] {
                        let (one, other) = match (&one, &other) {
                            (Ok(one), Ok(other)) => (one, other),
                            _ => {
                                assert_eq!(one, other, "{places:?} in {text:?}");
                                continue;
                            }
                        };
                        assert_eq!((&one.1, &one.2), (&other.1, &other.2), "{places:?} in {text:?}");
                        let is_like = is_like(dialect, &one.0, &other.0);
                        assert!(is_like, "{places:?} in {text:?}: {:?} and {:?}", one.0, other.0);
                        same += usize::from(one.0 == other.0);
                        count += 1;
                    }
                }
            }
        }
        assert!(count > 1000 && count - same < count / 10, "{same} of {count}");
    }

    #[test]
    fn many_places_in_toml_are_proven_once() {
        let package = |number| format!("p{number} = {{ version = \"1.0\", features = [\"a\", \"b\"] }} # {number}\n");
        let text = format!("[dependencies]\n{}", (0..100).map(package).collect::<String>());
        let tree = crate::toml::parse_toml(&text).valid().unwrap();
        for (path, value) in [
            ("dependencies[**].version", "2.0"),
            ("dependencies[*].path", "2.0"),
            ("dependencies[*].features", "[\"a\", \"c\"]"),
            ("dependencies[*]", "{\"version\": \"2.0\"}"),
        ] {
            let mut places = every(&tree, path);
            // the table around all the others has to wait for them
            places.push((0, "dependencies.new".parse().unwrap()));
            let targets = places
                .iter()
                .enumerate()
                .map(|(number, (_, path))| crate::toml::Target { number, path, value });
            let targets: Vec<_> = targets.collect();
            let round = crate::toml::set(&text, &targets, OPTIONS).unwrap().unwrap();
            assert_eq!((round.done.len(), round.rest), (100, vec![100]), "{path}");
        }
        for path in ["dependencies[**].version", "dependencies[*]"] {
            let places = every(&tree, path);
            let places: Vec<_> = places.iter().rev().map(|(_, path)| path).enumerate().collect();
            let round = crate::toml::delete(crate::toml::Dialect::Toml, &text, &places)
                .unwrap()
                .unwrap();
            assert_eq!((round.done.len(), round.rest.len()), (100, 0), "{path}");
        }
    }

    #[test]
    fn messages_have_the_true_path_and_the_line_of_the_old_text() {
        let item = "  - b: 1\n    c: 1\n    # x\n\n    d: 1\n";
        let text = format!("a:\n{}  - 3\nc: 1\n# y\n", item.repeat(3));
        let from_start = ["a[0].c", "a[1].c", "a[2].c", "c"].map(|path| (0, path.parse().unwrap()));
        for few in [1, FEW] {
            let done = changed(&text, &from_start, None, few).unwrap();
            let notes: Vec<_> = done.notes.iter().map(ToString::to_string).collect();
            assert_eq!(
                notes,
                [
                    "line 4, column 5: the comment below a[0].c goes with it: # x",
                    "line 9, column 5: the comment below a[1].c goes with it: # x",
                    "line 14, column 5: the comment below a[2].c goes with it: # x",
                    "line 19, column 1: the comment below c goes with it: # y",
                ]
            );
        }
    }

    #[test]
    fn a_problem_names_its_document_and_changes_nothing() {
        let text = "a: 1\n---\na: &x 1\nb: *x\n---\na: 1\n";
        let tree = parse(text).valid().unwrap();
        for few in [1, FEW] {
            let mut editor = Editor::new(&tree).unwrap();
            let failed = editor.step_in_places(&targets("a", 0..3), &delete_target, few, &|_| Vec::new());
            let (document, problem) = failed.unwrap_err();
            assert_eq!((document, problem.code), (1, "lost-anchor"));
            assert_eq!(problem.place.unwrap().line, 4);
            assert_eq!(editor.text(), text);
        }
        // the first pair needs the whole text
        let tree = parse("[a: 1, {a: 1}, a: 1, a: 1]\n").valid().unwrap();
        let places: Vec<_> = every(&tree, "[*].b").into_iter().rev().collect();
        let set = |text: &Places, target: &Target| set(text, target.document, &target.path, &"1".into(), OPTIONS);
        let mut editor = Editor::new(&tree).unwrap();
        let failed = editor.step_in_places(&places, &set, 1, &|_| Vec::new());
        let message = failed.unwrap_err().1.message;
        assert!(message.starts_with("[0].b cannot be added"), "{message}");
        let tree = parse(text).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        let twice = [targets("a", [0]), targets("b", [0])].concat();
        editor.set_in_documents(&twice, "2", OPTIONS).unwrap();
        assert!(editor.text().starts_with("a: 2\nb: 2\n---\n"));
    }

    #[test]
    fn entries_move_in_pieces_as_one_after_the_other() {
        let yaml = |number: usize| {
            let extra = [
                "",
                "    # e\n    e: 1\n",
                "\n    # f\n    f: 1\n    g: 2\n",
                "    <<: *x\n",
            ][number % 4];
            format!(
                "  s{number}: # s\n    # l\n    l: [{number}] # {{{{ x }}}}\n    d:\n      x: 1\n      # y: 1\n{extra}"
            )
        };
        let entries = |count: usize| (0..count).map(yaml).collect::<String>();
        let json = |comment: &str| {
            let entry = |number: usize| {
                format!("    \"s{number}\": {{{comment}\n      \"l\": [{number}],\n      \"d\": {{\"x\": 1}}\n    }}")
            };
            let entries: Vec<String> = (0..12).map(entry).collect();
            format!("{{\n  \"m\": {{\n{}\n  }}\n}}\n", entries.join(",\n"))
        };
        for (text, from, to) in [
            (format!("x: &x {{l: 1}}\nm:\n{}", entries(12)), "m[*].l", "d.l"),
            (
                format!("x: &x {{l: 1}}\nm: &m\n{}n: *m\n", entries(12)),
                "m[*].l",
                "d.l",
            ),
            (
                format!("---\nx: &x {{b: 1}}\nm:\n{}", entries(3)).repeat(4),
                "m[*].l",
                "d.k",
            ),
            ("---\na: {l: 1}\nd: {}\n".repeat(12), "a.l", "d.l"),
            ("{\"a\": {\"l\": 1}, \"d\": {}}\n".repeat(12), "a.l", "d.l"),
            ("- l: 1 # l\n  d: {}\n".repeat(12), "[*].l", "d.l"),
            (json(""), "m[*].l", "d.l"),
            (json(" // s"), "m[*].l", "d.l"),
            (json("\n      // l"), "m[*].l", "d.l"),
        ] {
            let tree = if text.starts_with("{\"a") {
                parse_as(&text, Json::Lines).valid().unwrap()
            } else {
                read(&text).valid().unwrap()
            };
            let to: Path = to.parse().unwrap();
            let moves = every(&tree, from).into_iter().rev().map(|(document, path)| {
                let depth = path.steps().len() - 1 - usize::from(from == "a.l");
                let around = path.steps().iter().take(depth).cloned();
                (
                    document,
                    path.clone(),
                    around.chain(to.steps().iter().cloned()).collect(),
                )
            });
            let moves: Vec<(usize, Path, Path)> = moves.collect();
            assert_eq!(moves.len(), 12, "{text}");
            let [one, many] = [1_000, 1].map(|few| {
                let mut editor = Editor::new(&tree).unwrap();
                editor.move_with(&moves, few).map_err(|(_, problem)| problem)?;
                let done = editor.finish()?;
                let notes: Vec<String> = done.notes.iter().map(ToString::to_string).collect();
                Ok::<_, Problem>((done.text, done.changes, notes))
            });
            assert_ne!(one.as_ref().unwrap().0, text);
            assert_eq!(one, many, "{text}");
        }
    }

    #[test]
    fn many_entries_move_quickly() {
        let start = std::time::Instant::now();
        let document = "---\nkind: A\nmetadata:\n  labels: {a: b} # c\nspec:\n  v: 1\n".repeat(1_000);
        let entry = |number: usize| format!("  s{number}:\n    labels: {{a: b}} # c\n    deploy:\n      v: 1\n");
        let entries = format!("s:\n{}", (0..1_000).map(entry).collect::<String>());
        for (text, from, to) in [
            (document, "metadata.labels", "spec.labels"),
            (entries, "s[*].labels", "deploy.labels"),
        ] {
            let tree = parse(&text).valid().unwrap();
            let places = every(&tree, from).into_iter().rev();
            let moves = places.map(|(document, path)| {
                let around = path.steps().iter().take(path.steps().len() - 1).cloned();
                let to: Path = to.parse().unwrap();
                let around: Path = if document > 0 || from.starts_with('m') {
                    Path::default()
                } else {
                    around.collect()
                };
                (
                    document,
                    path,
                    around.steps().iter().chain(to.steps()).cloned().collect(),
                )
            });
            let moves: Vec<(usize, Path, Path)> = moves.collect();
            let mut editor = Editor::new(&tree).unwrap();
            editor.move_in_documents(&moves).unwrap();
            let done = editor.finish().unwrap();
            assert_eq!(done.changes.len(), 1_000);
            assert_eq!(done.text.lines().count(), text.lines().count());
        }
        // more than a minute if each entry reads the whole text
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    }

    #[test]
    fn many_places_are_changed_quickly() {
        let start = std::time::Instant::now();
        let text = "---\nkind: A\nmetadata: {name: x}\n# c\nv: 1\n".repeat(3_000);
        let tree = parse(&text).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        for _ in 0..2 {
            editor.set_in_documents(&targets("v", 0..3_000), "2", OPTIONS).unwrap();
        }
        editor.delete_in_documents(&targets("kind", 0..3_000)).unwrap();
        assert_eq!(
            editor.finish().unwrap().text,
            "---\nmetadata: {name: x}\n# c\nv: 2\n".repeat(3_000)
        );
        let entry = |number: usize| format!("  s{number}:\n    kind: A\n    v: 1 # c\n    l: [1]\n\n");
        let text = format!("s:\n{}", (0..3_000).map(entry).collect::<String>());
        let tree = parse(&text).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        for _ in 0..2 {
            editor.set_in_documents(&every(&tree, "s[*].v"), "2", OPTIONS).unwrap();
        }
        editor.delete_in_documents(&every(&tree, "s[*].kind")).unwrap();
        assert_eq!(
            editor.finish().unwrap().text,
            text.replace("v: 1", "v: 2").replace("    kind: A\n", "")
        );
        assert!(start.elapsed().as_secs() < 60);
    }

    #[test]
    fn all_entries_of_a_json_file_are_changed_quickly() {
        let start = std::time::Instant::now();
        let entry = |number: usize| format!("  \"s{number}\": 1");
        let entries: Vec<_> = (0..2_000).map(entry).collect();
        let text = format!("{{\n{}\n}}\n", entries.join(",\n"));
        let tree = parse_as(&text, Json::Expected).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        editor.set_in_documents(&every(&tree, "[*]"), "2", OPTIONS).unwrap();
        assert_eq!(editor.text, text.replace(": 1", ": 2"));
        editor.delete_in_documents(&every(&tree, "[*]")).unwrap();
        assert_eq!(editor.finish().unwrap().text, "{}\n");
        // each piece had as many blanks in front of it as the line is long
        let text = format!("[{}]\n", vec!["1"; 8_000].join(","));
        let tree = parse_as(&text, Json::Expected).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        editor.set_in_documents(&every(&tree, "[*]"), "2", OPTIONS).unwrap();
        assert_eq!(editor.finish().unwrap().text, text.replace('1', "2"));
        assert!(start.elapsed().as_secs() < 60);
    }
}
