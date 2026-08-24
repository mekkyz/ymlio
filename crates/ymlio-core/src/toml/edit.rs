//! Changes of a TOML text. Each one is proven by reading the new text again.

use super::data::Data;
use super::packages::{is_for_dependencies, is_package, note_about_features, stands_beside_version};
use super::packages::{place_in_order, place_of_requirement};
use super::reader::DEEPEST;
use super::rename::keys_of;
use super::scalar::{NORMAL, Quotes, Type, is_bare_key, type_of, written, written_key};
use super::{Dialect, Hcl, Origin, Statement, hcl, hcl_add, hcl_replace, kind_of, parse_toml};
use crate::change::{Action, Change, Changed, Edit, apply};
use crate::editor::{Done, ReadAs, SetOptions};
use crate::expected::Checked;
use crate::find::{Found, plural};
use crate::lines::{
    blanks_before, first_break, is_first_on_line, line_end, line_start_of_text, next_line, slice, text_start,
};
use crate::path::{Path, Position, Step};
use crate::problem::{Note, Problem, Result};
use crate::proof::{MISTAKE, Proof};
use crate::second_opinion::{self, SecondOpinion};
use crate::suggest::path_of;
use crate::text::Span;
use crate::tree::{Comment, Kind, NodeId, Tree};

/// A text with the edits that lead to it.
pub(super) struct Plan {
    pub(super) edits: Vec<Edit>,
    pub(super) notes: Vec<Note>,
    pub(super) changes: Vec<Change>,
    pub(super) expected: Data,
}

pub(crate) fn set(dialect: Dialect, text: &str, path: &Path, value: &str, options: SetOptions) -> Result<Done> {
    let tree = dialect.parse(text).valid()?;
    let plan = match tree.find(0, path) {
        Ok(found) if tree.is_block(found.value) || tree.is_list_of_blocks(found.value) => {
            return hcl_replace::replace(&tree, path, found.value, value, options.read_as);
        }
        Ok(found) => replace(&tree, path, &found, value, options.read_as)?,
        Err(problem) if problem.is_missing() => {
            if let Some(done) = hcl_replace::add_with_blocks(&tree, path, value, options)? {
                return Ok(done);
            }
            add(&tree, path, value, options, problem)?
        }
        Err(problem) => return Err(problem),
    };
    prove(&tree, plan)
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
    let checked = compare(tree, &plan, &text)?;
    Ok(Done {
        text,
        checked,
        changes: plan.changes,
        notes: plan.notes,
    })
}

fn compare(tree: &Tree, plan: &Plan, text: &str) -> Result<Checked> {
    let failed = |message: &str| Problem::new("other-data", message, MISTAKE);
    let after = tree.dialect().unwrap_or_default().parse(text);
    if let Some(problem) = after.problems().first() {
        if problem.code == "too-deep" {
            return Err(Problem::new("too-deep", problem.message.clone(), ""));
        }
        return Err(failed(&format!("the new text cannot be read: {}", problem.message)));
    }
    let data = Data::of(&after, root(&after)?);
    if data != plan.expected {
        return Err(failed("something outside of the change would be different"));
    }
    let new_places = places_after(&plan.edits);
    let is_kept = |span: Span| !plan.edits.iter().any(|edit| edit.span.contains(span));
    let is_old = |span: Span| !new_places.iter().any(|place| place.contains(span));
    let old = tree.comments().filter(|comment| is_kept(comment.span));
    let new = after.comments().filter(|comment| is_old(comment.span));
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
pub(super) struct Value {
    pub(super) text: String,
    pub(super) data: Data,
    pub(super) kind: &'static str,
    is_collection: bool,
    /// A map as `key = value` lines, for an item of `[[name]]`.
    lines: Option<Vec<String>>,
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
            entries: None,
            quoted: 0,
            unsure: Vec::new(),
        }
    }

    /// Reads a value as TOML.
    fn read(text: &str, newline: &str) -> Result<Value> {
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
            entries: None,
            quoted: 0,
            unsure: Vec::new(),
        })
    }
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
    let old = old.map(|old| tree.raw(tree.node(old).span));
    if tree.is_hcl() {
        return new_expression(tree, path, old, value, read_as);
    }
    let quotes = old.filter(|old| old.starts_with(['"', '\''])).map(Quotes::of);
    let text = || Value::text(value, quotes.unwrap_or(NORMAL), newline);
    match read_as {
        ReadAs::Text => Ok(text()),
        ReadAs::LikeBefore if quotes.is_some() => Ok(in_brackets_typed(value, newline).unwrap_or_else(text)),
        ReadAs::Yaml => Value::read(value, newline).map_err(|problem| problem.during("the new value")),
        ReadAs::LikeBefore => match Value::read(value, newline) {
            Ok(value) => Ok(value),
            // a broken list is no text
            Err(problem) if value.trim_start().starts_with(['[', '{', '"', '\'']) => {
                Err(problem.during("the new value"))
            }
            Err(_) => Ok(text()),
        },
    }
}

fn replace(tree: &Tree, path: &Path, found: &Found, value: &str, read_as: ReadAs) -> Result<Plan> {
    let old = tree.node(found.value);
    let new = new_value(tree, path, Some(found.value), value, read_as)?;
    if old.is_collection() && tree.origin(found.value) != Some(Origin::Inline) {
        let message = if tree.is_hcl() {
            format!(
                "{} is more than one block, and only a single one can be replaced",
                path.name()
            )
        } else {
            format!("{} is a table, and a table cannot be replaced as a whole", path.name())
        };
        return Err(
            Problem::new("whole-table", message, "name a key in it, or delete it first").at(tree.place_of(found.value)),
        );
    }
    let mut expected = Data::of(tree, root(tree)?);
    let mut notes = Vec::new();
    let was = kind_of(tree.dialect().unwrap_or_default(), tree.raw(old.span));
    let was = Some(was).filter(|was| !was.is_empty() && !old.is_collection());
    let text = Some(Type::Text.name());
    let is_typed = read_as == ReadAs::LikeBefore && tree.is_toml();
    let is_word = is_typed && Some(new.kind) == text && was != text;
    if let Some(note) = note_about_word(path, value).filter(|_| is_word) {
        notes.push(note);
    } else if let Some(was) = was.filter(|was| *was != new.kind && !new.is_collection) {
        let message = format!("{path} was {was} and is {} now", new.kind);
        notes.push(Note::new(message));
    } else if is_typed && was == text && new.is_collection {
        let what = if new.text.starts_with('{') { "a table" } else { "a list" };
        let message = format!("{path} was a text and is {what} now, --text writes a text");
        notes.push(Note::new(message));
    }
    if new.is_collection {
        notes.extend(notes_on_words(tree, path, &new, read_as));
    }
    let lost = tree
        .comments()
        .filter(|comment| old.span.contains(comment.span))
        .count();
    if lost > 0 {
        let verb = if lost == 1 { "is" } else { "are" };
        let message = format!("{} in the old value {verb} gone", plural(lost, "comment"));
        notes.push(Note::new(message));
    }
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
    expected.set(&path_of(tree, found.value), new.data);
    Ok(Plan {
        edits,
        notes,
        changes: vec![change(path, Action::Replace(new.text))],
        expected,
    })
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
        slice(self.tree.text(), 0, self.end)
            .trim_end_matches([' ', '\t', '\r', '\n'])
            .len()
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

enum Neighbour<'tree> {
    Above(&'tree Statement),
    Below(&'tree Statement),
}

struct Adding<'tree, 'text> {
    tree: &'tree Tree<'text>,
    /// What is there already.
    around: NodeId,
    path_around: Path,
    missing: &'tree [Step],
    value: Value,
    /// The item in front of which a new one belongs, if not at the end.
    place: Option<usize>,
    newline: &'text str,
}

fn add(tree: &Tree, path: &Path, value: &str, options: SetOptions, problem: Problem) -> Result<Plan> {
    let mut depth = path.steps().len();
    let (around, path_around) = loop {
        depth = depth.saturating_sub(1);
        let around: Path = path.steps().iter().take(depth).cloned().collect();
        if let Ok(found) = tree.find(0, &around) {
            break (found.value, around);
        }
    };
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
    if missing.len() > 1 && !options.creates_path {
        let message = format!("{}. The rest of the path is missing too", problem.message);
        return Err(Problem {
            code: "missing-steps",
            message,
            ..problem
        });
    }
    let (typed, is_typed) = (value, options.read_as == ReadAs::LikeBefore && tree.is_toml());
    let mut value = new_value(tree, path, None, typed, options.read_as)?;
    if is_block {
        let mut plan = hcl_add::add(tree, around, &missing, &value, problem)?;
        let path = plan.changes.first().map_or(path, |change| &change.path);
        let words = notes_on_words(tree, path, &value, options.read_as);
        plan.notes.extend(words);
        return Ok(plan);
    }
    let kind = type_of(&value.text).filter(|_| is_typed && !value.is_collection);
    if kind.is_some_and(|kind| is_version(path, kind) || is_variable(path, kind)) {
        value = new_value(tree, path, None, typed, ReadAs::Text)?;
    }
    let last = tree.children(around).last().filter(|_| is_in_list);
    let beside = last.map(|last| tree.raw(tree.node(last).span));
    if let Some(beside) = beside.filter(|beside| beside.starts_with('\''))
        && value.data == Data::Single(Type::Text.name(), typed.to_string())
    {
        value = Value::text(typed, Quotes::of(beside), first_break(tree.text()));
    }
    // the last step is the value
    if path.steps().len() > DEEPEST as usize + 1 {
        let message = format!("more than {DEEPEST} tables are in each other");
        return Err(Problem::new("too-deep", message, "use a shorter path"));
    }
    let mut expected = Data::of(tree, root(tree)?);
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
    let new_key = match tree.is_hcl() {
        true => missing.first().map(|step| path_around.join(step.clone())),
        false => Some(path.clone()),
    };
    let new_key = new_key.filter(|path| path.steps().last().is_some_and(|last| last.as_key().is_some()));
    notes.extend(new_key.map(|path| Note::new(format!("{path} is a new key"))));
    notes.extend(note_about_word(path, typed).filter(|_| is_typed));
    notes.extend(notes_on_words(tree, path, &value, options.read_as));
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
        around,
        path_around,
        missing: &missing,
        value,
        place,
        newline: first_break(tree.text()),
    };
    Ok(Plan {
        edits: adding.edits()?,
        notes,
        changes: vec![change],
        expected,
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

impl Adding<'_, '_> {
    fn edits(&self) -> Result<Vec<Edit>> {
        let old = self.tree.node(self.around);
        if old.kind == Kind::Scalar {
            let text = format!("{{ version = {}, {} }}", self.tree.raw(old.span), self.pair(" ")?);
            return Ok(vec![Edit { span: old.span, text }]);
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
        let tables = Table::all(tree);
        let is_here = |table: &&Table| match table.header {
            Some(header) => header.node == self.around,
            None => Some(self.around) == tree.first_root(),
        };
        let table = tables.iter().find(is_here);
        let last = table.and_then(|table| table.entries.last());
        let space = last.map_or(" ", |last| space_of(tree, last));
        let keys: Option<Vec<_>> = self.missing.iter().map(|step| step.as_key().map(written_key)).collect();
        let dotted = keys.filter(|keys| keys.len() > 1 && self.has_dotted_tables());
        let pair = match dotted {
            Some(keys) => format!("{}{space}={space}{}", keys.join("."), self.value.text),
            None => self.pair(space).unwrap_or_default(),
        };
        let indent = last.map_or("", |last| indent_of(text, last.span.start as usize));
        match table.and_then(|table| self.neighbour(table)) {
            Some(Neighbour::Above(line)) => {
                let end = line_end(text, line.span.end as usize);
                return Adding::insert(end, format!("{}{indent}{pair}", self.newline));
            }
            Some(Neighbour::Below(line)) => {
                let start = start_with_comments(tree, line.span);
                return Adding::insert(start, format!("{indent}{pair}{}", self.newline));
            }
            None => {}
        }
        if let Some(end) = table.and_then(Table::last_line) {
            return Adding::insert(end, format!("{}{indent}{pair}", self.newline));
        }
        // the first key of a file that has only tables or comments
        let end = table.map_or(text.len(), |table| table.end);
        let is_last = end == text.len();
        let needs_break = is_last && !text.is_empty() && !text.ends_with('\n');
        let before = if needs_break { self.newline } else { "" };
        let after = if is_last { "" } else { self.newline };
        Adding::insert(end, format!("{before}{pair}{}{after}", self.newline))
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
        let pair = format!(
            "{} = {}",
            written_key(first),
            wrapped(&rest, &self.value.text, written_key)?
        );
        Ok(self.at_end(&format!("[{}]", self.header_name(&path)), &[pair]))
    }

    /// A line `[a]` for a table that only has tables so far.
    fn new_header(&self) -> Result<Vec<Edit>> {
        let tree = self.tree;
        let mut headers = tree.statements().iter().filter(|statement| statement.is_header);
        let Some(first) = headers.find(|header| tree.is_within(header.node, self.around)) else {
            return Err(cannot_add(&self.path_around));
        };
        let newline = self.newline;
        let pair = self.pair(" ")?;
        let header = format!(
            "[{}]{newline}{pair}{newline}{newline}",
            self.header_name(&self.path_around)
        );
        Ok(Adding::insert(start_with_comments(tree, first.span), header))
    }

    /// The keys of a header, in quotes as the file has them. It means the last item of each list on its way.
    fn header_name(&self, path: &Path) -> String {
        let tree = self.tree;
        let has_single = |key: &Span| tree.raw(*key).starts_with('\'');
        let is_single = tree.statements().iter().flat_map(|line| &line.keys).any(has_single);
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
        let tables = Table::all(tree);
        let is_root = Some(self.around) == tree.first_root();
        let is_part = |table: &&Table| {
            is_root
                || table
                    .header
                    .is_some_and(|header| tree.is_within(header.node, self.around))
        };
        let end = tables
            .iter()
            .rfind(is_part)
            .map_or(tree.text().len(), Table::end_without_blanks);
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
        // a header such as [a.b.c] can add to the same table further down
        let is_above = |table: &&Table| {
            table
                .header
                .is_none_or(|header| !tree.is_within(header.node, self.around))
        };
        let tables = Table::all(tree);
        let mut lines = tables.iter().filter(is_above).flat_map(|table| table.entries).rev();
        if let Some(last) = lines.find(|line| tree.is_within(line.node, self.around)) {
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
            let has_comment = tree.comments().any(|comment| node.span.contains(comment.span));
            if node.kind == Kind::Map && !has_comment {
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
