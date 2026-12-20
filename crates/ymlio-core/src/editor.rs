//! Changing values. Every change is proven before the next one starts.

use crate::change::{Action, Change, Changed, Edit};
use crate::cut::steps_in_words;
use crate::entries::{Entry, Places};
use crate::expected::{Checked, Expected, Item};
use crate::find::Found;
use crate::json;
use crate::lines::{
    count_breaks, first_break, is_blank_line, is_first_on_line, line_end, line_start_of_text, next_line, slice, spaces,
    with_breaks,
};
use crate::parser::{Options, Templates, parse, parse_with};
use crate::path::{Path, Position, Step};
use crate::problem::{Advice, Note, Problem, Result};
use crate::proof::Proof;
use crate::put::{
    Put, Site, Value, WAYS, Way, comment_in_brackets, edit, place_into_nothing, text_in_brackets, with_value,
};
use crate::reader::{Form, Meaning, Reading, has_old_break};
use crate::template;
use crate::text::{BYTE_ORDER_MARK, Span};
use crate::tree::{Kind, NodeId, Style, TokenKind, Tree};
use crate::write::{
    Braces, Spot, can_be_plain, double_quoted, in_braces, independent_tag, is_json, literal, parse_plain,
    quoted_if_needed, shortened, single_quoted,
};

/// How the text of a new value is understood.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ReadAs {
    /// A text stays a text. In place of anything else, and in a new place, the value is read as YAML.
    #[default]
    LikeBefore,
    /// Every character counts as it is.
    Text,
    /// The value is YAML, such as `8080`, `"8080"` or `[a, b]`.
    Yaml,
}

/// How a value is written, and what may be added for it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct SetOptions {
    /// How the text of the value is understood.
    pub read_as: ReadAs,
    /// Adds all maps and lists that are missing on the way, not only the last key.
    pub creates_path: bool,
}

/// Changes a text step by step. All steps together give one result with one proof, and a refused step changes nothing.
///
/// ```
/// use ymlio_core::{Editor, SetOptions, parse};
///
/// let tree = parse("web:\n  image: \"nginx:1.25\" # pinned\n  ports: [80]\n").valid()?;
/// let mut editor = Editor::new(&tree)?;
/// editor.set(0, &"web.image".parse()?, "nginx:1.29", SetOptions::default())?;
/// editor.set(0, &"web.ports[+]".parse()?, "443", SetOptions::default())?;
/// let changed = editor.finish()?;
/// assert_eq!(changed.text, "web:\n  image: \"nginx:1.29\" # pinned\n  ports: [80, 443]\n");
/// # Ok::<(), ymlio_core::Problem>(())
/// ```
#[derive(Clone, Debug)]
pub struct Editor<'t> {
    original: &'t str,
    is_template: bool,
    text: String,
    changes: Vec<Change>,
    notes: Vec<Note>,
    checked: Checked,
}

/// What one step does.
pub(crate) struct Done {
    pub(crate) text: String,
    pub(crate) checked: Checked,
    pub(crate) changes: Vec<Change>,
    pub(crate) notes: Vec<Note>,
}

impl<'t> Editor<'t> {
    /// Starts with a text that has no mistakes.
    pub fn new(tree: &Tree<'t>) -> Result<Editor<'t>> {
        if let Some(problem) = tree.problems().first() {
            return Err(problem.clone());
        }
        Ok(Editor {
            original: tree.text(),
            is_template: tree.is_template(),
            text: tree.text().to_string(),
            changes: Vec::new(),
            notes: Vec::new(),
            checked: Checked::default(),
        })
    }

    /// The text after all steps so far.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Writes a value at a path. If only the last key is missing, it is added at the end of its map, and `[+]` adds an
    /// item at the end of a list. Everything else stays the same, comments too.
    pub fn set(&mut self, document: usize, path: &Path, value: &str, options: SetOptions) -> Result<&mut Self> {
        self.step(|places| set(places, document, path, value, options))
    }

    /// Removes the entry at a path with the comments next to it. Comments behind an empty line stay, and the last entry of
    /// a map or a list leaves `{}` or `[]` behind.
    pub fn delete(&mut self, document: usize, path: &Path) -> Result<&mut Self> {
        self.step(|places| crate::delete::delete(places, document, path))
    }

    /// Puts an edited text in place of the one from [`Tree::edit_text`]. Lines that were not edited stay the same.
    pub fn replace(&mut self, document: usize, path: &Path, edited: &str) -> Result<&mut Self> {
        self.step(|places| crate::edit_text::replace(places, document, path, edited))
    }

    pub(crate) fn step(&mut self, change: impl FnOnce(&Places) -> Result<Done>) -> Result<&mut Self> {
        let tree = read_again(&self.text, self.is_template);
        let done = change(&Places::new(&tree))?;
        self.take(done);
        Ok(self)
    }

    fn take(&mut self, done: Done) {
        self.text = done.text;
        self.checked += done.checked;
        self.changes.extend(done.changes);
        self.notes.extend(done.notes);
    }

    /// Asks the second parser about the old and the new text, and returns the result.
    pub fn finish(self) -> Result<Changed> {
        let (before, after) = (
            read_again(self.original, self.is_template),
            read_again(&self.text, self.is_template),
        );
        let proof = Proof::of(self.checked, &[&before, &after])?;
        let mut notes = self.notes;
        notes.extend(proof.note());
        Ok(Changed {
            text: self.text,
            changes: self.changes,
            notes,
            proof,
        })
    }
}

/// Reads a text in the way of an older one.
pub(crate) fn read_again(text: &str, is_template: bool) -> Tree<'_> {
    let templates = if is_template {
        Templates::Always
    } else {
        Templates::Never
    };
    parse_with(
        text,
        Options {
            templates,
            ..Options::default()
        },
    )
}

/// Tries all ways to write something, and returns the first one that changes nothing else.
pub(crate) fn first_proven(
    places: &Places,
    expected: &Expected,
    edits: impl Fn(Way) -> Result<Vec<Edit>>,
) -> Result<(String, Checked)> {
    let mut first_problem: Option<Problem> = None;
    for way in WAYS {
        match edits(way).and_then(|edits| prove(places, expected, &edits)) {
            Ok(proven) => return Ok(proven),
            Err(problem) if problem.code == "no-way" => {}
            Err(problem) => first_problem = first_problem.or(Some(problem)),
        }
    }
    Err(first_problem.unwrap_or_else(crate::put::no_way))
}

fn prove<'a>(places: &Places<'a>, expected: &Expected<'a>, edits: &[Edit]) -> Result<(String, Checked)> {
    expected.prove(places, edits)
}

/// Adds a line break that a value needs at the end of a file.
fn with_last_break(places: &Places, value: &Value, mut edits: Vec<Edit>) -> Vec<Edit> {
    let needs_break = value.root.is_some_and(|root| {
        let leaf = value.places.last_leaf(root);
        value.places.is_block_text(leaf) && value.places.text.ends_with(['\n', '\r'])
    });
    if let Some(last) = edits
        .last_mut()
        .filter(|edit| needs_break && edit.span.end as usize == places.text.len())
    {
        last.text.push_str(places.newline);
    }
    edits
}

// ---- existing values

/// Puts a value where an old one is and proves the result.
pub(crate) fn put_value(places: &Places, old: NodeId, value: &str) -> Result<(String, Checked)> {
    let tree = parse_plain(value);
    let value_places = Places::new(&tree);
    let mut expected = Expected::like(places);
    expected.replace(old, Item::whole(&tree));
    let inside = places.comments_between(places.start(old), places.end(old));
    let header = usize::from(has_header_comment(places, old));
    expected.drop_comments(places, inside.iter().skip(header).map(|comment| comment.span));
    expected.comments.extend(
        value_places
            .comments
            .iter()
            .map(|comment| value_places.comment_text(comment)),
    );
    first_proven(places, &expected, |way| {
        let edits = Put::new(places, old).edits(value, way)?;
        with_value(value, way, false, |value| {
            Ok(with_last_break(places, value, edits.clone()))
        })
        .or(Ok(edits))
    })
}

/// True for a comment such as the one in `| # comment`, which stays for the next value.
fn has_header_comment(places: &Places, old: NodeId) -> bool {
    let goes_on_below = places.is_block_text(old) || places.is_block_collection(old) && places.has_properties(old);
    let start = places.start(old);
    let end = places.end(old).min(line_end(places.text, start));
    goes_on_below && !places.comments_between(start, end).is_empty()
}

pub(crate) fn set(places: &Places, document: usize, path: &Path, value: &str, options: SetOptions) -> Result<Done> {
    template::check_new_text(places, value)?;
    let gap = match places.tree.find(document, path) {
        Ok(_) => None,
        Err(problem) => Some(find_gap(places, document, path, problem)?),
    };
    let Some(gap) = gap else {
        let found = template::target(places, document, path)?;
        return set_existing(places, document, path, &found, value, options.read_as);
    };
    let missing = path.steps().get(gap.depth..).unwrap_or_default();
    let here: Path = path.steps().iter().take(gap.depth + 1).cloned().collect();
    if missing.len() > 1 && !options.creates_path {
        let verb = if missing.len() == 2 { "is" } else { "are" };
        let message = format!(
            "{}, and {} after it {verb} missing too",
            gap.problem.message,
            steps_in_words(missing.len() - 1)
        );
        return Err(Problem {
            code: "missing-steps",
            message,
            ..gap.problem
        });
    }
    let (mut content, mut notes) = new_value(places, None, value, options.read_as)?;
    for step in missing.iter().skip(1).rev() {
        content = wrapped(places, document, step, &content).map_err(|problem| Problem {
            message: format!("{path}: {}", problem.message),
            ..problem
        })?;
    }
    let Some(step) = missing.first() else {
        return Err(gap.problem);
    };
    let key = step_key(step, gap.collection.map(|id| places.node(id).kind))?;
    let is_new_key = key.is_some();
    let entry = NewEntry { key, value: content };
    let written_value = entry.value.clone();
    let number = gap.collection.map_or(0, |id| places.tree.children(id).count());
    let (text, checked) = match gap.collection {
        Some(collection) => {
            template::check(
                places,
                collection,
                &path.steps().iter().take(gap.depth).cloned().collect(),
            )?;
            insert(places, collection, &[entry], false)
        }
        None => first_in_document(places, &entry),
    }
    .map_err(|problem| Problem {
        message: format!("{path} cannot be added: {}", problem.message),
        ..problem
    })?;
    if is_new_key {
        notes.insert(0, Note::new(format!("{here} is a new key")));
    }
    let path = if is_new_key {
        here
    } else {
        path.steps()
            .iter()
            .take(gap.depth)
            .cloned()
            .chain([Step::Index(number)])
            .collect()
    };
    let changes = vec![Change {
        document,
        path,
        action: Action::Add(written_value),
    }];
    Ok(Done {
        text,
        checked,
        changes,
        notes,
    })
}

/// The first step of a path that leads nowhere.
struct Gap {
    /// The map or the list where something can be added. `None` if the text has no document.
    collection: Option<NodeId>,
    depth: usize,
    problem: Problem,
}

fn find_gap(places: &Places, document: usize, path: &Path, problem: Problem) -> Result<Gap> {
    if problem.code == "no-such-document" {
        let is_empty = places.tree.documents().is_empty() && document == 0 && !path.is_empty();
        return if is_empty {
            Ok(Gap {
                collection: None,
                depth: 0,
                problem,
            })
        } else {
            Err(problem)
        };
    }
    let part = |depth: usize| -> Path { path.steps().iter().take(depth).cloned().collect() };
    for (depth, step) in path.steps().iter().enumerate() {
        let Err(problem) = places.tree.find(document, &part(depth + 1)) else {
            continue;
        };
        let around = places.tree.find(document, &part(depth))?;
        let collection = places.tree.resolve(around.value)?;
        let is_empty = places.tree.is_tagged(collection, "null") && !places.node(collection).has_action;
        let can_be_added = match problem.code {
            "no-such-key" => true,
            "no-such-item" => step.as_position() == Some(Position::End),
            "not-a-map" => is_empty && (step.as_key().is_some() || step.as_position() == Some(Position::End)),
            "not-a-list" => is_empty && step.as_position() == Some(Position::End),
            _ => false,
        };
        if !can_be_added {
            return Err(problem);
        }
        if let Some(alias) = around.alias.or((collection != around.value).then_some(around.value)) {
            return Err(template::comes_from_alias(places, alias, &part(depth)));
        }
        return Ok(Gap {
            collection: Some(collection),
            depth,
            problem,
        });
    }
    Err(problem)
}

/// The key of a new entry, `None` for an item of a list.
fn step_key(step: &Step, around: Option<Kind>) -> Result<Option<String>> {
    if around != Some(Kind::Map) && step.as_position() == Some(Position::End) {
        return Ok(None);
    }
    match (step, step.as_key()) {
        (_, Some(key)) => Ok(Some(key.to_string())),
        (Step::Index(index), _) => {
            let message = format!("a new list starts with [+] and not with [{index}]");
            Err(Problem::new("wrong-step", message, "write [+] for a new item"))
        }
        _ => Err(Problem::new(
            "wrong-step",
            "a map needs a key and not [+]",
            "name the new key",
        )),
    }
}

fn set_existing(
    places: &Places,
    document: usize,
    path: &Path,
    found: &Found,
    value: &str,
    read_as: ReadAs,
) -> Result<Done> {
    let old = found.value;
    let (value, notes) = new_value(places, Some(old), value, read_as)?;
    template::check_new_value(places, old, path, &value)?;
    let (text, checked) = put_value(places, old, &value).map_err(|problem| {
        let problem = explain_anchor(places, old, problem);
        let name = if path.is_empty() {
            "the document".to_string()
        } else {
            path.to_string()
        };
        Problem {
            message: format!("{name} cannot be set: {}", problem.message),
            ..problem
        }
    })?;
    let place = places.tree.place(places.node(old).span.start);
    let mut all_notes = alias_notes(places, old);
    all_notes.extend(notes.into_iter().map(|note| note.at(place)));
    let changes = vec![Change {
        document,
        path: path.clone(),
        action: Action::Replace(value),
    }];
    Ok(Done {
        text,
        checked,
        changes,
        notes: all_notes,
    })
}

/// Says which line needs an anchor that would be gone.
pub(crate) fn explain_anchor(places: &Places, old: NodeId, problem: Problem) -> Problem {
    let span = places.node(old).outer();
    let is_about = |id: NodeId| {
        problem
            .message
            .contains(&format!("*{} would get another value", places.tree.alias(id)))
    };
    let users = places
        .tree
        .documents()
        .iter()
        .filter_map(|document| document.root)
        .flat_map(|root| places.tree.below(root));
    let is_alias = |id: &NodeId| places.node(*id).kind == Kind::Alias && is_about(*id);
    let used = users.filter(is_alias).find_map(|id| {
        let target = places.tree.anchors().target(id)?;
        let is_inside = span.contains(places.node(target).outer()) && !span.contains(places.node(id).outer());
        is_inside.then_some(id)
    });
    let Some(alias) = used else { return problem };
    let line = places.tree.place(places.node(alias).span.start).line;
    let name = places.tree.alias(alias);
    Problem {
        code: "lost-anchor",
        message: format!(
            "{} (line {line} uses the anchor &{name}, keep it in the new value)",
            problem.message
        ),
        hint: "write the anchor into the new value, or change the line that uses it first".into(),
        ..problem
    }
}

/// Tells that a change also counts for every alias of an anchor around the value.
pub(crate) fn alias_notes(places: &Places, changed: NodeId) -> Vec<Note> {
    let tree = places.tree;
    if tree.anchors().are_unused() {
        return Vec::new();
    }
    let around = std::iter::successors(Some(changed), |id| tree.parent(*id));
    let anchored: Vec<_> = around.filter(|id| tree.node(*id).anchor.is_some()).collect();
    let root = places.root(tree.node(changed).document as usize);
    let aliases = root.into_iter().flat_map(|root| tree.below(root));
    aliases
        .filter(|id| {
            tree.anchors()
                .target(*id)
                .is_some_and(|target| anchored.contains(&target))
        })
        .map(|id| {
            let message = format!("the alias *{} gets the new value too", tree.alias(id));
            Note::new(message).at(tree.place(tree.node(id).span.start))
        })
        .collect()
}

// ---- new values

fn empty_value() -> Problem {
    let hint = "write \"\" for an empty text or null for no value";
    Problem::new("empty-value", "the new value is empty", hint)
}

/// Reads the text of a new value. The old value is `None` for a new place.
pub(crate) fn new_value(
    places: &Places,
    old: Option<NodeId>,
    text: &str,
    read_as: ReadAs,
) -> Result<(String, Vec<Note>)> {
    let replaces_text = read_as == ReadAs::LikeBefore && old.is_some_and(|old| is_text(places, old));
    if read_as == ReadAs::Text || replaces_text {
        if text.trim().is_empty() && read_as == ReadAs::LikeBefore {
            return Err(empty_value());
        }
        return text_value(places, old, text, read_as);
    }
    let value = adapted_breaks(text, places.newline);
    let tree = parse(&value);
    let value = match check_value(&tree, "the new value: ")? {
        None => return Err(empty_value()),
        Some(_) => as_json(places, &tree).unwrap_or_else(|| value.clone()),
    };
    let tree = parse_plain(&value);
    let Some(root) = tree.documents().first().and_then(|document| document.root) else {
        return Err(empty_value());
    };
    let mut notes: Vec<_> = misread_note(&tree, root).into_iter().collect();
    let Some(old) = old else { return Ok((value, notes)) };
    if notes.is_empty() {
        notes.extend(type_note(places.tree, old, &tree, root));
    }
    let kept = with_old_style(places, old, &Places::new(&tree), root);
    Ok((kept, notes))
}

/// Refuses a text that is not exactly one value. Returns its root, `None` for an empty text.
pub(crate) fn check_value(tree: &Tree, before: &str) -> Result<Option<NodeId>> {
    if let Some(problem) = tree.problems().first() {
        let message = format!("{before}{}", problem.message);
        return Err(Problem {
            message,
            ..problem.clone()
        });
    }
    if tree.is_template() {
        let message = format!("{before}this is a template and not YAML");
        return Err(Problem::new("template", message, "write it into the template yourself"));
    }
    let documents = tree.documents();
    if documents.len() > 1 {
        return Err(Problem::new(
            "several-documents",
            "this is more than one document",
            "remove the lines with ---",
        ));
    }
    let Some(document) = documents.first() else {
        return Ok(None);
    };
    if tree.tokens().iter().any(|token| token.kind == TokenKind::Directive) {
        let message = "the new text must not have lines that start with %";
        return Err(Problem::new("directive", message, "remove them"));
    }
    Ok(document.root.filter(|root| !tree.node(*root).outer().is_empty()))
}

/// Gives a text the line breaks of the text around it, but only if that does not change its data.
pub(crate) fn adapted_breaks(text: &str, newline: &str) -> String {
    let adapted = with_breaks(text, newline);
    if adapted == text {
        return adapted;
    }
    let (before, after) = (parse(text), parse(&adapted));
    let places = Places::new(&before);
    let expected = Expected::like(&places);
    if expected.check(&after).is_ok() {
        adapted
    } else {
        text.to_string()
    }
}

/// True for a text, also one with a tag of its own such as `!Sub`. A word such as `yes` is none, because some programs
/// read it as a switch.
fn is_text(places: &Places, id: NodeId) -> bool {
    let tree = places.tree;
    let id = tree.resolve(id).unwrap_or(id);
    let reading = tree.reading(id);
    let is_other = tree.node(id).is_plain() && reading.yaml11 != Meaning::Text;
    tree.node(id).kind == Kind::Scalar && (tree.is_tagged(id, "str") && !is_other || keeps_tag(tree, id))
}

/// Finds tags that say more than the type of the value.
fn keeps_tag(tree: &Tree, id: NodeId) -> bool {
    tree.explicit_tag(id).is_some_and(|tag| {
        let name = tag.strip_prefix("tag:yaml.org,2002:");
        name.is_none_or(|name| matches!(name, "str" | "binary")) && tag != "!"
    })
}

fn text_value(places: &Places, old: Option<NodeId>, text: &str, read_as: ReadAs) -> Result<(String, Vec<Note>)> {
    if read_as == ReadAs::LikeBefore && is_quoted_alone(text) {
        return Ok((with_properties(places, old, text), Vec::new()));
    }
    for candidate in text_styles(places, old, text) {
        let value = with_properties(places, old, &adapted_breaks(&candidate, places.newline));
        if !holds_text(&value, text) {
            continue;
        }
        let needs_note = read_as == ReadAs::LikeBefore && is_other_in_yaml(text);
        let note = needs_note.then(|| {
            let message = format!(
                "the old value is a text, so {} is written as a text too",
                shortened(text)
            );
            Note::new(message).advise(Advice::ReadAsYaml)
        });
        return Ok((value, note.into_iter().collect()));
    }
    Err(Problem::new(
        "wrong-character",
        "the new value has characters that YAML cannot hold",
        "leave them out",
    ))
}

/// The ways to write a text, the one of the old value first.
fn text_styles(places: &Places, old: Option<NodeId>, text: &str) -> Vec<String> {
    let style = old.map(|old| places.node(old).style);
    let is_in_brackets = old
        .and_then(|old| places.tree.parent(old))
        .is_some_and(|around| places.is_flow(around));
    let spot = if is_in_brackets { Spot::Brackets } else { Spot::Value };
    let is_one_line = count_breaks(text) == 0;
    let has_own_tag = old.is_some_and(|old| keeps_tag(places.tree, old));
    let mut styles = Vec::new();
    if is_json(places) {
        return vec![json::string_for_file(text)];
    }
    if has_old_break(text) {
        // only an escape is the same for programs that take U+0085 for a line break
        return vec![double_quoted(text)];
    }
    match style {
        Some(Style::Double) => {}
        _ if !is_one_line && !is_in_brackets => styles.push(literal(text)),
        Some(Style::Single) => styles.push(single_quoted(text)),
        _ if is_one_line && (can_be_plain(text, spot) || has_own_tag) => styles.push(text.to_string()),
        _ => {}
    }
    styles.push(double_quoted(text));
    styles
}

/// Puts the anchor and the tag of the old value in front of the new one.
fn with_properties(places: &Places, old: Option<NodeId>, text: &str) -> String {
    let Some(old) = old.filter(|old| places.node(*old).kind == Kind::Scalar) else {
        return text.to_string();
    };
    let node = places.node(old);
    let mut properties = String::new();
    if let Some(anchor) = node.anchor {
        properties = format!("{} ", places.tree.raw(anchor));
    }
    if let Some(span) = node.tag.filter(|_| keeps_tag(places.tree, old)) {
        let tag = places.tree.explicit_tag(old).unwrap_or_default();
        let raw = places.tree.raw(span);
        let is_known = crate::value::expand_tag(raw, &[]).as_deref() == Some(&tag);
        properties.push_str(&if is_known {
            raw.to_string()
        } else {
            independent_tag(&tag)
        });
        properties.push(' ');
    }
    properties + text
}

fn is_quoted_alone(text: &str) -> bool {
    let tree = parse_plain(text);
    let root = tree.documents().first().and_then(|document| document.root);
    let is_whole = |root: NodeId| tree.raw(tree.node(root).span) == text.trim();
    tree.problems().is_empty()
        && root.is_some_and(|root| matches!(tree.node(root).style, Style::Single | Style::Double) && is_whole(root))
}

fn holds_text(value: &str, text: &str) -> bool {
    let tree = parse_plain(value);
    let root = tree.documents().first().and_then(|document| document.root);
    let holds = |root: NodeId| {
        tree.node(root).kind == Kind::Scalar
            && tree.value(root) == text
            && (tree.is_tagged(root, "str") && !tree.reading(root).needs_quotes() || keeps_tag(&tree, root))
    };
    tree.problems().is_empty()
        && tree.documents().len() == 1
        && tree.comments().next().is_none()
        && root.is_some_and(holds)
}

/// True if a text would be something else if it were read as YAML.
fn is_other_in_yaml(text: &str) -> bool {
    let tree = parse_plain(text);
    let Some(root) = tree.documents().first().and_then(|document| document.root) else {
        return false;
    };
    tree.problems().is_empty() && (!tree.is_tagged(root, "str") || tree.reading(root).yaml11 != Meaning::Text)
}

/// Tells that a value without quotes does not arrive as it is written.
fn misread_note(tree: &Tree, id: NodeId) -> Option<Note> {
    if !tree.node(id).is_plain() {
        return None;
    }
    let text = tree.value(id);
    let reading = tree.reading(id);
    let lost_zeros = reading.form == Form::Fraction && text.ends_with('0') && !text.contains(['e', 'E']);
    let short = text.trim_end_matches('0');
    let message = if lost_zeros && !short.ends_with('.') {
        format!("{text} is read as the number {short}")
    } else if reading.form == Form::LeadingZero {
        format!("programs with YAML 1.1 read {text} as an octal number")
    } else if reading.yaml12 == Meaning::Text && reading.yaml11 != Meaning::Text {
        format!(
            "programs with YAML 1.1 read {text} as {}, others as a text",
            meaning_in_words(&reading)
        )
    } else {
        return None;
    };
    Some(Note::new(message).advise(Advice::KeepAsText))
}

fn meaning_in_words(reading: &Reading) -> &'static str {
    match reading.yaml11 {
        Meaning::Boolean(_) => "true or false",
        Meaning::Date => "a date",
        Meaning::Null => "an empty value",
        Meaning::Merge | Meaning::Default => "a special mark",
        Meaning::Integer(_) | Meaning::Float(_) => "a number",
        Meaning::Text => "a text",
    }
}

fn type_note(old_tree: &Tree, old: NodeId, tree: &Tree, new: NodeId) -> Option<Note> {
    let is_single = |tree: &Tree, id: NodeId| tree.node(id).kind == Kind::Scalar;
    if !is_single(old_tree, old) || !is_single(tree, new) {
        return None;
    }
    let name = |tag: &str| match tag.strip_prefix("tag:yaml.org,2002:") {
        Some("str") => "a text".to_string(),
        Some("int" | "float") => "a number".to_string(),
        Some("bool") => "true or false".to_string(),
        Some("null") => String::new(),
        _ => format!("of the type {tag}"),
    };
    let (before, after) = (name(&old_tree.tag(old)), name(&tree.tag(new)));
    if before == after || before.is_empty() || after.is_empty() {
        return None;
    }
    let advice = if before == "a text" {
        ", put it in quotes to keep it a text"
    } else {
        ""
    };
    Some(Note::new(format!("the value was {before} and is now {after}{advice}")))
}

/// Writes a new value as JSON if the text around it is JSON.
fn as_json(places: &Places, value: &Tree) -> Option<String> {
    let root = value.documents().first()?.root?;
    (is_json(places) && value.comments().next().is_none()).then(|| in_braces(value, root, Braces::Json))?
}

/// Gives a new value the anchor of the old one, and its quotes if both are texts.
fn with_old_style(places: &Places, old: NodeId, value: &Places, root: NodeId) -> String {
    let (old_node, node) = (places.node(old), value.node(root));
    let mut text = value.text.to_string();
    let is_plain_text = node.is_plain() && !value.tree.reading(root).needs_quotes() && node.anchor.is_none();
    if is_plain_text && value.comments.is_empty() && !value.tree.value(root).contains('\n') {
        match old_node.style {
            Style::Single => text = single_quoted(&value.tree.value(root)),
            Style::Double => text = double_quoted(&value.tree.value(root)),
            _ => {}
        }
    }
    let Some(anchor) = old_node
        .anchor
        .filter(|_| node.anchor.is_none() && node.kind != Kind::Alias)
    else {
        return text;
    };
    let is_below = value.is_block_collection(root) && !value.has_properties(root);
    let mut start = 0;
    while start < text.len() && is_blank_line(&text, start) {
        start = next_line(&text, start);
    }
    let separator = if is_below { places.newline } else { " " };
    format!(
        "{}{separator}{}",
        places.tree.raw(anchor),
        slice(&text, start, text.len())
    )
}

// ---- new entries

/// A key with its value, or an item of a list.
#[derive(Clone, Debug)]
pub(crate) struct NewEntry {
    pub(crate) key: Option<String>,
    /// The value as a text of its own.
    pub(crate) value: String,
}

/// A map or a list with the value as its only entry.
fn wrapped(places: &Places, document: usize, step: &Step, value: &str) -> Result<String> {
    let key = step_key(step, None)?;
    let entry = NewEntry {
        key,
        value: value.to_string(),
    };
    entries_text(places, document, &[entry])
}

/// A text with nothing but some new entries.
fn entries_text(places: &Places, document: usize, entries: &[NewEntry]) -> Result<String> {
    let trees: Vec<_> = entries.iter().map(|entry| parse_plain(&entry.value)).collect();
    let mut first_problem = None;
    for way in WAYS {
        let mut text = String::new();
        let mut is_possible = true;
        for entry in entries {
            let site = Site {
                parent_column: Some(0),
                indent: places.indent_step(document),
                is_in_list: entry.key.is_none(),
                key_comment: String::new(),
                newline: places.newline,
            };
            match with_value(&entry.value, way, false, |value| {
                Ok(entry_text(entry.key.as_deref(), value, site))
            }) {
                Ok(written) => text.push_str(&(written + places.newline)),
                Err(problem) => {
                    is_possible = false;
                    first_problem = first_problem.or(Some(problem).filter(|problem| problem.code != "no-way"));
                }
            }
        }
        if !is_possible {
            continue;
        }
        match check_entries(&text, entries, &trees) {
            Ok(()) => return Ok(text),
            Err(problem) => first_problem = first_problem.or(Some(problem)),
        }
    }
    Err(first_problem.unwrap_or_else(crate::put::no_way))
}

/// Compares new entries with what they should hold. Aliases may lead to anchors of the text around.
fn check_entries(text: &str, entries: &[NewEntry], trees: &[Tree]) -> Result<()> {
    let tree = parse_plain(text);
    let wrong = || Problem::new("other-data", "the new entries would become something else", "");
    if let Some(problem) = tree.problems().first() {
        return Err(problem.clone());
    }
    let root = tree
        .documents()
        .first()
        .and_then(|document| document.root)
        .ok_or_else(wrong)?;
    let places = Places::new(&tree);
    let found = places.entries(root);
    if found.len() != entries.len() || tree.documents().len() != 1 {
        return Err(wrong());
    }
    for ((found, entry), value) in found.iter().zip(entries).zip(trees) {
        let has_key = found.key.map(|key| tree.value(key).into_owned()) == entry.key;
        let root = value.documents().first().and_then(|document| document.root);
        let has_value = match root {
            Some(root) => crate::proof::same_value(value, root, &tree, found.value).is_ok(),
            None => places.is_absent(found.value),
        };
        if !has_key || !has_value {
            return Err(wrong());
        }
    }
    Ok(())
}

/// A key or a dash with its value, without a line break at its end.
pub(crate) fn entry_text(key: Option<&str>, value: &Value, mut site: Site) -> String {
    let column = site.parent_column.unwrap_or(0);
    let indentation = spaces(column);
    let Some(key) = key else {
        site.indent = column + 2;
        return format!("{indentation}-{}", site.render(value));
    };
    format!(
        "{indentation}{}:{}",
        quoted_if_needed(key, Spot::Key),
        site.render(value)
    )
}

/// Adds entries at the end of a map or a list. With `is_apart`, a comment that stands last keeps its owner.
pub(crate) fn insert(
    places: &Places,
    collection: NodeId,
    entries: &[NewEntry],
    is_apart: bool,
) -> Result<(String, Checked)> {
    if places.node(collection).first.is_none() {
        return fill(places, collection, entries);
    }
    let trees: Vec<_> = entries.iter().map(|entry| parse_plain(&entry.value)).collect();
    let mut expected = Expected::like(places);
    for (entry, tree) in entries.iter().zip(&trees) {
        expected.add(collection, entry.key.as_deref().map(Item::Key));
        expected.add(collection, [Item::whole(tree)]);
        expected.comments.extend(
            tree.comments()
                .map(|comment| tree.raw(comment.span).trim_end_matches([' ', '\t'])),
        );
    }
    first_proven(places, &expected, |way| {
        if places.is_flow(collection) {
            in_brackets(places, collection, entries, way)
        } else {
            below(places, collection, entries, way, is_apart)
        }
    })
}

/// Writes the first entries into a map or a list that has none.
fn fill(places: &Places, collection: NodeId, entries: &[NewEntry]) -> Result<(String, Checked)> {
    let text = entries_text(places, places.node(collection).document as usize, entries)?;
    let tree = parse_plain(&text);
    let text = as_json(places, &tree).unwrap_or_else(|| text.clone());
    let tree = parse_plain(&text);
    let Some(root) = tree.documents().first().and_then(|document| document.root) else {
        return Err(empty_value());
    };
    put_value(
        places,
        collection,
        &with_old_style(places, collection, &Places::new(&tree), root),
    )
}

/// Writes the first entry into a text without any value.
fn first_in_document(places: &Places, entry: &NewEntry) -> Result<(String, Checked)> {
    let text = entries_text(places, 0, std::slice::from_ref(entry))?;
    let tree = parse_plain(&text);
    let mut expected = Expected::documents(vec![Item::whole(&tree)]);
    let all = places.comments.iter().map(|comment| places.comment_text(comment));
    expected.comments = all
        .chain(tree.comments().map(|comment| tree.raw(comment.span)))
        .collect();
    expected.areas.push(Span::new(0, places.text.len()));
    let value_places = Places::new(&tree);
    let end = places.text.len().max(if places.text == BYTE_ORDER_MARK {
        BYTE_ORDER_MARK.len()
    } else {
        0
    });
    prove(
        places,
        &expected,
        &[place_into_nothing(places, end, &Value::new(&value_places))],
    )
}

fn below(places: &Places, collection: NodeId, entries: &[NewEntry], way: Way, is_apart: bool) -> Result<Vec<Edit>> {
    let text = places.text;
    let old = places.entries(collection);
    let Some(last) = old.last() else {
        return Err(crate::put::no_way());
    };
    let (end, is_comment) = end_with_comments(places, &old, last.index);
    let column = places.column(last.start);
    let at = if crate::lines::is_line_start(text, end) && end > last.start {
        end
    } else {
        next_line(text, end)
    };
    let stand_apart = has_blank_lines(places, &old);
    let leaf = places.last_leaf(last.value);
    let header = slice(text, places.node(leaf).span.start as usize, places.header_end(leaf));
    // an empty line right below such a text would become a part of it
    let keeps_empty_lines = places.is_block_text(leaf) && header.contains('+') && end == places.end(leaf);
    let mut written = String::new();
    for (number, entry) in entries.iter().enumerate() {
        let is_below_comment = number == 0 && is_apart && is_comment;
        let gap = if is_below_comment || stand_apart && !(number == 0 && keeps_empty_lines) {
            places.newline
        } else {
            ""
        };
        let site = Site {
            parent_column: Some(column),
            indent: column + places.step(collection),
            is_in_list: places.node(collection).kind == Kind::List,
            key_comment: String::new(),
            newline: places.newline,
        };
        let line = with_value(&entry.value, way, false, |value| {
            Ok(entry_text(entry.key.as_deref(), value, site))
        })?;
        written.push_str(&format!("{gap}{line}{}", places.newline));
    }
    if crate::lines::is_line_start(text, at) {
        return Ok(vec![edit(at, at, written)]);
    }
    // the file has no line break at its end, and it stays like this
    let content = written.strip_suffix(places.newline).unwrap_or(&written);
    let mut edits = vec![edit(at, at, format!("{}{content}", places.newline))];
    edits.extend(places.closing(places.node(collection).document as usize));
    Ok(edits)
}

/// The end of an entry with the comments directly below it, and whether one of them could also belong to a next entry.
pub(crate) fn end_with_comments(places: &Places, entries: &[Entry], index: usize) -> (usize, bool) {
    let Some(entry) = entries.get(index) else {
        return (0, false);
    };
    let to = places.comment_range(entries, index).end as usize;
    let mut end = places.end(entry.value).max(entry.mark.unwrap_or(0));
    let mut is_comment = false;
    let column = places.column(entry.start);
    for comment in places.comments_between(end, to) {
        let start = comment.span.start as usize;
        let comment_column = places.column(start);
        if comment.has_own_line && (places.has_blank_line(end, start) || comment_column < column) {
            break;
        }
        end = comment.span.end as usize;
        is_comment = comment.has_own_line && comment_column == column;
    }
    (end, is_comment)
}

/// True if all entries stand apart from each other.
fn has_blank_lines(places: &Places, entries: &[Entry]) -> bool {
    let stands_apart = |entry: &Entry| {
        let (end, _) = end_with_comments(places, entries, entry.index - 1);
        let after = if crate::lines::is_line_start(places.text, end) {
            end
        } else {
            next_line(places.text, end)
        };
        after < entry.start && is_blank_line(places.text, after)
    };
    entries.len() > 1 && entries.iter().skip(1).all(stands_apart)
}

/// Adds entries inside `{ }` or `[ ]`.
fn in_brackets(places: &Places, collection: NodeId, entries: &[NewEntry], way: Way) -> Result<Vec<Edit>> {
    if places.node(collection).is_bare {
        let message = "a pair without { } cannot get a second key";
        return Err(Problem::new("bare-pair", message, "write it with { } first"));
    }
    let text = places.text;
    let old = places.entries(collection);
    let Some(last) = old.last() else {
        return Err(crate::put::no_way());
    };
    let has_own_line = is_first_on_line(text, last.start);
    let before = if has_own_line {
        format!(
            "{}{}",
            places.newline,
            slice(text, line_start_of_text(text, last.start), last.start)
        )
    } else {
        " ".to_string()
    };
    let mut end = places.end(last.value).max(last.mark.unwrap_or(0));
    let comma = comma_after(places, end, places.end(collection));
    let mut edits = Vec::new();
    match comma {
        Some(comma) => end = comma + 1,
        // libyaml refuses a comma directly behind the colon of an empty value
        None if slice(text, end.saturating_sub(1), end) == ":" || places.is_only_tag(last.value) => {
            edits.push(edit(end, end, " ,"));
        }
        None => edits.push(edit(end, end, ",")),
    }
    if has_own_line && let Some(comment) = places.comments_between(end, line_end(text, end)).first() {
        end = comment.span.end as usize;
    }
    let is_json = is_json(places);
    let pieces: Result<Vec<_>> = entries
        .iter()
        .map(|entry| Ok(before.clone() + &flow_text(entry, way, is_json)?))
        .collect();
    let comma = if comma.is_some() { "," } else { "" };
    edits.push(edit(end, end, pieces?.join(",") + comma));
    Ok(edits)
}

pub(crate) fn flow_text(entry: &NewEntry, way: Way, is_json: bool) -> Result<String> {
    let value = with_value(&entry.value, way, true, |value| {
        let json = || in_braces(value.places.tree, value.root?, Braces::Json);
        let has_comments = !value.places.comments.is_empty();
        match is_json.then(json).flatten() {
            _ if has_comments && value.root.is_none() => Err(comment_in_brackets()),
            Some(written) => Ok(written),
            None => text_in_brackets(value),
        }
    })?;
    Ok(match &entry.key {
        None => value,
        Some(key) if is_json => format!("{}: {value}", json::string_for_file(key)),
        Some(key) => format!("{}: {value}", quoted_if_needed(key, Spot::Brackets)),
    })
}

/// Finds the comma between an entry and the next one or the closing bracket.
pub(crate) fn comma_after(places: &Places, at: usize, end: usize) -> Option<usize> {
    let tokens = places.tree.tokens();
    let first = tokens.partition_point(|token| (token.span.start as usize) < at);
    let rest = tokens.get(first..).unwrap_or_default().iter();
    let mut near = rest.take_while(|token| (token.span.start as usize) < end);
    let next = near.find(|token| !crate::entries::is_gap(token.kind))?;
    (next.kind == TokenKind::Comma).then_some(next.span.start as usize)
}

/// The first line break of a text that is there already, or of a new one.
pub(crate) fn common_break<'b>(existing: &'b str, others: impl Iterator<Item = &'b str>) -> &'b str {
    if existing.contains(['\n', '\r']) {
        return first_break(existing);
    }
    let mut found = others.filter(|text| text.contains(['\n', '\r'])).map(first_break);
    let Some(first) = found.next() else { return "\n" };
    if found.all(|other| other == first) { first } else { "\n" }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_with(text: &str, path: &str, value: &str, options: SetOptions) -> Result<Changed> {
        let tree = parse(text).valid().unwrap();
        let mut editor = Editor::new(&tree)?;
        editor.set(0, &path.parse()?, value, options)?;
        editor.finish()
    }

    fn set(text: &str, path: &str, value: &str, read_as: ReadAs) -> String {
        let options = SetOptions {
            read_as,
            creates_path: false,
        };
        set_with(text, path, value, options).map_or_else(|problem| problem.to_string(), |changed| changed.text)
    }

    #[test]
    fn values_are_changed_and_nothing_else() {
        for (name, text, path, value, expected) in [
            (
                "number",
                "a: 1\nb:   2 # two\nc: 3\n",
                "b",
                "22",
                "a: 1\nb:   22 # two\nc: 3\n",
            ),
            (
                "deep",
                "a:\n  - x: 1\n    y: 2\n",
                "a[0].y",
                "3",
                "a:\n  - x: 1\n    y: 3\n",
            ),
            ("keeps single quotes", "a: 'x' # c\n", "a", "it's", "a: 'it''s' # c\n"),
            ("keeps double quotes", "a: \"x\"\n", "a", "y z", "a: \"y z\"\n"),
            ("empty value", "a: # c\nb: 1\n", "a", "5", "a: 5 # c\nb: 1\n"),
            ("lines at the end", "a: 1", "a", "|\n  x\n", "a: |\n  x\n"),
            (
                "lines that end without a break",
                "a: 1\nb: 2\n",
                "a",
                "|\n  x",
                "a: |-\n  x\nb: 2\n",
            ),
            (
                "kept lines before blank lines",
                "a: 1\n\n\nb: 2\n",
                "a",
                "|+\n  x\n",
                "a: |\n  x\n\n\nb: 2\n",
            ),
            (
                "two kept lines before blank lines",
                "a: 1\n\n\nb: 2\n",
                "a",
                "|+\n  x\n\n",
                "a: \"x\\n\\n\"\n\n\nb: 2\n",
            ),
            (
                "kept lines before a key",
                "a: 1\nb: 2\n",
                "a",
                "|+\n  x\n\n\n",
                "a: |+\n  x\n\n\nb: 2\n",
            ),
            (
                "text with a comma inside braces",
                "a: {b: 1}\n",
                "a.b",
                "x, y",
                "a: {b: \"x, y\"}\n",
            ),
            (
                "lines inside braces",
                "a: {b: 1}\n",
                "a.b",
                "|\n  x\n",
                "a: {b: \"x\\n\"}\n",
            ),
            (
                "map inside braces",
                "a: {b: 1}\n",
                "a.b",
                "x: 1\ny:\n- 2\n",
                "a: {b: {x: 1, y: [2]}}\n",
            ),
            ("anchor stays", "a: &x 1\nb: *x\n", "a", "2", "a: &x 2\nb: *x\n"),
            ("in place of an alias", "a: &x 1\nb: *x\n", "b", "2", "a: &x 1\nb: 2\n"),
            ("an alias", "a: &x 1\nb: 2\n", "b", "*x", "a: &x 1\nb: *x\n"),
            (
                "windows line endings",
                "a: 1\r\nb: 2\r\n",
                "a",
                "x: 1\ny: 2\n",
                "a:\r\n  x: 1\r\n  y: 2\r\nb: 2\r\n",
            ),
            ("no line break at the end", "a: 1\nb: 2", "b", "3", "a: 1\nb: 3"),
            ("whole document", "# c\na: 1\n# d\n", "", "[1]", "# c\n[1]\n# d\n"),
            (
                "big number",
                "a: 1\n",
                "a",
                "12345678901234567890123",
                "a: 12345678901234567890123\n",
            ),
            ("key with a dot", "a.b:\n  c: 1\n", "\"a.b\".c", "2", "a.b:\n  c: 2\n"),
            ("json pointer", "a/b:\n  - 1\n", "/a~1b/0", "2", "a/b:\n  - 2\n"),
            (
                "missing key",
                "a: 1\n",
                "a.b",
                "1",
                "line 1, column 4: there is nothing at a.b: this is a single value, not a map",
            ),
            ("nothing", "a: 1\n", "a", " ", "the new value is empty"),
            ("only a comment", "a: 1\n", "a", "# c", "the new value is empty"),
            (
                "through an alias",
                "a: &a\n  x: 1\nb: *a\n",
                "b.x",
                "2",
                "line 3, column 4: b.x comes from the alias on line 3, change it at the anchor &a on line 1",
            ),
            (
                "comment inside braces",
                "a: {b: 1}\n",
                "a.b",
                "2 # c",
                "a.b cannot be set: a comment cannot stand around a value inside { } or [ ]",
            ),
        ] {
            assert_eq!(set(text, path, value, ReadAs::Yaml), expected, "{name}");
        }
        for (text, path, value, expected) in [
            ("a:\n  x: &x 1\nb: *x\n", "a", "2", "line 3 uses the anchor &x"),
            (
                "a: &x\n  b: &x 1\nc: *x\n",
                "a",
                "2",
                "the alias *x would get another value",
            ),
            (
                "a:\n  b: &x 1\nc: *x\n",
                "a",
                "{b: &x 2}",
                "the alias *x would get another value",
            ),
            (
                "a: 1\nb: &x 2\nc:\n  d: 3\ne: *x\n",
                "c.d",
                "&x 4",
                "the alias *x would get another value",
            ),
            ("a: 1\n", "a", "*x", "*x"),
            ("a: 1\n", "a", "1\n---\n2", "more than one document"),
            ("a: 1\n", "a", "x: y: z", "the new value: "),
        ] {
            let found = set(text, path, value, ReadAs::Yaml);
            assert!(
                found.contains(expected) && found != text,
                "{text:?} {path} {value:?}: {found}"
            );
        }
    }

    #[test]
    fn a_text_stays_a_text() {
        use ReadAs::{LikeBefore, Text, Yaml};
        for (text, value, read_as, expected, note) in [
            (
                "a: \"3.9\"\n",
                "3.10",
                LikeBefore,
                "a: \"3.10\"\n",
                "the old value is a text, so 3.10 is written as a text too",
            ),
            (
                "a: 1.2.0\n",
                "1.10",
                LikeBefore,
                "a: \"1.10\"\n",
                "the old value is a text, so 1.10 is written as a text too",
            ),
            ("a: 1.2.0 # c\n", "1.3.0", LikeBefore, "a: 1.3.0 # c\n", ""),
            (
                "a: text\n",
                "no",
                LikeBefore,
                "a: \"no\"\n",
                "the old value is a text, so no is written as a text too",
            ),
            (
                "a: 'x'\n",
                "on",
                LikeBefore,
                "a: 'on'\n",
                "the old value is a text, so on is written as a text too",
            ),
            ("a: 'x'\n", "it's", LikeBefore, "a: 'it''s'\n", ""),
            // for programs with YAML 1.1 these characters are line breaks
            ("a: !b x\n", "1\n\u{85}2", LikeBefore, "a: !b \"1\\n\\x852\"\n", ""),
            ("a: !b x\n", "1\u{2028}2", LikeBefore, "a: !b \"1\\u20282\"\n", ""),
            (
                "a: text\n",
                "null",
                LikeBefore,
                "a: \"null\"\n",
                "the old value is a text, so null is written as a text too",
            ),
            (
                "a: text\n",
                "12:30",
                LikeBefore,
                "a: \"12:30\"\n",
                "the old value is a text, so 12:30 is written as a text too",
            ),
            ("a: 80:80\n", "8080:80", LikeBefore, "a: 8080:80\n", ""),
            ("a: text\n", "192.168.1.1", LikeBefore, "a: 192.168.1.1\n", ""),
            (
                "a: text\n",
                "[a, b]",
                LikeBefore,
                "a: \"[a, b]\"\n",
                "the old value is a text, so [a, b] is written as a text too",
            ),
            ("a: text\n", "\"8080\"", LikeBefore, "a: \"8080\"\n", ""),
            ("a: text\n", "a, b #c", LikeBefore, "a: \"a, b #c\"\n", ""),
            ("a: text\nb: 1\n", "x\ny", LikeBefore, "a: |-\n  x\n  y\nb: 1\n", ""),
            (
                "a: \"text\"\nb: 1\n",
                "x\ny\n",
                LikeBefore,
                "a: \"x\\ny\\n\"\nb: 1\n",
                "",
            ),
            (
                "a: |\n  x\n  y\nb: 1\n",
                "5",
                LikeBefore,
                "a: \"5\"\nb: 1\n",
                "the old value is a text, so 5 is written as a text too",
            ),
            (
                "a: &x !!str 5\n",
                "7",
                LikeBefore,
                "a: &x !!str 7\n",
                "the old value is a text, so 7 is written as a text too",
            ),
            ("a: !Sub \"${x}\"\n", "${y}", LikeBefore, "a: !Sub \"${y}\"\n", ""),
            ("a: !Ref One\n", "Two", LikeBefore, "a: !Ref Two\n", ""),
            ("a: 8080\n", "9090", LikeBefore, "a: 9090\n", ""),
            (
                "a: 3.9\n",
                "3.10",
                LikeBefore,
                "a: 3.10\n",
                "3.10 is read as the number 3.1",
            ),
            (
                "a: 1\n",
                "x",
                LikeBefore,
                "a: x\n",
                "the value was a number and is now a text",
            ),
            ("a: true\n", "false", LikeBefore, "a: false\n", ""),
            (
                "a: yes\n",
                "no",
                LikeBefore,
                "a: no\n",
                "programs with YAML 1.1 read no as true or false, others as a text",
            ),
            (
                "a: 'yes'\n",
                "no",
                LikeBefore,
                "a: 'no'\n",
                "the old value is a text, so no is written as a text too",
            ),
            (
                "a: 12:30\n",
                "13:45",
                LikeBefore,
                "a: 13:45\n",
                "programs with YAML 1.1 read 13:45 as a number, others as a text",
            ),
            (
                "a: 5\n",
                "010",
                LikeBefore,
                "a: 010\n",
                "programs with YAML 1.1 read 010 as an octal number",
            ),
            ("a:\n", "5", LikeBefore, "a: 5\n", ""),
            ("a: [1]\n", "[2, 3]", LikeBefore, "a: [2, 3]\n", ""),
            ("a: 5\n", "6", Text, "a: \"6\"\n", ""),
            ("a: x\n", "\"y\"", Text, "a: \"\\\"y\\\"\"\n", ""),
            ("a: x\n", "", Text, "a: \"\"\n", ""),
            ("a: \"x\"\n", "[a, b]", Yaml, "a: [a, b]\n", ""),
            (
                "a: \"3.9\"\n",
                "5",
                Yaml,
                "a: 5\n",
                "the value was a text and is now a number, put it in quotes to keep it a text",
            ),
        ] {
            let options = SetOptions {
                read_as,
                creates_path: false,
            };
            let changed = set_with(text, "a", value, options).unwrap_or_else(|problem| panic!("{value}: {problem}"));
            let notes: Vec<_> = changed.notes.iter().map(|note| note.message.as_str()).collect();
            assert_eq!(
                (changed.text.as_str(), notes.join("|").as_str()),
                (expected, note),
                "{text:?} gets {value:?}"
            );
        }
        let changed = set_with("a: &x 1\nb: *x\n", "a", "2", SetOptions::default()).unwrap();
        assert_eq!(
            changed.notes[0].to_string(),
            "line 2, column 4: the alias *x gets the new value too"
        );
        assert_eq!(
            set("a: &x '1'\nb: *x\n", "b", "2", ReadAs::LikeBefore),
            "a: &x '1'\nb: \"2\"\n"
        );
        assert_eq!(
            set("a: {b: text}\n", "a.b", "x\ny", ReadAs::LikeBefore),
            "a: {b: \"x\\ny\"}\n"
        );
    }

    #[test]
    fn new_entries_stand_like_the_others() {
        for (name, text, path, value, creates_path, expected) in [
            ("key at the end", "a: 1\nb: 2\n", "c", "3", false, "a: 1\nb: 2\nc: 3\n"),
            (
                "same indentation",
                "a:\n    b: 1\nc: 2\n",
                "a.d",
                "3",
                false,
                "a:\n    b: 1\n    d: 3\nc: 2\n",
            ),
            (
                "key after a deep value",
                "a:\n  b:\n    - c: 1\n      d: 2\ne: 3\n",
                "a.f",
                "4",
                false,
                "a:\n  b:\n    - c: 1\n      d: 2\n  f: 4\ne: 3\n",
            ),
            (
                "key on the line of a dash",
                "- a: 1\n- b: 2\n",
                "[0].c",
                "3",
                false,
                "- a: 1\n  c: 3\n- b: 2\n",
            ),
            ("quoted key", "a: 1\n", "\"on\"", "x", false, "a: 1\n\"on\": x\n"),
            (
                "key with a dot",
                "a.yml: 1\n",
                "\"b.yml\"",
                "2",
                false,
                "a.yml: 1\nb.yml: 2\n",
            ),
            (
                "map",
                "a: 1\nb: 2\n",
                "c",
                "d: 3\ne:\n- 4\n",
                false,
                "a: 1\nb: 2\nc:\n  d: 3\n  e:\n  - 4\n",
            ),
            (
                "lines",
                "a: 1\nb: 2\n",
                "c",
                "|\n x\n y\n",
                false,
                "a: 1\nb: 2\nc: |\n x\n y\n",
            ),
            (
                "comment beside the last value",
                "a: 1 # one\n",
                "b",
                "2",
                false,
                "a: 1 # one\nb: 2\n",
            ),
            (
                "comments directly below",
                "a:\n  b: 1\n  # - below\n\n  # apart\nc: 2\n",
                "a.d",
                "3",
                false,
                "a:\n  b: 1\n  # - below\n  d: 3\n\n  # apart\nc: 2\n",
            ),
            (
                "last line of a file",
                "a: 1\n\n# vim: ts=2\n",
                "b",
                "2",
                false,
                "a: 1\nb: 2\n\n# vim: ts=2\n",
            ),
            ("no line break at the end", "a: 1", "b", "2", false, "a: 1\nb: 2"),
            (
                "lines without a break at the end",
                "a: |\n  x",
                "b",
                "2",
                false,
                "a: |-\n  x\nb: 2",
            ),
            (
                "kept blank lines",
                "a: |+\n  x\n\n",
                "b",
                "2",
                false,
                "a: |+\n  x\n\nb: 2\n",
            ),
            (
                "blank lines between all",
                "a: 1\n\nb: 2\n\n# c\nc: 3\n",
                "d",
                "4",
                false,
                "a: 1\n\nb: 2\n\n# c\nc: 3\n\nd: 4\n",
            ),
            (
                "windows line endings",
                "a:\r\n  b: 1\r\n",
                "a.c",
                "2",
                false,
                "a:\r\n  b: 1\r\n  c: 2\r\n",
            ),
            ("end of a document", "a: 1\n...\n", "b", "2", false, "a: 1\nb: 2\n...\n"),
            (
                "first of two documents",
                "a: 1\n---\nb: 2\n",
                "c",
                "3",
                false,
                "a: 1\nc: 3\n---\nb: 2\n",
            ),
            ("question mark", "? a\n: 1\n", "b", "2", false, "? a\n: 1\nb: 2\n"),
            (
                "item",
                "a:\n  - 1\nb: 2\n",
                "a[+]",
                "3",
                false,
                "a:\n  - 1\n  - 3\nb: 2\n",
            ),
            (
                "item without indentation",
                "a:\n- 1\nb: 2\n",
                "a[+]",
                "3",
                false,
                "a:\n- 1\n- 3\nb: 2\n",
            ),
            (
                "item after an item that is a comment",
                "a:\n  - 80\n  # - 443\nb: 1\n",
                "a[+]",
                "8080",
                false,
                "a:\n  - 80\n  # - 443\n  - 8080\nb: 1\n",
            ),
            (
                "map over lines as an item",
                "a:\n  - b: 1\n",
                "a[+]",
                "b: 2\nc: 3\n",
                false,
                "a:\n  - b: 1\n  - b: 2\n    c: 3\n",
            ),
            (
                "list in a list",
                "- - 1\n  - 2\n",
                "[0][+]",
                "3",
                false,
                "- - 1\n  - 2\n  - 3\n",
            ),
            (
                "key inside braces",
                "a: {b: 1} # c\n",
                "a.c",
                "2",
                false,
                "a: {b: 1, c: 2} # c\n",
            ),
            (
                "item inside brackets",
                "a: [1, 2]\n",
                "a[+]",
                "x, y",
                false,
                "a: [1, 2, \"x, y\"]\n",
            ),
            (
                "comma at the end",
                "a: [1, 2,]\n",
                "a[+]",
                "3",
                false,
                "a: [1, 2, 3,]\n",
            ),
            (
                "behind an empty value",
                "{a: 1, b:}\n",
                "c",
                "3",
                false,
                "{a: 1, b: , c: 3}\n",
            ),
            (
                "behind an empty value in a list",
                "[a:]\n",
                "[+]",
                "3",
                false,
                "[a: , 3]\n",
            ),
            (
                "behind a tag",
                "{a: !!null }\n",
                "c",
                "3",
                false,
                "{a: !!null , c: 3 }\n",
            ),
            ("a tag in brackets", "{a: 1}\n", "c", "!x", false, "{a: 1, c: !x }\n"),
            (
                "a tag and an anchor in brackets",
                "[1]\n",
                "[+]",
                "&y !x",
                false,
                "[1, &y !x ]\n",
            ),
            (
                "brackets over lines",
                "a: [\n  1, # one\n  2 # two, 2\n]\n",
                "a[+]",
                "3",
                false,
                "a: [\n  1, # one\n  2, # two, 2\n  3\n]\n",
            ),
            (
                "brackets over lines with a comma",
                "a: [\n  1,\n  2, # two\n]\n",
                "a[+]",
                "3",
                false,
                "a: [\n  1,\n  2, # two\n  3,\n]\n",
            ),
            (
                "json",
                "{\n  \"a\": 1,\n  \"b\": {\"c\": \"d\"}\n}\n",
                "b.e",
                "f",
                false,
                "{\n  \"a\": 1,\n  \"b\": {\"c\": \"d\", \"e\": \"f\"}\n}\n",
            ),
            (
                "json over lines",
                "{\n  \"a\": 1\n}\n",
                "b",
                "[1, \"x\"]",
                false,
                "{\n  \"a\": 1,\n  \"b\": [1, \"x\"]\n}\n",
            ),
            (
                "map inside braces",
                "a: {b: 1}\n",
                "a.c",
                "d: 1\ne: 2\n",
                false,
                "a: {b: 1, c: {d: 1, e: 2}}\n",
            ),
            ("empty value", "a:\nb: 1\n", "a.c", "2", false, "a:\n  c: 2\nb: 1\n"),
            (
                "empty value with a comment",
                "a: # why\nb: 1\n",
                "a[+]",
                "2",
                false,
                "a: # why\n  - 2\nb: 1\n",
            ),
            (
                "empty map",
                "a: {} # why\nb: 1\n",
                "a.c",
                "2",
                false,
                "a: # why\n  c: 2\nb: 1\n",
            ),
            ("empty list", "a: []\n", "a[+]", "2", false, "a:\n  - 2\n"),
            (
                "empty list inside braces",
                "a: {b: []}\n",
                "a.b[+]",
                "2",
                false,
                "a: {b: [2]}\n",
            ),
            (
                "empty map with an anchor",
                "a: &x {}\nb: *x\n",
                "a.c",
                "2",
                false,
                "a: &x\n  c: 2\nb: *x\n",
            ),
            ("empty file", "", "a", "1", false, "a: 1\n"),
            ("only a byte order mark", "\u{FEFF}", "a", "1", false, "\u{FEFF}a: 1\n"),
            (
                "below a text that keeps its empty lines",
                "a: 1\n\nb: |+\n  x\n",
                "c",
                "2",
                false,
                "a: 1\n\nb: |+\n  x\nc: 2\n",
            ),
            (
                "below a comment after such a text",
                "a: 1\n\nb: |+\n  x\n# c\n",
                "d",
                "2",
                false,
                "a: 1\n\nb: |+\n  x\n# c\n\nd: 2\n",
            ),
            ("only a comment", "# c\n", "a", "1", false, "# c\na: 1\n"),
            ("only the mark of a document", "---", "a", "1", false, "---\na: 1\n"),
            ("whole path", "a: 1\n", "b.c.d", "2", true, "a: 1\nb:\n  c:\n    d: 2\n"),
            (
                "whole path with a list",
                "a: 1\n",
                "b.c[+].d",
                "x",
                true,
                "a: 1\nb:\n  c:\n    - d: x\n",
            ),
            ("whole path in an empty file", "", "a.b", "1", true, "a:\n  b: 1\n"),
            (
                "rest of a path",
                "a:\n    b: 1\n",
                "a.c.d",
                "2",
                true,
                "a:\n    b: 1\n    c:\n        d: 2\n",
            ),
            (
                "rest of a path inside braces",
                "a: {b: 1}\n",
                "a.c.d",
                "2",
                true,
                "a: {b: 1, c: {d: 2}}\n",
            ),
            (
                "lines at the end of a whole path",
                "a: 1\n",
                "b.c",
                "|\n  x\n\n   y\n",
                true,
                "a: 1\nb:\n  c: |\n    x\n\n     y\n",
            ),
            (
                "text before an action",
                "{{ if x }}\na:\n  b: 1\n{{ end }}\nc: 1\n",
                "a.d",
                "2",
                false,
                "{{ if x }}\na:\n  b: 1\n  d: 2\n{{ end }}\nc: 1\n",
            ),
        ] {
            let options = SetOptions {
                read_as: ReadAs::LikeBefore,
                creates_path,
            };
            let found = set_with(text, path, value, options);
            let found = found.map_or_else(|problem| problem.to_string(), |changed| changed.text);
            assert_eq!(found, expected, "{name}");
        }
    }

    #[test]
    fn missing_steps_are_named() {
        let problem = set_with("a: 1\n", "b.c.d", "1", SetOptions::default()).unwrap_err();
        assert_eq!(problem.code, "missing-steps");
        assert!(
            problem
                .message
                .ends_with("the keys are a, and 2 steps after it are missing too"),
            "{problem}"
        );
        for (text, path, expected) in [
            ("a: 1\n", "b[0].c", "a new list starts with [+] and not with [0]"),
            ("a: [1]\n", "a[3]", "the list has 1 item"),
            ("a: &x {b: 1}\nc: *x\n", "c.d", "comes from the alias on line 2"),
            ("a: !my:null # c\n", "a.b", "an empty value, not a map"),
            ("{{ if x }}\na: 1\n{{ end }}\n", "b", "belongs to this value"),
            ("a:\n  b: {{ x }}-z\n{{ y }}\n", "a.c", "only the template decides"),
        ] {
            let options = SetOptions {
                creates_path: true,
                ..SetOptions::default()
            };
            let problem = set_with(text, path, "1", options).unwrap_err().to_string();
            assert!(problem.contains(expected), "{text:?} {path}: {problem}");
        }
    }

    #[test]
    fn a_refused_step_changes_nothing() {
        let tree = parse("a: 1\nb: 2\n").valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        editor
            .set(0, &"a".parse().unwrap(), "5", SetOptions::default())
            .unwrap();
        assert!(
            editor
                .set(0, &"x.y".parse().unwrap(), "5", SetOptions::default())
                .is_err()
        );
        assert_eq!(editor.text(), "a: 5\nb: 2\n");
        let changed = editor.finish().unwrap();
        assert_eq!((changed.changes.len(), changed.proof.nodes()), (1, 5));
    }
}
