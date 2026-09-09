//! Changes of a TOML text. Each one is proven by reading the new text again.

use super::data::Data;
use super::form::{self, Headers, fitted, from_yaml};
use super::packages::{is_for_dependencies, is_package, note_about_features, stands_beside_version};
use super::packages::{place_in_order, place_of_requirement};
use super::reader::DEEPEST;
use super::rename::keys_of;
use super::replace::{in_brackets as with_contents, replace as replace_steps};
use super::scalar::{NORMAL, Quotes, Type, is_bare_key, type_of, written, written_key};
use super::{Dialect, Hcl, Origin, Statement, hcl, hcl_add, hcl_replace, kind_of, parse_toml};
use crate::change::{Action, Change, Changed, Edit, apply};
use crate::editor::{Done, ReadAs, SetOptions};
use crate::expected::Checked;
use crate::find::{Found, plural};
use crate::lines::{
    blanks_before, first_break, is_first_on_line, line_end, line_start_of_text, next_line, slice, text_start,
};
use crate::parser::parse_json_value;
use crate::path::{Path, Position, Step};
use crate::problem::{Advice, Note, Problem, Result};
use crate::proof::{MISTAKE, Proof};
use crate::second_opinion::{self, SecondOpinion};
use crate::suggest::path_of;
use crate::text::Span;
use crate::tree::{Comment, Kind, NodeId, Tree};
use crate::write::shortened;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

/// A text with the edits that lead to it.
pub(super) struct Plan {
    pub(super) edits: Vec<Edit>,
    pub(super) notes: Vec<Note>,
    pub(super) changes: Vec<Change>,
    pub(super) expected: Data,
}

/// A place with its new value.
pub(crate) struct Target<'step> {
    pub(crate) number: usize,
    pub(crate) path: &'step Path,
    pub(crate) value: &'step str,
}

/// The new text after changes that do not touch each other.
pub(crate) struct Round {
    pub(crate) text: String,
    pub(crate) checked: Checked,
    pub(crate) edits: Vec<Edit>,
    /// What each place did, with its number.
    pub(crate) done: Vec<(usize, Change, Vec<Note>)>,
    /// The places that need the new text.
    pub(crate) rest: Vec<usize>,
}

/// What one place does.
struct Single {
    edits: Vec<Edit>,
    notes: Vec<Note>,
    change: Change,
}

/// A new value as somebody typed it, or one that is TOML already and may bring what is missing on its way.
#[derive(Clone, Copy)]
enum New<'new> {
    Typed(&'new str, SetOptions),
    Ready(&'new Value),
}

impl New<'_> {
    fn value(self, tree: &Tree, path: &Path, old: Option<NodeId>) -> Result<Value> {
        match self {
            New::Typed(text, options) => new_value(tree, path, old, text, options.read_as),
            New::Ready(value) => Ok(value.clone()),
        }
    }

    /// The text that somebody typed without `--text` and `--yaml`.
    fn guessed(&self) -> Option<&str> {
        match self {
            New::Typed(text, options) if options.read_as == ReadAs::LikeBefore => Some(text),
            _ => None,
        }
    }

    fn creates_path(&self) -> bool {
        matches!(self, New::Ready(_)) || matches!(self, New::Typed(_, options) if options.creates_path)
    }
}

/// Sets as many values as possible at once, and proves the whole text only then. A problem comes with the number of its place.
/// `None` if they have to be set one after the other.
pub(crate) fn set(
    text: &str,
    targets: &[Target],
    options: SetOptions,
) -> std::result::Result<Option<Round>, (usize, Problem)> {
    let first = targets.first().map_or(0, |target| target.number);
    let at_first = |problem| (first, problem);
    let tree = parse_toml(text).valid().map_err(at_first)?;
    let mut expected = Data::of(&tree, root(&tree).map_err(at_first)?);
    let whole = Whole::new(&tree);
    let mut areas = Areas::default();
    let (mut edits, mut done, mut rest) = (Vec::new(), Vec::new(), Vec::new());
    for Target { number, path, value } in targets {
        let found = tree.find(0, path);
        let area = match &found {
            Ok(found) => found.value,
            Err(_) => closest(&tree, path).0,
        };
        if !areas.add(&tree, area) {
            rest.push(*number);
            continue;
        }
        let new = New::Typed(value, options);
        let single = match found {
            Ok(found) => match new.value(&tree, path, Some(found.value)) {
                Ok(value) if needs_steps(&tree, found.value, &value) => {
                    if let Some(single) = change_in_brackets(&tree, path, found.value, &value, &mut expected) {
                        Ok(single)
                    } else if !done.is_empty() || !rest.is_empty() {
                        rest.push(*number);
                        continue;
                    } else {
                        let done = replace_steps(&tree, path, found.value, &value).map_err(at_first)?;
                        return Ok(Some(Round::alone(text, targets, done)));
                    }
                }
                Ok(value) => replace(&tree, path, &found, value, new.guessed(), &mut expected),
                Err(problem) => Err(problem),
            },
            Err(problem) if problem.is_missing() => add(&whole, path, new, problem, &mut expected),
            Err(problem) => Err(problem),
        };
        let single = match single {
            Ok(single) => single,
            // one before it could fail too
            Err(_) if !rest.is_empty() => return Ok(None),
            Err(problem) => return Err((*number, problem)),
        };
        edits.extend(single.edits);
        done.push((*number, single.change, single.notes));
    }
    edits.sort_by_key(|edit| edit.span);
    let proven = apply(text, &edits).and_then(|text| {
        let checked = compare(&tree, &edits, &expected, &text)?;
        Ok((text, checked))
    });
    match proven {
        Ok((text, checked)) => Ok(Some(Round {
            text,
            checked,
            edits,
            done,
            rest,
        })),
        Err(problem) if done.len() == 1 => Err((first, problem)),
        Err(_) => Ok(None),
    }
}

/// Sets one value of HCL.
pub(crate) fn set_in_hcl(dialect: Dialect, text: &str, path: &Path, value: &str, options: SetOptions) -> Result<Done> {
    let tree = dialect.parse(text).valid()?;
    let mut expected = Data::of(&tree, root(&tree)?);
    let new = New::Typed(value, options);
    let single = match tree.find(0, path) {
        Ok(found) if tree.is_block(found.value) || tree.is_list_of_blocks(found.value) => {
            return hcl_replace::replace(&tree, path, found.value, value, options.read_as);
        }
        Ok(found) => {
            let value = new.value(&tree, path, Some(found.value))?;
            if tree.node(found.value).is_collection() && tree.origin(found.value) != Some(Origin::Inline) {
                let message = format!(
                    "{} is more than one block, and only a single one can be replaced",
                    path.name()
                );
                let problem = Problem::new("whole-table", message, "name a key in it, or delete it first");
                return Err(problem.at(tree.place_of(found.value)));
            }
            replace(&tree, path, &found, value, new.guessed(), &mut expected)?
        }
        Err(problem) if problem.is_missing() => {
            if let Some(done) = hcl_replace::add_with_blocks(&tree, path, value, options)? {
                return Ok(done);
            }
            add(&Whole::new(&tree), path, new, problem, &mut expected)?
        }
        Err(problem) => return Err(problem),
    };
    let plan = Plan {
        edits: single.edits,
        notes: single.notes,
        changes: vec![single.change],
        expected,
    };
    prove(&tree, plan)
}

/// True for a whole table, and for a map or a list from JSON or YAML in place of another one. What is typed as TOML has its form already.
fn needs_steps(tree: &Tree, old: NodeId, new: &Value) -> bool {
    let is_given = tree.origin(old) == Some(Origin::Inline) && !new.has_free_form;
    tree.node(old).is_collection() && !is_given
}

/// Only the lines of a value in brackets that are different. `None` if it changes in a round of its own.
fn change_in_brackets(tree: &Tree, path: &Path, old: NodeId, new: &Value, expected: &mut Data) -> Option<Single> {
    let (text, data, notes) = with_contents(tree, old, new)?;
    let span = tree.node(old).span;
    let start = span.start as usize;
    let edit = between(tree.raw(span), &text).map(|edit| Edit {
        span: Span::new(start + edit.span.start as usize, start + edit.span.end as usize),
        ..edit
    });
    expected.set(path, data);
    Some(Single {
        edits: edit.into_iter().collect(),
        notes,
        change: change(path, Action::Replace(new.text.clone())),
    })
}

impl Round {
    /// A whole table changes in a round of its own.
    fn alone(before: &str, targets: &[Target], done: Done) -> Round {
        let mut numbers = targets.iter().map(|target| target.number);
        let first = numbers.next().unwrap_or_default();
        let change = done
            .changes
            .into_iter()
            .map(|change| (first, change, done.notes.clone()));
        Round {
            done: change.collect(),
            edits: between(before, &done.text).into_iter().collect(),
            text: done.text,
            checked: done.checked,
            rest: numbers.collect(),
        }
    }
}

/// The lines that are different as one edit.
fn between(before: &str, after: &str) -> Option<Edit> {
    let (old, new) = (crate::lines::lines(before), crate::lines::lines(after));
    let same = |(one, two): &(&str, &str)| one == two;
    let start: usize = old.zip(new).take_while(same).map(|(line, _)| line.len()).sum();
    let (old, new) = (slice(before, start, before.len()), slice(after, start, after.len()));
    let (one, two): (Vec<&str>, Vec<&str>) = (crate::lines::lines(old).collect(), crate::lines::lines(new).collect());
    let ends = one
        .iter()
        .rev()
        .copied()
        .zip(two.iter().rev().copied())
        .take_while(same);
    let end: usize = ends.map(|(line, _)| line.len()).sum();
    (before != after).then(|| Edit {
        span: Span::new(start, before.len() - end),
        text: slice(new, 0, new.len() - end).to_string(),
    })
}

/// Sets one value that is TOML already. This is one step of a larger change.
pub(super) fn set_value(text: &str, path: &Path, value: &Value) -> Result<String> {
    let tree = parse_toml(text).valid()?;
    let mut expected = Data::of(&tree, root(&tree)?);
    let new = New::Ready(value);
    let single = match tree.find(0, path) {
        Ok(found) => replace(&tree, path, &found, value.clone(), None, &mut expected)?,
        Err(problem) if problem.is_missing() => add(&Whole::new(&tree), path, new, problem, &mut expected)?,
        Err(problem) => return Err(problem),
    };
    step(&tree, single.edits, expected)
}

fn step(tree: &Tree, edits: Vec<Edit>, expected: Data) -> Result<String> {
    let plan = Plan {
        edits,
        notes: Vec::new(),
        changes: Vec::new(),
        expected,
    };
    prove(tree, plan).map(|done| done.text)
}

/// Gives values that are there new ones, all in one step.
pub(super) fn set_all(tree: &Tree, values: Vec<(NodeId, Value)>) -> Result<String> {
    let mut expected = Data::of(tree, root(tree)?);
    let mut edits = Vec::new();
    for (old, value) in values {
        edits.push(Edit {
            span: tree.node(old).span,
            text: value.in_place_of(tree, old),
        });
        expected.set(&path_of(tree, old), value.data);
    }
    step(tree, edits, expected)
}

/// Adds an item to a list, in front of the one that has this place now.
pub(super) fn insert(text: &str, list: &Path, place: usize, value: Value) -> Result<String> {
    let tree = parse_toml(text).valid()?;
    let around = tree.find(0, list)?.value;
    let count = tree.children(around).count();
    let mut expected = Data::of(&tree, root(&tree)?);
    if !expected.insert(list, place, value.data.clone()) {
        let message = format!("{list} has only {}", plural(count, "item"));
        return Err(Problem::new("no-such-item", message, ""));
    }
    let adding = Adding {
        tree: &tree,
        whole: &Whole::new(&tree),
        around,
        path_around: list.clone(),
        missing: &[Step::NewItem],
        value: value.with_quotes_beside(&tree, around),
        place: Some(place).filter(|place| *place < count),
        newline: first_break(text),
    };
    step(&tree, adding.edits()?, expected)
}

/// The values that change in one round. None of them is in another one.
#[derive(Default)]
struct Areas {
    taken: HashSet<NodeId>,
    around: HashSet<NodeId>,
}

impl Areas {
    /// False if this value is in one that changes before it, or around it. The ones behind it have to wait for it in any case.
    fn add(&mut self, tree: &Tree, id: NodeId) -> bool {
        let above = || std::iter::successors(tree.parent(id), |id| tree.parent(*id));
        let is_free = !self.around.contains(&id) && !self.taken.contains(&id);
        let is_free = is_free && !above().any(|id| self.taken.contains(&id));
        self.taken.insert(id);
        self.around.extend(above());
        is_free
    }
}

pub(crate) fn delete(dialect: Dialect, text: &str, path: &Path) -> Result<Done> {
    let tree = dialect.parse(text).valid()?;
    let plan = remove(&tree, path)?;
    let value = tree.find(0, path)?.value;
    let mut done = prove(&tree, plan).map_err(|problem| {
        let around = std::iter::successors(Some(value), |id| tree.parent(*id));
        let mut origins = around.filter_map(|id| tree.origin(id));
        // { a.b = 1, x = 2, a.c = 3 }
        if origins.any(|origin| origin == Origin::Dotted) && origins.any(|origin| origin == Origin::Inline) {
            let message = format!("{path} is in brackets where the keys of one table stand apart");
            return Problem::new("no-place", message, "delete it by hand").at(tree.place_of(value));
        }
        problem
    })?;
    if tree.is_toml() {
        let after = parse_toml(&done.text);
        done.notes.extend(note_about_features(&tree, path, &after));
    }
    Ok(done)
}

/// Asks the second parser about the last text. It has to read it if it could read the first one.
pub(crate) fn finish(
    dialect: Dialect,
    original: &str,
    text: String,
    checked: Checked,
    changes: Vec<Change>,
    mut notes: Vec<Note>,
) -> Result<Changed> {
    let before = second_opinion::ask(&dialect.parse(original).valid()?)?;
    let after = second_opinion::ask(&dialect.parse(&text).valid()?)?;
    if let (SecondOpinion::Agrees, SecondOpinion::Refused(reason)) = (&before, &after) {
        let message = format!("a second parser cannot read the new text ({reason})");
        return Err(Problem::new("second-opinion", message, MISTAKE));
    }
    let proof = Proof::known(checked, before.and(after));
    notes.extend(proof.note());
    Ok(Changed {
        text,
        changes,
        notes,
        proof,
    })
}

/// Reads the new text again. Its data and its comments have to be the expected ones.
pub(super) fn prove(tree: &Tree, plan: Plan) -> Result<Done> {
    let text = apply(tree.text(), &plan.edits)?;
    let checked = compare(tree, &plan.edits, &plan.expected, &text)?;
    Ok(Done {
        text,
        checked,
        changes: plan.changes,
        notes: plan.notes,
    })
}

fn compare(tree: &Tree, edits: &[Edit], expected: &Data, text: &str) -> Result<Checked> {
    let failed = |message: &str| Problem::new("other-data", message, MISTAKE);
    let after = tree.dialect().unwrap_or_default().parse(text);
    if let Some(problem) = after.problems().first() {
        if problem.code == "too-deep" {
            return Err(Problem::new("too-deep", problem.message.clone(), ""));
        }
        return Err(failed(&format!("the new text cannot be read: {}", problem.message)));
    }
    let data = Data::of(&after, root(&after)?);
    if data != *expected {
        return Err(failed("something outside of the change would be different"));
    }
    let mut old_places: Vec<Span> = edits.iter().map(|edit| edit.span).collect();
    old_places.sort_unstable();
    let new_places = places_after(edits);
    let old = tree.comments().filter(|comment| !is_in(&old_places, comment.span));
    let new = after.comments().filter(|comment| !is_in(&new_places, comment.span));
    let old: Vec<_> = old.map(|comment| tree.raw(comment.span)).collect();
    let new: Vec<_> = new.map(|comment| after.raw(comment.span)).collect();
    if old != new {
        return Err(Problem::new(
            "other-comment",
            "a comment would be lost or changed",
            MISTAKE,
        ));
    }
    Ok(Checked {
        nodes: data.count(),
        comments: old.len(),
    })
}

/// True if the span is in one of these, which are sorted and do not overlap.
fn is_in(places: &[Span], span: Span) -> bool {
    let next = places.partition_point(|place| place.start <= span.start);
    let place = next.checked_sub(1).and_then(|last| places.get(last));
    place.is_some_and(|place| place.contains(span))
}

/// Where the replacements are in the new text.
fn places_after(edits: &[Edit]) -> Vec<Span> {
    let mut sorted: Vec<&Edit> = edits.iter().collect();
    sorted.sort_by_key(|edit| edit.span);
    let (mut added, mut removed) = (0, 0);
    let place = |edit: &Edit| {
        let start = edit.span.start as usize + added - removed;
        added += edit.text.len();
        removed += edit.span.len();
        Span::new(start, start + edit.text.len())
    };
    sorted.into_iter().map(place).collect()
}

pub(super) fn root(tree: &Tree) -> Result<NodeId> {
    tree.first_root()
        .ok_or_else(|| Problem::new("no-such-document", "the text is empty", ""))
}

/// A new value as it is written, with its data.
#[derive(Clone)]
pub(super) struct Value {
    pub(super) text: String,
    pub(super) data: Data,
    pub(super) kind: &'static str,
    is_collection: bool,
    /// A map as `key = value` lines, for an item of `[[name]]`.
    lines: Option<Vec<String>>,
    /// True if it was JSON or YAML, so its form in TOML is not given.
    pub(super) has_free_form: bool,
    /// What is in a map, for a block of HCL.
    pub(super) entries: Option<Vec<(String, Value)>>,
    /// How many words in a map or a list of HCL got quotes.
    quoted: usize,
    /// The first names of expressions that can also be texts.
    unsure: Vec<String>,
}

impl Value {
    fn text(text: &str, quotes: Quotes, newline: &str) -> Value {
        Value {
            text: written(text, quotes, newline),
            data: Data::Single(Type::Text.name(), text.to_string()),
            kind: Type::Text.name(),
            is_collection: false,
            lines: None,
            has_free_form: false,
            entries: None,
            quoted: 0,
            unsure: Vec::new(),
        }
    }

    /// Reads a value as TOML.
    pub(super) fn read(text: &str, newline: &str) -> Result<Value> {
        let text = text.trim_matches([' ', '\t', '\r', '\n']);
        let whole = format!("v={}", crate::lines::with_breaks(text, newline));
        let tree = parse_toml(&whole).valid().map_err(Problem::without_place)?;
        let mut entries = tree.entries(root(&tree)?);
        let node = match (entries.next(), entries.next()) {
            (Some((_, node)), None) if tree.node(node).span.end as usize == whole.len() => node,
            _ => {
                let message = "the new value is more than one value";
                return Err(Problem::new(
                    "several-values",
                    message,
                    "leave its comment and other lines out",
                ));
            }
        };
        let is_map = tree.node(node).kind == Kind::Map;
        let lines = || {
            let text = |(key, value): (NodeId, NodeId)| {
                let key = written_key(&tree.value(key));
                format!("{key} = {}", tree.raw(tree.node(value).span))
            };
            // a longer key has no value of its own to show
            let is_simple = tree
                .entries(node)
                .all(|(_, value)| tree.origin(value) != Some(Origin::Dotted));
            is_simple.then(|| tree.entries(node).map(text).collect())
        };
        Ok(Value {
            text: slice(&whole, 2, whole.len()).to_string(),
            data: Data::of(&tree, node),
            kind: kind_of(Dialect::Toml, tree.raw(tree.node(node).span)),
            is_collection: tree.node(node).is_collection(),
            lines: is_map.then(lines).flatten(),
            has_free_form: false,
            entries: None,
            quoted: 0,
            unsure: Vec::new(),
        })
    }

    /// Reads a map or a list as TOML, or as JSON or YAML if it is no TOML. The path is the one of the value.
    fn read_collection(text: &str, path: &Path, newline: &str) -> Result<Value> {
        let problem = match Value::read(text, newline) {
            Ok(value) => return Ok(value),
            Err(problem) => problem,
        };
        let is_text = |below: &Path, kind| {
            let path = path.steps().iter().chain(below.steps()).cloned().collect();
            is_version(&path, kind) || is_variable(&path, kind)
        };
        let text = from_yaml(text, is_text).unwrap_or(Err(problem))?;
        Ok(Value {
            has_free_form: true,
            ..Value::read(&text, newline)?
        })
    }

    /// The quotes of the last item in the list, for a text that has none of its own.
    fn with_quotes_beside(self, tree: &Tree, list: NodeId) -> Value {
        let last = tree
            .children(list)
            .last()
            .filter(|_| tree.node(list).kind == Kind::List);
        let beside = last.map(|last| tree.raw(tree.node(last).span));
        match (beside.filter(|beside| beside.starts_with('\'')), &self.data) {
            (Some(beside), Data::Single(kind, text)) if self.has_free_form && *kind == Type::Text.name() => {
                Value::text(text, Quotes::of(beside), first_break(tree.text()))
            }
            _ => self,
        }
    }

    /// The text for the place of an old value. In brackets it stays on one line.
    fn in_place_of(&self, tree: &Tree, old: NodeId) -> String {
        let around = tree.parent(old).and_then(|around| tree.origin(around));
        if around == Some(Origin::Inline) {
            return self.text.clone();
        }
        let start = tree.node(old).span.start as usize;
        self.fitted(tree, slice(tree.text(), line_start_of_text(tree.text(), start), start))
    }

    /// The text, with a line for each item of a long list. `before` is the start of its line.
    fn fitted(&self, tree: &Tree, before: &str) -> String {
        if !self.has_free_form || !form::is_long(before, &self.text) {
            return self.text.clone();
        }
        let whole = format!("v={}", self.text);
        let new = parse_toml(&whole);
        let node = new.first_root().and_then(|root| new.entries(root).next());
        match node {
            Some((_, node)) => {
                let around = indent_of(before, before.len() - before.trim_start().len());
                let below = indent_in_lists(tree);
                fitted(&new, node, before, first_break(tree.text()), (around, below))
            }
            None => self.text.clone(),
        }
    }
}

/// The indentation of the items below their list, as in the first list of the file that has such lines.
fn indent_in_lists<'text>(tree: &Tree<'text>) -> &'text str {
    let text = tree.text();
    let below = |list: NodeId| {
        let node = tree.node(list);
        let item = tree.children(list).next().filter(|_| node.kind == Kind::List)?;
        let (start, item) = (node.span.start as usize, tree.node(item).span.start as usize);
        let indent = indent_of(text, item).strip_prefix(indent_of(text, start))?;
        (is_first_on_line(text, item) && !indent.is_empty()).then_some(indent)
    };
    let mut nodes = tree.first_root().into_iter().flat_map(|root| tree.below(root));
    nodes.find_map(below).unwrap_or("    ")
}

/// Cargo and the tools of Python take a version only as a text, also `1` and `1.10`.
fn is_version(path: &Path, kind: Type) -> bool {
    let keys: Vec<&str> = path.steps().iter().filter_map(Step::as_key).collect();
    let Some((last, around)) = keys.split_last() else {
        return false;
    };
    let ends = ["-version", "_version"];
    let has_version = *last == "version" || ends.iter().any(|end| last.ends_with(end));
    let is_in = |keys: &[&str]| keys.last().is_some_and(|key| is_for_dependencies(key));
    match kind {
        Type::Integer | Type::Float if is_in(around) || *last == "edition" => true,
        Type::Integer => *last == "version" && around.iter().any(|key| is_for_dependencies(key)),
        Type::Float => has_version || *last == "requires-python",
        _ => false,
    }
}

/// A number for a variable such as `NODE_VERSION` has to be a text in Cargo, Netlify, Fly and others.
fn is_variable(path: &Path, kind: Type) -> bool {
    let around = path.steps().iter().rev().nth(1).and_then(Step::as_key);
    matches!(kind, Type::Integer | Type::Float) && matches!(around, Some("env" | "environment"))
}

fn is_step_for_dependencies(step: &Step) -> bool {
    step.as_key().is_some_and(is_for_dependencies)
}

/// What to know about a word that means something else in other languages.
fn note_about_word(path: &Path, value: &str) -> Option<Note> {
    let reason = match value {
        "True" | "False" | "TRUE" | "FALSE" => "TOML only knows true and false",
        "null" | "Null" | "NULL" | "None" | "~" => "TOML has no null",
        _ => return None,
    };
    Some(Note::new(format!("{path} is the text {value} now, because {reason}")))
}

/// A table or a list in brackets, if a text that is valid TOML is typed.
fn in_brackets_typed(value: &str, newline: &str) -> Option<Value> {
    let is_open = value.trim_start().starts_with(['{', '[']);
    is_open.then(|| Value::read(value, newline).ok()).flatten()
}

/// The same for HCL. A text stays a text, and in place of anything else a word such as `web` gets quotes.
fn new_expression(tree: &Tree, path: &Path, old: Option<&str>, value: &str, read_as: ReadAs) -> Result<Value> {
    let dialect = tree.dialect().unwrap_or(Dialect::Hcl(Hcl::Plain));
    let is_text = old.is_some_and(|old| kind_of(Dialect::Hcl(Hcl::Plain), old) == "a text");
    let as_text = match read_as {
        ReadAs::Text => true,
        ReadAs::LikeBefore => is_text || !hcl::is_expression_at(dialect, path, value),
        ReadAs::Yaml => false,
    };
    let mut quoted = 0;
    let text = if as_text {
        let long = old.and_then(|old| hcl::in_heredoc(old, value, first_break(tree.text())));
        long.unwrap_or_else(|| hcl::written(value, read_as == ReadAs::Text))
    } else {
        let value = value.trim_matches([' ', '\t', '\r', '\n']);
        let is_guess = read_as == ReadAs::LikeBefore;
        let from_json = is_guess.then(|| hcl_replace::from_json(value)).flatten();
        let is_other = is_guess && from_json.is_none() && value.starts_with(['[', '{']);
        let with_quotes = is_other.then(|| with_quotes(dialect, path, value)).flatten();
        match with_quotes {
            Some((text, count)) => {
                quoted = count;
                text
            }
            None => from_json.unwrap_or_else(|| value.to_string()),
        }
    };
    let whole = format!("v={text}\n");
    let tree = Dialect::Hcl(Hcl::Plain).parse(&whole).valid();
    let tree = tree.map_err(|problem| problem.without_place().during("the new value"))?;
    if let Some(problem) = second_opinion::mistake(&tree) {
        let hint = if read_as == ReadAs::LikeBefore {
            "--text writes it as a text"
        } else {
            ""
        };
        let problem = Problem {
            hint: hint.into(),
            ..problem
        };
        return Err(problem.without_place().during("the new value"));
    }
    let mut entries = tree.entries(root(&tree)?);
    let node = match (entries.next(), entries.next()) {
        (Some((_, node)), None) if tree.raw(tree.node(node).span) == text => node,
        (Some(_), None) if tree.comments().next().is_some() => {
            let message = "a comment stands beside the new value";
            return Err(Problem::new(
                "several-values",
                message,
                "leave it out, the one in the file stays",
            ));
        }
        _ => {
            let message = "the new value is more than one value";
            return Err(Problem::new(
                "several-values",
                message,
                "leave its comment and other lines out",
            ));
        }
    };
    let unsure = |id: &NodeId| hcl::unsure_root(tree.raw(tree.node(*id).span)).map(ToString::to_string);
    Ok(Value {
        quoted,
        unsure: single_values(&tree, node).iter().filter_map(unsure).collect(),
        ..value_of(&tree, node)
    })
}

/// A value of HCL with everything in it.
fn value_of(tree: &Tree, node: NodeId) -> Value {
    let text = tree.raw(tree.node(node).span);
    let kind = tree.node(node).kind;
    let entry = |(key, value)| (tree.value(key).into_owned(), value_of(tree, value));
    // a comment would be lost in a block
    let is_simple = kind == Kind::Map && tree.comments().next().is_none();
    Value {
        text: text.to_string(),
        data: Data::of(tree, node),
        kind: match kind {
            Kind::Map => "a map",
            Kind::List => "a list",
            _ => kind_of(Dialect::Hcl(Hcl::Plain), text),
        },
        is_collection: tree.node(node).is_collection(),
        lines: None,
        has_free_form: false,
        entries: is_simple.then(|| tree.entries(node).map(entry).collect()),
        quoted: 0,
        unsure: Vec::new(),
    }
}

/// The single values in a new map or list, or the new value itself. Not the keys.
fn single_values(tree: &Tree, node: NodeId) -> Vec<NodeId> {
    let collections = tree.below(node).filter(|id| tree.node(*id).is_collection());
    let values = collections.flat_map(|id| match tree.node(id).kind {
        Kind::Map => tree.entries(id).map(|(_, value)| value).collect::<Vec<_>>(),
        _ => tree.children(id).collect(),
    });
    let values = values.chain([node]);
    values.filter(|id| !tree.node(*id).is_collection()).collect()
}

/// Puts quotes around the words in a new map or list that would get them alone. Returns how many there are.
fn with_quotes(dialect: Dialect, path: &Path, text: &str) -> Option<(String, usize)> {
    let whole = format!("v={text}\n");
    let tree = Dialect::Hcl(Hcl::Plain).parse(&whole).valid().ok()?;
    let node = tree.entries(root(&tree).ok()?).next()?.1;
    let is_word = |id: &NodeId| {
        let raw = tree.raw(tree.node(*id).span);
        let steps = path_of(&tree, *id);
        let below = steps.steps().iter().skip(1);
        let place = path.steps().iter().chain(below).cloned().collect();
        !hcl::is_expression_at(dialect, &place, raw)
    };
    let words = single_values(&tree, node).into_iter().filter(is_word);
    let edits: Vec<Edit> = words
        .map(|id| Edit {
            span: tree.node(id).span,
            text: hcl::written(tree.raw(tree.node(id).span), false),
        })
        .collect();
    let new = apply(&whole, &edits).ok()?;
    let new = new.strip_prefix("v=")?.strip_suffix('\n')?;
    Some((new.to_string(), edits.len()))
}

/// A word that is no TOML is a text, as in YAML.
pub(super) fn new_value(tree: &Tree, path: &Path, old: Option<NodeId>, value: &str, read_as: ReadAs) -> Result<Value> {
    let newline = first_break(tree.text());
    if tree.is_hcl() {
        let old = old.map(|old| tree.raw(tree.node(old).span));
        return new_expression(tree, path, old, value, read_as);
    }
    let old = old.map(|old| tree.node(old));
    // an empty list has no items that could stay
    let is_list = old.is_some_and(|old| old.kind == Kind::List && old.first.is_some());
    // the text of a table can start with its name in quotes
    let old = old.filter(|old| !old.is_collection());
    let old = old.map(|old| tree.raw(old.span));
    let quotes = old.filter(|old| old.starts_with(['"', '\''])).map(Quotes::of);
    let text = || Value::text(value, quotes.unwrap_or(NORMAL), newline);
    let read = || {
        let new = Value::read_collection(value, path, newline)?;
        Ok(Value {
            has_free_form: new.has_free_form || is_list && is_json(value, Kind::List),
            ..new
        })
    };
    match read_as {
        ReadAs::Text => Ok(text()),
        // the text of a package is its version, and no version starts with a bracket
        ReadAs::LikeBefore if quotes.is_some() && is_package(path) => {
            Ok(read().ok().filter(|value| value.is_collection).unwrap_or_else(text))
        }
        ReadAs::LikeBefore if quotes.is_some() => Ok(in_brackets_typed(value, newline).unwrap_or_else(text)),
        ReadAs::Yaml => read().map_err(|problem: Problem| problem.during("the new value")),
        ReadAs::LikeBefore => match read() {
            Ok(new) => Ok(new),
            // a broken list is no text
            Err(problem) if value.trim_start().starts_with(['[', '{', '"', '\'']) => {
                Err(problem.during("the new value"))
            }
            Err(_) => Ok(text()),
        },
    }
}

/// `typed` is the text that somebody typed without a flag that says how to read it.
fn replace(
    tree: &Tree,
    path: &Path,
    found: &Found,
    mut new: Value,
    typed: Option<&str>,
    expected: &mut Data,
) -> Result<Single> {
    let old = tree.node(found.value);
    let mut notes = Vec::new();
    let is_guess = typed.is_some();
    let typed = typed.filter(|_| tree.is_toml());
    let was = kind_of(tree.dialect().unwrap_or_default(), tree.raw(old.span));
    let was = Some(was).filter(|was| !was.is_empty() && !old.is_collection());
    let text = Some(Type::Text.name());
    let is_word = Some(new.kind) == text && was != text;
    let is_map = |typed: &&str| !tree.value(found.value).starts_with('{') && is_json(typed, Kind::Map);
    if let Some(note) = typed.filter(|_| is_word).and_then(|typed| note_about_word(path, typed)) {
        notes.push(note);
    } else if let Some(was) = was.filter(|was| *was != new.kind && !new.is_collection) {
        let message = format!("{path} was {was} and is {} now", new.kind);
        notes.push(Note::new(message));
    } else if typed.is_some() && was == text && new.is_collection {
        let what = if new.text.starts_with('{') { "a table" } else { "a list" };
        let message = format!("{path} was a text and is {what} now, --text writes a text");
        notes.push(Note::new(message));
    } else if let Some(typed) = typed.filter(is_map).filter(|_| !new.is_collection) {
        let message = format!(
            "the old value is a text, so {} is written as a text too",
            shortened(typed)
        );
        notes.push(
            Note::new(message)
                .advise(Advice::ReadAsYaml)
                .at(tree.place_of(found.value)),
        );
    }
    if new.is_collection && is_guess {
        notes.extend(notes_on_words(tree, path, &new, ReadAs::LikeBefore));
    }
    let lost = comments_in(tree, old.span).len();
    if lost > 0 {
        let verb = if lost == 1 { "is" } else { "are" };
        let message = format!("{} in the old value {verb} gone", plural(lost, "comment"));
        notes.push(Note::new(message));
    }
    new.text = new.in_place_of(tree, found.value);
    let is_same = Data::of(tree, found.value) == new.data;
    let edits = if is_same {
        notes.clear();
        Vec::new()
    } else {
        vec![Edit {
            span: old.span,
            text: new.text.clone(),
        }]
    };
    if tree.is_hcl() {
        // [0] behind a single block is the block
        expected.set(&path_of(tree, found.value), new.data);
    } else {
        expected.set(path, new.data);
    }
    Ok(Single {
        edits,
        notes,
        change: change(path, Action::Replace(new.text)),
    })
}

fn comments_in<'tree>(tree: &'tree Tree, span: Span) -> &'tree [Comment] {
    let comments = tree.all_comments();
    let first = comments.partition_point(|comment| comment.span.start < span.start);
    let last = comments.partition_point(|comment| comment.span.end <= span.end);
    comments.get(first..last).unwrap_or_default()
}

pub(super) fn change(path: &Path, action: Action) -> Change {
    Change {
        document: 0,
        path: path.clone(),
        action,
    }
}

/// Where the lines of a table are.
struct Table<'tree, 'text> {
    tree: &'tree Tree<'text>,
    /// The header, `None` above the first one.
    header: Option<&'tree Statement>,
    entries: &'tree [Statement],
    /// The start of the comments above the next header, or the end of the text.
    end: usize,
}

impl<'tree, 'text> Table<'tree, 'text> {
    /// All tables in the order of the text. The first one has no header.
    fn all(tree: &'tree Tree<'text>) -> Vec<Table<'tree, 'text>> {
        let mut tables = Vec::new();
        let mut rest = tree.statements();
        let mut header = None;
        loop {
            let count = rest.iter().take_while(|statement| !statement.is_header).count();
            let (entries, after) = rest.split_at_checked(count).unwrap_or_default();
            let next = after.split_first();
            let end = next.map_or(tree.text().len(), |(next, _)| start_with_comments(tree, next.span));
            tables.push(Table {
                tree,
                header,
                entries,
                end,
            });
            let Some((next, after)) = next else {
                return tables;
            };
            (header, rest) = (Some(next), after);
        }
    }

    /// The end of the last line with a key, or of the header.
    fn last_line(&self) -> Option<usize> {
        let last = self.entries.last().or(self.header)?;
        Some(line_end(self.tree.text(), last.span.end as usize))
    }

    /// The end of the last line that is not empty.
    fn end_without_blanks(&self) -> usize {
        let text = slice(self.tree.text(), 0, self.end);
        let end = text.trim_end_matches([' ', '\t', '\r', '\n']).len();
        // blanks at the end of a line belong to it, above all in a comment
        if end == text_start(text) {
            end
        } else {
            line_end(text, end)
        }
    }
}

/// The start of a line with the comments directly above it. The ones at the start of the file belong to the file.
pub(super) fn start_with_comments(tree: &Tree, span: Span) -> usize {
    let text = tree.text();
    let start = line_start_of_text(text, span.start as usize);
    let comments = tree.all_comments();
    let before = comments.partition_point(|comment| comment.span.start < span.start);
    let mut first = start;
    for comment in comments.iter().take(before).rev() {
        let at = line_start_of_text(text, comment.span.start as usize);
        if !comment.has_own_line || next_line(text, comment.span.end as usize) != first {
            break;
        }
        first = at;
    }
    if first == text_start(text) { start } else { first }
}

/// A text and its tables. Many new keys look for their places here, so it is read only once.
struct Whole<'tree, 'text> {
    tree: &'tree Tree<'text>,
    lines: OnceCell<Lines<'tree, 'text>>,
}

struct Lines<'tree, 'text> {
    tables: Vec<Table<'tree, 'text>>,
    /// The table with the header of a node.
    own: HashMap<NodeId, usize>,
    /// The first header in a node.
    first_header: HashMap<NodeId, &'tree Statement>,
    /// The last table in a node.
    last_table: HashMap<NodeId, usize>,
    /// The last line `a.b = 1` that makes up the table `a`. A header such as `[a.b.c]` can add to it further down.
    last_dotted: HashMap<NodeId, &'tree Statement>,
    has_single_quotes: bool,
    /// The one of the items in a list with a line for each.
    list_indent: &'text str,
}

impl<'tree, 'text> Whole<'tree, 'text> {
    fn new(tree: &'tree Tree<'text>) -> Whole<'tree, 'text> {
        Whole {
            tree,
            lines: OnceCell::new(),
        }
    }

    fn lines(&self) -> &Lines<'tree, 'text> {
        self.lines.get_or_init(|| Lines::new(self.tree))
    }
}

impl<'tree, 'text> Lines<'tree, 'text> {
    fn new(tree: &'tree Tree<'text>) -> Lines<'tree, 'text> {
        let around = |id| std::iter::successors(Some(id), |id| tree.parent(*id));
        let has_single = |key: &Span| tree.raw(*key).starts_with('\'');
        let mut lines = Lines {
            tables: Table::all(tree),
            own: HashMap::new(),
            first_header: HashMap::new(),
            last_table: HashMap::new(),
            last_dotted: HashMap::new(),
            has_single_quotes: tree.statements().iter().flat_map(|line| &line.keys).any(has_single),
            list_indent: indent_in_lists(tree),
        };
        for (number, table) in lines.tables.iter().enumerate() {
            if let Some(header) = table.header {
                lines.own.entry(header.node).or_insert(number);
                for id in around(header.node) {
                    lines.first_header.entry(id).or_insert(header);
                    lines.last_table.insert(id, number);
                }
            }
            let owner = table.header.map(|header| header.node);
            for line in table.entries {
                let inside = around(line.node).take_while(|id| Some(*id) != owner);
                for id in inside.filter(|id| tree.origin(*id) == Some(Origin::Dotted)) {
                    lines.last_dotted.insert(id, line);
                }
            }
        }
        lines
    }

    fn table_of(&self, node: NodeId, root: Option<NodeId>) -> Option<&Table<'tree, 'text>> {
        let number = if Some(node) == root {
            Some(0)
        } else {
            self.own.get(&node).copied()
        };
        self.tables.get(number?)
    }
}

enum Neighbour<'tree> {
    Above(&'tree Statement),
    Below(&'tree Statement),
}

struct Adding<'a, 'tree, 'text> {
    tree: &'tree Tree<'text>,
    whole: &'a Whole<'tree, 'text>,
    /// What is there already.
    around: NodeId,
    path_around: Path,
    missing: &'a [Step],
    value: Value,
    /// The item in front of which a new one belongs, if not at the end.
    place: Option<usize>,
    newline: &'text str,
}

/// What is there of the way to a missing value.
fn closest(tree: &Tree, path: &Path) -> (NodeId, Path) {
    let mut depth = path.steps().len();
    loop {
        depth = depth.saturating_sub(1);
        let around: Path = path.steps().iter().take(depth).cloned().collect();
        if let Ok(found) = tree.find(0, &around) {
            return (found.value, around);
        }
    }
}

fn add(whole: &Whole, path: &Path, new: New, problem: Problem, expected: &mut Data) -> Result<Single> {
    let tree = whole.tree;
    let (around, path_around) = closest(tree, path);
    let depth = path_around.steps().len();
    let is_in_list = tree.node(around).kind == Kind::List;
    let missing = path.steps().iter().skip(depth).enumerate();
    // a step of a JSON Pointer can mean a key or the end of a list
    let missing = missing.map(|(number, step)| match step {
        Step::Pointer(_) if number == 0 && is_in_list => match step.as_position() {
            Some(Position::End) => Step::NewItem,
            _ => step.clone(),
        },
        Step::Pointer(key) if key == "-" && tree.is_hcl() => Step::NewItem,
        Step::Pointer(key) => Step::Key(key.clone()),
        step => step.clone(),
    });
    let missing: Vec<Step> = missing.collect();
    let is_block = tree.is_hcl() && tree.origin(around) != Some(Origin::Inline);
    let path: &Path = &path_around.steps().iter().chain(&missing).cloned().collect();
    let fits = match (tree.node(around).kind, missing.first()) {
        (Kind::Map, Some(step)) => step.as_key().is_some() || is_block && *step == Step::NewItem,
        (Kind::List, Some(step)) => step.as_position() == Some(Position::End),
        _ => false,
    };
    let becomes_table = is_package(&path_around) && type_of(tree.raw(tree.node(around).span)) == Some(Type::Text) && {
        let first = missing.first().and_then(Step::as_key);
        first.is_some_and(stands_beside_version)
    };
    if !fits && !becomes_table {
        return Err(problem);
    }
    if missing.len() > 1 && !new.creates_path() {
        let message = format!("{}. The rest of the path is missing too", problem.message);
        return Err(Problem {
            code: "missing-steps",
            message,
            ..problem
        });
    }
    let mut value = new.value(tree, path, None)?;
    if is_block {
        let plan = hcl_add::add(tree, around, &missing, &value, problem)?;
        let change = plan.changes.into_iter().next().ok_or_else(|| cannot_add(path))?;
        let mut notes = plan.notes;
        if new.guessed().is_some() {
            notes.extend(notes_on_words(tree, &change.path, &value, ReadAs::LikeBefore));
        }
        *expected = plan.expected;
        return Ok(Single {
            edits: plan.edits,
            notes,
            change,
        });
    }
    let typed = new.guessed().filter(|_| tree.is_toml());
    let kind = type_of(&value.text).filter(|_| typed.is_some() && !value.is_collection);
    if let Some(typed) = typed
        && kind.is_some_and(|kind| is_version(path, kind) || is_variable(path, kind))
    {
        value = new_value(tree, path, None, typed, ReadAs::Text)?;
    }
    let is_same_text = |typed: &str| value.data == Data::Single(Type::Text.name(), typed.to_string());
    if tree.is_toml() && matches!(new, New::Typed(typed, _) if is_same_text(typed)) {
        value.has_free_form = true;
        value = value.with_quotes_beside(tree, around);
    }
    // the last step is the value
    if path.steps().len() > DEEPEST as usize + 1 {
        let message = format!("more than {DEEPEST} tables are in each other");
        return Err(Problem::new("too-deep", message, "use a shorter path"));
    }
    if becomes_table {
        expected.set(
            &path_around,
            Data::Map([("version".to_string(), Data::of(tree, around))].into()),
        );
    }
    let place = match (is_in_list, missing.as_slice(), &value.data) {
        (true, [_], Data::Single(_, new)) => place_of_requirement(tree, around, &path_around, new),
        _ => None,
    };
    let is_right = match place {
        Some(place) => expected.insert(&path_around, place, value.data.clone()),
        None => expected.set(path, value.data.clone()),
    };
    if !is_right {
        return Err(problem);
    }
    let mut notes = Vec::new();
    if becomes_table {
        notes.push(Note::new(format!(
            "{path_around} was a text and is a table with this version now"
        )));
    }
    let new_key = missing.first().filter(|step| step.as_key().is_some() && !becomes_table);
    let new_key = new_key.map(|step| path_around.join(step.clone()));
    notes.extend(new_key.map(|path| Note::new(format!("{path} is a new key"))));
    if new.guessed().is_some() {
        notes.extend(notes_on_words(tree, path, &value, ReadAs::LikeBefore));
    }
    notes.extend(typed.and_then(|typed| note_about_word(path, typed)));
    if kind.is_some_and(|kind| matches!(kind, Type::Float | Type::Time)) && value.kind != Type::Text.name() {
        let message = format!("{path} is {} now, --text writes a text", value.kind);
        notes.push(Note::new(message));
    }
    let count = place.unwrap_or_else(|| tree.children(around).count());
    let steps = path.steps().iter().enumerate().map(|(number, step)| match step {
        _ if number == depth && step.as_position() == Some(Position::End) => Step::Index(count),
        step => step.clone(),
    });
    let change = change(&steps.collect(), Action::Add(value.text.clone()));
    let adding = Adding {
        tree,
        whole,
        around,
        path_around,
        missing: &missing,
        value,
        place,
        newline: first_break(tree.text()),
    };
    Ok(Single {
        edits: adding.edits()?,
        notes,
        change,
    })
}

/// Says what a new value of HCL without quotes became. A new word such as `my_file.txt` looks like a reference.
pub(super) fn notes_on_words(tree: &Tree, path: &Path, value: &Value, read_as: ReadAs) -> Vec<Note> {
    if !tree.is_hcl() || read_as != ReadAs::LikeBefore {
        return Vec::new();
    }
    let quoted = (value.quoted > 0).then(|| {
        let it = if value.quoted == 1 {
            "it as it is"
        } else {
            "them as they are"
        };
        let words = plural(value.quoted, "word");
        format!("{path}: {words} in the new value got quotes, --yaml writes {it}")
    });
    let is_there = |root: &String| {
        let resource = ["resource", root].map(|key| Step::Key(key.into()));
        tree.find(0, &resource.into_iter().collect()).is_ok()
    };
    let is_unsure = value.unsure.iter().any(|root| !is_there(root));
    let unsure = is_unsure.then(|| match value.is_collection {
        true => format!("{path}: a part of the new value is an expression now, quotes make it a text"),
        false => format!("{path} is an expression now, --text writes a text"),
    });
    quoted.into_iter().chain(unsure).map(Note::new).collect()
}

impl Adding<'_, '_, '_> {
    fn edits(&self) -> Result<Vec<Edit>> {
        let old = self.tree.node(self.around);
        if old.kind == Kind::Scalar {
            let text = format!("{{ version = {}, {} }}", self.tree.raw(old.span), self.pair(" ")?);
            return Ok(vec![Edit { span: old.span, text }]);
        }
        if let Some(edits) = self.with_headers()? {
            return Ok(edits);
        }
        let origin = self.tree.origin(self.around);
        let keys: Option<Vec<&str>> = self.missing.iter().map(Step::as_key).collect();
        match (origin, keys.as_deref()) {
            (Some(Origin::Inline), _) if self.tree.is_hcl() && self.tree.node(self.around).kind == Kind::Map => {
                hcl_add::in_map(self.tree, self.around, self.missing, &self.value)
            }
            (Some(Origin::Inline), _) => self.in_brackets(),
            (Some(Origin::Tables), _) => self.new_item(),
            (Some(Origin::Dotted), _) => self.beside_dotted(),
            (Some(Origin::Header), Some([_, _, ..])) if self.has_tables_on_one_line() => Ok(self.new_line()),
            (_, Some([around @ .., last])) if !around.is_empty() => self.new_table(around, last),
            (Some(Origin::Implied), _) => self.new_header(),
            _ => Ok(self.new_line()),
        }
    }

    /// A map or a list of maps from JSON or YAML as tables with headers. `None` if it belongs in brackets.
    fn with_headers(&self) -> Result<Option<Vec<Edit>>> {
        let tree = self.tree;
        let origin = tree.origin(self.around);
        if !self.value.has_free_form || matches!(origin, Some(Origin::Inline | Origin::Dotted)) {
            return Ok(None);
        }
        let whole = format!("v={}", self.value.text);
        let new = parse_toml(&whole);
        let Some((_, node)) = new.entries(root(&new)?).next() else {
            return Ok(None);
        };
        let is_map = new.node(node).kind == Kind::Map;
        let (is_item, keys) = match self.missing.split_last() {
            Some((Step::NewItem | Step::Index(0), keys)) if is_map => (true, keys),
            _ if origin == Some(Origin::Tables) => return Ok(None),
            _ => (false, self.missing),
        };
        let path: Path = self.path_around.steps().iter().chain(keys).cloned().collect();
        let has_keys = keys.iter().all(|step| step.as_key().is_some());
        let is_list = is_item || !is_map;
        if !has_keys || !form::is_tables(&new, node) || form::is_in_brackets(&path, is_list) || self.are_others_inline()
        {
            return Ok(None);
        }
        let headers = Headers {
            tree: &new,
            newline: self.newline,
            indent: self.whole.lines().list_indent,
            name: &|path| self.header_name(path),
        };
        let lines = if is_item {
            headers.table(&path, node, true)
        } else {
            headers.lines(&path, node)
        };
        Ok(lines.split_first().map(|(header, lines)| self.at_end(header, lines)))
    }

    /// True if the last table beside the new one is in brackets.
    fn are_others_inline(&self) -> bool {
        let tree = self.tree;
        let values = tree.children(self.around).filter(|id| form::is_tables(tree, *id));
        let is_single = self.missing.len() == 1;
        is_single && values.last().and_then(|last| tree.origin(last)) == Some(Origin::Inline)
    }

    /// True if a new table belongs into the lines of this one, as `a = { b = 1 }` or as `a.b = 1`.
    fn has_tables_on_one_line(&self) -> bool {
        self.has_dotted_tables() || self.path_around.steps().last().is_some_and(is_step_for_dependencies)
    }

    /// True if the last table in the lines of this one is written as `a.b = 1`.
    fn has_dotted_tables(&self) -> bool {
        let tree = self.tree;
        let values = tree.entries(self.around).map(|(_, value)| value);
        let tables = values.filter(|value| tree.node(*value).kind == Kind::Map);
        tables
            .filter_map(|table| tree.origin(table))
            .filter(|origin| matches!(origin, Origin::Dotted | Origin::Inline))
            .last()
            == Some(Origin::Dotted)
    }

    /// The same for a line of its own, where a long list can have several lines.
    fn line(&self, indent: &str, space: &str) -> Result<String> {
        match self.missing {
            [Step::Key(key)] => {
                let before = format!("{indent}{}{space}={space}", written_key(key));
                Ok(format!("{before}{}", self.value.fitted(self.tree, &before)))
            }
            _ => Ok(format!("{indent}{}", self.pair(space)?)),
        }
    }

    /// `key = value`, with the rest of the missing steps in the value.
    fn pair(&self, space: &str) -> Result<String> {
        let Some((first, rest)) = self.missing.split_first() else {
            return Ok(self.value.text.clone());
        };
        let key = if self.tree.is_hcl() {
            hcl::written_key
        } else {
            written_key
        };
        let value = wrapped(rest, &self.value.text, key)?;
        Ok(match first.as_key() {
            Some(key) => format!("{}{space}={space}{value}", written_key(key)),
            None => value,
        })
    }

    fn insert(at: usize, text: String) -> Vec<Edit> {
        let span = Span::new(at, at);
        vec![Edit { span, text }]
    }

    fn new_line(&self) -> Vec<Edit> {
        let (tree, text) = (self.tree, self.tree.text());
        let table = self.whole.lines().table_of(self.around, tree.first_root());
        let last = table.and_then(|table| table.entries.last());
        let space = last.map_or(" ", |last| space_of(tree, last));
        let keys: Option<Vec<_>> = self.missing.iter().map(|step| step.as_key().map(written_key)).collect();
        let dotted = keys.filter(|keys| keys.len() > 1 && self.has_dotted_tables());
        let indent = last.map_or("", |last| indent_of(text, last.span.start as usize));
        let line = match dotted {
            Some(keys) => format!("{indent}{}{space}={space}{}", keys.join("."), self.value.text),
            None => self.line(indent, space).unwrap_or_default(),
        };
        match table.and_then(|table| self.neighbour(table)) {
            Some(Neighbour::Above(above)) => {
                let end = line_end(text, above.span.end as usize);
                return Adding::insert(end, format!("{}{line}", self.newline));
            }
            Some(Neighbour::Below(below)) => {
                let start = start_with_comments(tree, below.span);
                return Adding::insert(start, format!("{line}{}", self.newline));
            }
            None => {}
        }
        if let Some(end) = table.and_then(Table::last_line) {
            return Adding::insert(end, format!("{}{line}", self.newline));
        }
        // the first key of a file that has only tables or comments
        let end = table.map_or(text.len(), |table| table.end);
        let is_last = end == text.len();
        let needs_break = is_last && !text.is_empty() && !text.ends_with('\n');
        let before = if needs_break { self.newline } else { "" };
        let after = if is_last { "" } else { self.newline };
        Adding::insert(end, format!("{before}{line}{}{after}", self.newline))
    }

    /// The line beside which a new package belongs, if all packages of the table are in order. Cargo does the same.
    fn neighbour<'t>(&self, table: &Table<'t, '_>) -> Option<Neighbour<'t>> {
        let tree = self.tree;
        let name = self.missing.first().and_then(Step::as_key)?;
        self.path_around
            .steps()
            .last()
            .filter(|last| is_step_for_dependencies(last))?;
        let name_of = |line: &Statement| {
            let mut keys = keys_of(tree, line);
            let (_, value) = keys.find(|(_, value)| tree.parent(*value) == Some(self.around))?;
            key_of(tree, value).map(|key| tree.value(key).into_owned())
        };
        let names: Vec<String> = table.entries.iter().filter_map(name_of).collect();
        // Poetry has the version of Python at the top
        let first = usize::from(names.first().is_some_and(|name| name == "python"));
        let names: Vec<&str> = names.get(first..)?.iter().map(String::as_str).collect();
        let lines = table.entries.get(first..)?;
        if names.len() != lines.len() {
            return None;
        }
        let above = place_in_order(&names, name)?;
        match above.checked_sub(1) {
            Some(above) => lines.get(above).map(Neighbour::Above),
            None => lines.first().map(Neighbour::Below),
        }
    }

    /// `[a.b]` and the line below it, at the end of what is there. A dependency gets no header of its own.
    fn new_table(&self, around: &[&str], last: &str) -> Result<Vec<Edit>> {
        let key = |key: &&str| Step::Key((*key).to_string());
        let of_all = around.iter().position(|key| is_for_dependencies(key));
        let (header, inside) = around.split_at(of_all.map_or(around.len(), |of_all| of_all + 1));
        let path: Path = self
            .path_around
            .steps()
            .iter()
            .cloned()
            .chain(header.iter().map(key))
            .collect();
        let rest: Vec<Step> = inside.iter().chain([&last]).map(key).skip(1).collect();
        let first = inside.first().copied().unwrap_or(last);
        let before = format!("{} = ", written_key(first));
        let value = match rest.as_slice() {
            [] => self.value.fitted(self.tree, &before),
            rest => wrapped(rest, &self.value.text, written_key)?,
        };
        let pair = before + &value;
        Ok(self.at_end(&format!("[{}]", self.header_name(&path)), &[pair]))
    }

    /// A line `[a]` for a table that only has tables so far.
    fn new_header(&self) -> Result<Vec<Edit>> {
        let tree = self.tree;
        let Some(first) = self.whole.lines().first_header.get(&self.around) else {
            return Err(cannot_add(&self.path_around));
        };
        let newline = self.newline;
        let line = self.line("", " ")?;
        let header = format!(
            "[{}]{newline}{line}{newline}{newline}",
            self.header_name(&self.path_around)
        );
        Ok(Adding::insert(start_with_comments(tree, first.span), header))
    }

    /// The keys of a header, in quotes as the file has them. It means the last item of each list on its way.
    fn header_name(&self, path: &Path) -> String {
        let is_single = self.whole.lines().has_single_quotes;
        let written = |key: &str| {
            let fits = !key.contains('\'') && !key.contains(char::is_control);
            if is_single && fits && !is_bare_key(key) {
                format!("'{key}'")
            } else {
                written_key(key)
            }
        };
        let keys: Vec<_> = path.steps().iter().filter_map(Step::as_key).map(written).collect();
        keys.join(".")
    }

    fn new_item(&self) -> Result<Vec<Edit>> {
        let name = self.header_name(&self.path_around);
        let lines = match self.missing.split_first() {
            Some((_, [])) => self.value.lines.clone(),
            Some((_, [key, rest @ ..])) => {
                let value = wrapped(rest, &self.value.text, written_key)?;
                key.as_key().map(|key| vec![format!("{} = {value}", written_key(key))])
            }
            None => None,
        };
        let Some(lines) = lines else {
            let message = format!("{} is a list of tables, so a new item has to be one", self.path_around);
            return Err(Problem::new("not-a-table", message, "write it as { key = \"value\" }"));
        };
        Ok(self.at_end(&format!("[[{name}]]"), &lines))
    }

    fn at_end(&self, header: &str, lines: &[String]) -> Vec<Edit> {
        let tree = self.tree;
        let next = self.place.and_then(|place| tree.children(self.around).nth(place));
        if let Some(next) = next.and_then(|next| self.whole.lines().first_header.get(&next)) {
            let newline = self.newline;
            let lines: String = lines.iter().map(|line| format!("{line}{newline}")).collect();
            let new = format!("{header}{newline}{lines}{newline}");
            return Adding::insert(start_with_comments(tree, next.span), new);
        }
        let of_all = self.whole.lines();
        let last = if Some(self.around) == tree.first_root() {
            of_all.tables.last()
        } else {
            let number = of_all.last_table.get(&self.around);
            number.and_then(|number| of_all.tables.get(*number))
        };
        let end = last.map_or(tree.text().len(), Table::end_without_blanks);
        let newline = self.newline;
        let gap = if end == text_start(tree.text()) {
            String::new()
        } else {
            newline.repeat(2)
        };
        let is_last = slice(tree.text(), end, tree.text().len()).is_empty();
        // an empty file gets a line break at its end
        let last = if is_last && gap.is_empty() { newline } else { "" };
        let lines: String = lines.iter().map(|line| format!("{newline}{line}")).collect();
        Adding::insert(end, format!("{gap}{header}{lines}{last}"))
    }

    /// Another line `a.b = 1` below the ones that make up the table `a`.
    fn beside_dotted(&self) -> Result<Vec<Edit>> {
        let (tree, text) = (self.tree, self.tree.text());
        if let Some(last) = self.whole.lines().last_dotted.get(&self.around) {
            let below = tree.key_depth(last.node) - tree.key_depth(self.around);
            let key = last
                .keys
                .len()
                .checked_sub(below + 1)
                .and_then(|key| last.keys.get(key));
            let end = key.map_or(last.span.start, |key| key.end);
            let prefix = slice(text, last.span.start as usize, end as usize);
            let indent = indent_of(text, last.span.start as usize);
            let pair = self.pair(space_of(tree, last))?;
            let at = line_end(text, last.span.end as usize);
            return Ok(Adding::insert(at, format!("{}{indent}{prefix}.{pair}", self.newline)));
        }
        let Some(last) = tree.children(self.around).last() else {
            return Err(cannot_add(&self.path_around));
        };
        let is_inside = |id: &NodeId| tree.origin(*id) == Some(Origin::Dotted);
        let tables = std::iter::successors(Some(self.around), |id| tree.parent(*id)).take_while(is_inside);
        let keys = tables.filter_map(|table| key_of(tree, table));
        let mut keys: Vec<_> = keys.map(|key| written_key(&tree.value(key))).collect();
        keys.reverse();
        let at = last_end(tree, last);
        Ok(Adding::insert(at, format!(", {}.{}", keys.join("."), self.pair(" ")?)))
    }

    fn in_brackets(&self) -> Result<Vec<Edit>> {
        let (tree, text) = (self.tree, self.tree.text());
        let node = tree.node(self.around);
        let pair = self.pair(" ")?;
        if let Some(next) = self.place.and_then(|place| tree.children(self.around).nth(place)) {
            let span = tree.node(next).span;
            let start = span.start as usize;
            if !is_first_on_line(text, start) {
                return Ok(Adding::insert(start, format!("{pair}, ")));
            }
            let new = format!("{}{pair},{}", indent_of(text, start), self.newline);
            return Ok(Adding::insert(start_with_comments(tree, span), new));
        }
        let Some(last) = tree.below(self.around).filter(|id| *id != self.around).last() else {
            let at = node.span.start as usize + 1;
            if node.kind == Kind::Map && comments_in(tree, node.span).is_empty() {
                let span = Span::new(at, node.span.end as usize - 1);
                let text = format!(" {pair} ");
                return Ok(vec![Edit { span, text }]);
            }
            return Ok(Adding::insert(at, pair));
        };
        let child = std::iter::successors(Some(last), |id| tree.parent(*id))
            .find(|id| tree.parent(*id) == Some(self.around))
            .unwrap_or(last);
        let key = (node.kind == Kind::Map).then(|| key_of(tree, child)).flatten();
        let start = tree.node(key.unwrap_or(child)).span.start as usize;
        let end = last_end(tree, child);
        let comma = comma_behind(tree, end);
        let line = hcl::comments_end(tree, comma.unwrap_or(end));
        if tree.is_hcl() && comma.is_none() && hcl::ends_with_mark(slice(text, start, end)) {
            let indent = indent_of(text, start);
            return Ok(Adding::insert(end, format!("{}{indent}, {pair}", self.newline)));
        }
        if !is_first_on_line(text, start) || line >= node.span.end as usize {
            return Ok(Adding::insert(end, format!(", {pair}")));
        }
        let new = format!("{}{}{pair}", self.newline, indent_of(text, start));
        Ok(match comma {
            Some(_) => Adding::insert(line, format!("{new},")),
            None if line == end => Adding::insert(end, format!(",{new}")),
            None => [Adding::insert(end, ",".into()), Adding::insert(line, new)].concat(),
        })
    }
}

fn cannot_add(path: &Path) -> Problem {
    Problem::new(
        "no-place",
        format!("there is no line where {path} could get a new key"),
        "add it by hand",
    )
}

/// Puts the missing steps around a value, as `{ a = [value] }`.
pub(super) fn wrapped(steps: &[Step], value: &str, written: fn(&str) -> String) -> Result<String> {
    let mut text = value.to_string();
    for step in steps.iter().rev() {
        text = match step {
            Step::NewItem | Step::Index(0) => format!("[{text}]"),
            Step::Key(key) | Step::Pointer(key) => format!("{{ {} = {text} }}", written(key)),
            Step::Index(_) => {
                return Err(Problem::new("no-such-item", "a new list starts with [0]", "use [+]"));
            }
        };
    }
    Ok(text)
}

/// True for a map or a list in JSON. What only YAML can read is none.
fn is_json(text: &str, kind: Kind) -> bool {
    let is_right = |tree: &Tree| tree.first_root().is_some_and(|root| tree.node(root).kind == kind);
    let json = parse_json_value(text).and_then(|tree| tree.valid().ok());
    json.is_some_and(|tree| tree.is_json() && is_right(&tree) && tree.comments().next().is_none())
}

pub(super) fn indent_of(text: &str, at: usize) -> &str {
    let start = line_start_of_text(text, at);
    let before = slice(text, start, at);
    before
        .get(..before.len() - before.trim_start_matches([' ', '\t']).len())
        .unwrap_or_default()
}

/// The blank around the `=` of a line, if it has one.
fn space_of<'text>(tree: &Tree<'text>, line: &Statement) -> &'text str {
    let end = line.keys.last().map_or(line.span.start, |key| key.end);
    if slice(tree.text(), end as usize, line.span.end as usize).starts_with('=') {
        ""
    } else {
        " "
    }
}

/// The key of a value.
pub(super) fn key_of(tree: &Tree, value: NodeId) -> Option<NodeId> {
    let map = tree.parent(value)?;
    tree.entries(map).find(|(_, other)| *other == value).map(|(key, _)| key)
}

/// The start of the line or the entry `a.b.c = 1`, from the value or from any table on its way.
fn start_of_keys(tree: &Tree, value: NodeId) -> usize {
    let start = tree.node(key_of(tree, value).unwrap_or(value)).span.start;
    let before = tree.tokens().partition_point(|token| token.span.start < start);
    let before = tree.tokens().get(..before).unwrap_or_default().iter().rev();
    let mut before = before.filter(|token| token.kind != crate::TokenKind::Space);
    let mut first = start;
    while before.next().is_some_and(|token| token.kind == crate::TokenKind::Dot) {
        let Some(key) = before.next() else { break };
        first = key.span.start;
    }
    first as usize
}

/// The end of a value in brackets, also of one with longer keys.
fn last_end(tree: &Tree, id: NodeId) -> usize {
    let mut last = id;
    while tree.origin(last) == Some(Origin::Dotted) {
        let Some(child) = tree.children(last).last() else { break };
        last = child;
    }
    tree.node(last).span.end as usize
}

/// The end of the comma that follows, also behind blanks and comments.
pub(super) fn comma_behind(tree: &Tree, at: usize) -> Option<usize> {
    let start = tree.tokens().partition_point(|token| (token.span.start as usize) < at);
    let mut rest = tree.tokens().iter().skip(start);
    use crate::TokenKind::{Break, Comma, Comment, Space};
    let next = rest.find(|token| !matches!(token.kind, Space | Break | Comment))?;
    (next.kind == Comma).then_some(next.span.end as usize)
}

/// A table that has nothing left and no line of its own is gone in TOML.
fn with_empty_tables(tree: &Tree, mut id: NodeId) -> NodeId {
    while let Some(around) = tree.parent(id) {
        let is_alone = tree.children(around).count() == if tree.node(around).kind == Kind::Map { 2 } else { 1 };
        let has_no_line = matches!(
            tree.origin(around),
            Some(Origin::Implied | Origin::Tables | Origin::Dotted)
        );
        if !is_alone || !has_no_line {
            break;
        }
        id = around;
    }
    id
}

fn remove(tree: &Tree, path: &Path) -> Result<Plan> {
    if path.is_empty() {
        return Err(Problem::new(
            "whole-document",
            "the whole file cannot be deleted here",
            "delete the file",
        ));
    }
    let asked = tree.find(0, path)?.value;
    let target = with_empty_tables(tree, asked);
    let mut expected = Data::of(tree, root(tree)?);
    let gone = path_of(tree, target);
    if !expected.delete(&gone) {
        return Err(Problem::new("no-such-key", format!("there is nothing at {path}"), ""));
    }
    if tree.is_block(target)
        && let Some((list, Step::Index(_))) = gone.split_last()
    {
        expected.one_block(&list);
    }
    let mut notes = Vec::new();
    // the name tool in [tool.black] has no line of its own that somebody could miss
    let around = std::iter::successors(tree.parent(asked), |id| tree.parent(*id));
    let mut empty = around.take_while(|id| tree.is_within(*id, target));
    if !tree.is_hcl() && empty.any(|id| tree.origin(id) != Some(Origin::Implied)) {
        let message = format!("{gone} has nothing left, so it is gone too, because TOML writes no empty table there");
        notes.push(Note::new(message));
    }
    if !tree.is_hcl() {
        notes.extend(note_below(tree, target, &gone));
    }
    let mut edits = lines_of(tree, target);
    if edits.is_empty() {
        edits.push(in_brackets(tree, target));
    }
    Ok(Plan {
        edits,
        notes,
        changes: vec![change(path, Action::Delete)],
        expected,
    })
}

/// All headers and lines that make up a value, empty for a part of a line.
fn lines_of(tree: &Tree, target: NodeId) -> Vec<Edit> {
    let text = tree.text();
    if tree.is_hcl() {
        let mut parts: Vec<Span> = Vec::new();
        for statement in tree
            .statements()
            .iter()
            .filter(|part| tree.is_within(part.node, target))
        {
            let is_inside = |outer: &Statement| {
                outer.is_header
                    && outer.node != statement.node
                    && outer.span.contains(statement.span)
                    && tree.is_within(outer.node, target)
            };
            let start = start_with_comments(tree, statement.span);
            let (first, last) = (statement.span.start as usize, statement.span.end as usize);
            let is_alone = is_first_on_line(text, first) && !slice(text, last, line_end(text, last)).contains('}');
            if !tree.statements().iter().any(is_inside) {
                let span = Span::new(start, next_line(text, last));
                // the empty lines between two parts go with them
                match parts.last_mut().filter(|before| {
                    is_alone
                        && slice(text, before.end as usize, start).trim().is_empty()
                        && before.end as usize <= start
                }) {
                    Some(before) => before.end = span.end,
                    None if is_alone => parts.push(span),
                    None => parts.push(Span::new(blanks_before(text, first), last)),
                }
            }
        }
        let edit = |span: Span| Edit {
            span: if slice(text, 0, span.end as usize).ends_with('\n') {
                without_gap_at_brace(text, without_double_gap(text, span))
            } else {
                span
            },
            text: String::new(),
        };
        return parts.into_iter().map(edit).collect();
    }
    let is_part = |statement: &Statement| tree.is_within(statement.node, target);
    let mut spans: Vec<Span> = Vec::new();
    for table in Table::all(tree) {
        if let Some(header) = table.header.filter(|header| is_part(header)) {
            let last = table.last_line().unwrap_or(table.end);
            spans.push(Span::new(
                start_with_comments(tree, header.span),
                end_with_comments(tree, last),
            ));
            continue;
        }
        for line in table.entries.iter().filter(|line| is_part(line)) {
            let start = start_with_comments(tree, line.span);
            spans.push(Span::new(start, next_line(text, line.span.end as usize)));
        }
    }
    let mut joined: Vec<Span> = Vec::new();
    for span in spans {
        let gap = |last: &&mut Span| slice(text, last.end as usize, span.start as usize).trim().is_empty();
        match joined.last_mut().filter(gap) {
            Some(last) => last.end = span.end,
            None => joined.push(span),
        }
    }
    let edit = |span| Edit {
        span: without_double_gap(text, span),
        text: String::new(),
    };
    joined.into_iter().map(edit).collect()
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
    let next = tree
        .statements()
        .iter()
        .find(|next| next.is_header && next.span.start as usize >= end);
    let belongs_to_next = next.is_some_and(|next| start_with_comments(tree, next.span) < end);
    if belongs_to_next {
        next_line(text, line_end)
    } else {
        end
    }
}

/// Such a comment can also be a switched-off key, or be about something else.
fn note_below(tree: &Tree, target: NodeId, path: &Path) -> Option<Note> {
    let tables = Table::all(tree);
    let is_gone = |table: &&Table| table.header.is_some_and(|header| tree.is_within(header.node, target));
    let below = tables.iter().filter(is_gone).filter_map(|table| {
        let last = table.last_line()?;
        Some(Span::new(last, end_with_comments(tree, last)))
    });
    let below: Vec<Span> = below.collect();
    let is_below = |comment: &&Comment| below.iter().any(|span| span.contains(comment.span));
    let mut comments = tree.all_comments().iter().filter(is_below);
    let first = comments.next()?;
    let more = match comments.count() {
        0 => String::new(),
        count => format!(" and {}", plural(count, "more line")),
    };
    let shown = tree.raw(first.span).trim_end();
    let note = Note::new(format!("the comment below {path} goes with it: {shown}{more}"));
    Some(note.at(tree.place(first.span.start)))
}

/// Takes the empty lines too that would be directly behind a `{` or in front of a `}`.
fn without_gap_at_brace(text: &str, span: Span) -> Span {
    let (mut start, mut end) = (span.start as usize, span.end as usize);
    let before = slice(text, 0, start).trim_end();
    let rest = slice(text, end, text.len()).trim_start();
    if before.ends_with('{') {
        end = end.max(line_start_of_text(text, text.len() - rest.len()));
    }
    if rest.starts_with('}') {
        start = start.min(next_line(text, before.len()));
    }
    Span::new(start, end)
}

/// Leaves one gap of empty lines where there would be two.
fn without_double_gap(text: &str, span: Span) -> Span {
    let (start, end) = (span.start as usize, span.end as usize);
    let before = slice(text, 0, start);
    let blank_before = before.trim_end_matches([' ', '\t', '\r', '\n']);
    let has_gap_before = blank_before.len() == text_start(text) || next_line(text, blank_before.len()) < start;
    if !has_gap_before {
        return span;
    }
    let rest = slice(text, end, text.len());
    let blank_after = rest.len() - rest.trim_start_matches([' ', '\t', '\r', '\n']).len();
    if blank_after == rest.len() {
        // nothing follows, so the gap above goes
        let is_all = blank_before.len() <= text_start(text);
        let start = if is_all {
            text_start(text)
        } else {
            next_line(text, blank_before.len())
        };
        return Span::new(start, text.len());
    }
    Span::new(start, line_start_of_text(text, end + blank_after).max(end))
}

/// Removes an item or a key inside of brackets, with its comma.
fn in_brackets(tree: &Tree, target: NodeId) -> Edit {
    let text = tree.text();
    let empty = |start, end| Edit {
        span: Span::new(start, end),
        text: String::new(),
    };
    let around = tree.parent(target);
    let start = start_of_keys(tree, target);
    let end = last_end(tree, target);
    let comma = comma_behind(tree, end);
    let siblings: Vec<NodeId> = around.map(|around| tree.children(around).collect()).unwrap_or_default();
    let step = if around.is_some_and(|around| tree.node(around).kind == Kind::Map) {
        2
    } else {
        1
    };
    let number = siblings.iter().position(|id| *id == target).unwrap_or_default();
    let has_comment = |start, end| {
        let span = Span::new(start, end);
        tree.comments().any(|comment| span.contains(comment.span))
    };
    let line_ends = line_end(text, comma.unwrap_or(end));
    let behind = slice(text, comma.unwrap_or(end), line_ends).trim_start();
    if is_first_on_line(text, start) && (behind.is_empty() || behind.starts_with('#')) {
        let span = Span::new(start, end);
        return empty(start_with_comments(tree, span), next_line(text, line_ends));
    }
    let next = siblings.get(number + 1).map(|next| start_of_keys(tree, *next));
    let before = number.checked_sub(step).and_then(|before| siblings.get(before));
    let before = before.map(|before| last_end(tree, *before));
    match (next, before, around) {
        (Some(next), _, _) if !has_comment(end, next) => empty(start, next),
        (None, Some(before), _) if !has_comment(before, start) => empty(before, end),
        (None, None, Some(around)) => {
            let span = tree.node(around).span;
            let (start, end) = (span.start as usize + 1, span.end as usize - 1);
            if has_comment(start, end) {
                empty(
                    start.max(start_of_keys(tree, target)),
                    comma.unwrap_or(last_end(tree, target)),
                )
            } else {
                empty(start, end)
            }
        }
        _ => empty(start, comma.unwrap_or(end)),
    }
}
