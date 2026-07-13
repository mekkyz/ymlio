//! `.env` and INI in the same tree as YAML, so paths, conditions and answers are the same.

use super::{BY_HAND, Entry, Form, Reading, Section, Settings, edit, slice_of};
use crate::change::{Action, Change, Edit, apply};
use crate::cut::Shown;
use crate::editor::Done;
use crate::expected::Checked;
use crate::find::Found;
use crate::lines::{line_start_of_text, next_line, slice, text_start};
use crate::parser::Json;
use crate::path::{Path, Step};
use crate::problem::{Advice, Note, Problem, Result};
use crate::proof::MISTAKE;
use crate::text::{BYTE_ORDER_MARK, Span, break_length};
use crate::tree::{Document, Kind, Node, NodeId, Nodes, Style, Syntax, Token, TokenKind, Tree};
use std::borrow::Cow;
use std::sync::OnceLock;

/// Reads a text as `.env` or as INI. Always returns a tree, a mistake is in [`Tree::problems`].
pub fn parse_settings(text: &str, settings: Settings) -> Tree<'_> {
    let mut nodes = Nodes::with_capacity(text.len() / 16);
    let root = nodes.add(node(Kind::Map, Style::Block, Span::new(0, text.len())));
    let (mut parts, mut problems) = (Vec::new(), Vec::new());
    let reading = settings.read(text).unwrap_or_else(|problem| {
        problems.push(problem);
        Reading {
            text,
            entries: Vec::new(),
            sections: Vec::new(),
            includes: Vec::new(),
            useless: Vec::new(),
        }
    });
    let mut maps: Vec<(&str, NodeId)> = Vec::new();
    let mut entries = reading.entries.iter().peekable();
    let mut add_entries = |nodes: &mut Nodes, parts: &mut Vec<_>, map: NodeId, end: usize| {
        while let Some(entry) = entries.next_if(|entry| (entry.span.start as usize) < end) {
            add_entry(nodes, parts, (settings, map), entry);
        }
    };
    let first = reading.sections.first().map_or(text.len() + 1, |section| section.start);
    add_entries(&mut nodes, &mut parts, root, first);
    for (number, section) in reading.sections.iter().enumerate() {
        parts.push((TokenKind::Plain, section.name_span));
        let known = maps.iter().find(|(name, _)| *name == section.name);
        let map = match known {
            Some((_, map)) => *map,
            None => {
                let key = nodes.add(node(Kind::Scalar, Style::Plain, section.name_span));
                let header = Span::new(section.start, section.end);
                let map = nodes.add(node(Kind::Map, Style::Block, header));
                append(&mut nodes, root, key);
                append(&mut nodes, root, map);
                maps.push((section.name, map));
                map
            }
        };
        let next = reading.sections.get(number + 1);
        add_entries(
            &mut nodes,
            &mut parts,
            map,
            next.map_or(text.len() + 1, |next| next.start),
        );
    }
    let tokens = if problems.is_empty() {
        tokens(text, settings, &parts)
    } else {
        tokens(text, settings, &[(TokenKind::Unread, Span::new(0, text.len()))])
    };
    Tree {
        text,
        tokens,
        nodes,
        documents: vec![Document {
            span: Span::new(0, text.len()),
            has_start_mark: false,
            has_end_mark: false,
            root: Some(root),
            tag_prefixes: Vec::new(),
        }],
        problems,
        remarks: Vec::new(),
        syntax: Syntax::Settings(settings),
        json: Json::Never,
        toml: None,
        lines: OnceLock::new(),
        anchors: OnceLock::new(),
        comments: OnceLock::new(),
        large_maps: OnceLock::new(),
        large_lists: OnceLock::new(),
    }
}

fn add_entry(
    nodes: &mut Nodes,
    parts: &mut Vec<(TokenKind, Span)>,
    (settings, map): (Settings, NodeId),
    entry: &Entry,
) {
    let (value, style) = match (entry.value, entry.quote) {
        (Some(value), Some('"')) => (with_quotes(entry, value), Style::Double),
        (Some(value), Some(_)) => (with_quotes(entry, value), Style::Single),
        (Some(value), None) => (value, Style::Plain),
        // such as skip-networking in my.cnf
        (None, _) if !settings.is_env() => (
            Span::new(entry.key_span.end as usize, entry.key_span.end as usize),
            Style::Empty,
        ),
        // docker run takes the value from outside
        (None, _) => return,
    };
    let key = nodes.add(node(Kind::Scalar, Style::Plain, entry.key_span));
    let id = nodes.add(node(Kind::Scalar, style, value));
    append(nodes, map, key);
    append(nodes, map, id);
    let kind = match style {
        Style::Double => TokenKind::Double,
        Style::Single => TokenKind::Single,
        _ => TokenKind::Plain,
    };
    parts.extend([(TokenKind::Plain, entry.key_span), (kind, value)]);
}

impl Tree<'_> {
    /// How the text was read if it is `.env` or INI.
    pub fn settings(&self) -> Option<Settings> {
        match self.syntax {
            Syntax::Settings(settings) => Some(settings),
            _ => None,
        }
    }

    /// True if the text was read as `.env` or INI, where every value is a text.
    pub fn is_settings(&self) -> bool {
        self.settings().is_some()
    }

    /// True if no value of this file is shown, unless somebody asks for one.
    pub fn hides_values(&self) -> bool {
        self.settings().is_some_and(Settings::has_passwords)
    }

    /// The same text for two values that the usual programs read in the same way, `None` if it is the value.
    pub fn one_spelling_in_settings(&self, id: NodeId) -> Option<String> {
        Some(meaning(self, id)).filter(|meaning| *meaning != self.value(id))
    }

    /// A note if programs read this value of a `.env` or INI file in different ways.
    pub fn doubt(&self, id: NodeId) -> Option<Note> {
        if self.node(id).is_collection() {
            return None;
        }
        let (reading, settings) = (self.reading_of_settings()?, self.settings()?);
        let start = self.node(id).span.start;
        let entry = reading.entries.iter().find(|entry| is_at(entry, start))?;
        let value = entry.value.map_or("", |value| slice_of(self.text, value));
        let doubt = entry.doubt.or_else(|| settings.doubt_of(self.text, entry, value))?;
        Some(Note::new(doubt).at(reading.place(entry.span)))
    }

    /// The section, if a key above all sections has the same name.
    pub(crate) fn section_beside_key(&self, name: &str) -> Option<Found> {
        let root = self.first_root().filter(|_| self.is_settings())?;
        let named = |(key, _): &(NodeId, NodeId)| self.value(*key) == name;
        let (sections, keys): (Vec<_>, Vec<_>) = self
            .entries(root)
            .filter(named)
            .partition(|(_, value)| self.node(*value).is_collection());
        match (sections.as_slice(), keys.is_empty()) {
            ([(key, value)], false) => Some(Found {
                key: Some(*key),
                value: *value,
                alias: None,
            }),
            _ => None,
        }
    }

    /// `home = 1` and `[home]` are two things.
    pub(crate) fn key_and_section(&self, first: NodeId, second: NodeId) -> Option<Problem> {
        let name = self.value(first);
        self.section_beside_key(&name)
            .filter(|found| found.key == Some(second))?;
        let [key, section] = [first, second].map(|key| self.place(self.node(key).span.start));
        let message = format!(
            "{name} is a key on line {} and a section on line {}",
            key.line, section.line
        );
        Some(Problem::new("double-key", message, "name a key in the section").at(key))
    }

    /// The lines in which no program finds a name.
    pub(crate) fn useless_lines(&self) -> Vec<Span> {
        self.reading_of_settings()
            .map(|reading| reading.useless)
            .unwrap_or_default()
    }

    /// Names that are there twice, each with its line and what programs do then.
    pub(crate) fn repeated_names(&self) -> Vec<(Span, String)> {
        let Some((reading, settings)) = self.reading_of_settings().zip(self.settings()) else {
            return Vec::new();
        };
        let line = |span| reading.place(span).line;
        let mut found = Vec::new();
        // export A and a lone B set nothing
        let is_set = |entry: &&Entry| !settings.is_env() || entry.value.is_some();
        let entries: Vec<&Entry> = reading.entries.iter().filter(is_set).collect();
        for (number, entry) in entries.iter().enumerate() {
            let is_first = |other: &&&Entry| {
                let is_same = entry.key == other.key
                    || settings.form == Form::Python && settings.is_same_name(entry.key, other.key);
                other.section == entry.section && is_same && !entry.key.ends_with("[]")
            };
            let Some(first) = entries.iter().take(number).find(is_first) else {
                continue;
            };
            let what = match settings.form {
                Form::Env | Form::Npm => "programs take the last one",
                Form::Ini => "some programs take the last one, and others refuse the file",
                Form::Python => "the tools of Python refuse the file",
            };
            let message = format!(
                "{} is there already on line {}, and {what}.",
                entry.key,
                line(first.span)
            );
            found.push((entry.key_span, message));
        }
        for (number, section) in reading
            .sections
            .iter()
            .enumerate()
            .filter(|_| settings.form == Form::Python)
        {
            let first = reading
                .sections
                .iter()
                .take(number)
                .find(|other| other.name == section.name);
            if let Some(first) = first {
                let (name, line) = (section.name, line(first.name_span));
                let message = format!(
                    "The section {name} is there already on line {line}, and the tools of Python refuse the file."
                );
                found.push((section.name_span, message));
            }
        }
        found
    }

    /// The exact path for steps that can have a dot in a name, as in `tool:pytest.log.level`. `None` if they are right.
    pub(crate) fn path_in_settings(&self, steps: &[&Step]) -> Option<Path> {
        let settings = self.settings()?;
        let typed: Path = steps.iter().map(|step| (*step).clone()).collect();
        if steps.is_empty() || self.find(0, &typed).is_ok() {
            return None;
        }
        let keys: Vec<&str> = steps.iter().map(|step| step.as_key()).collect::<Option<_>>()?;
        let mut joined = vec![keys.join(".")];
        if steps.iter().any(|step| matches!(step, Step::Pointer(_))) {
            // //registry.npmjs.org/:_authToken looks like a JSON Pointer
            joined.insert(0, format!("/{}", keys.join("/")));
        }
        let path = |keys: &[&str]| keys.iter().map(|key| Step::Key((*key).to_string())).collect::<Path>();
        let reading = self.reading_of_settings()?;
        for name in &joined {
            if let Some(section) = reading.sections.iter().find(|section| section.name == name) {
                return Some(path(&[section.name]));
            }
            if let Some(entry) = reading.entries.iter().find(|entry| entry.is_named(name)) {
                let keys: Vec<&str> = entry.section.into_iter().chain([entry.key]).collect();
                return Some(path(&keys));
            }
        }
        let name = joined.first()?;
        let around = |section: &&Section| {
            name.strip_prefix(section.name)
                .is_some_and(|rest| rest.starts_with('.'))
        };
        let section = reading
            .sections
            .iter()
            .filter(around)
            .max_by_key(|section| section.name.len());
        match (section, keys.split_last()) {
            (Some(section), _) => Some(path(&[section.name, slice(name, section.name.len() + 1, name.len())])),
            (None, _) if settings.form == Form::Npm && joined.len() > 1 => Some(path(&[name])),
            (None, Some((last, around))) if around.len() > 1 && !settings.is_env() => {
                Some(path(&[&around.join("."), last]))
            }
            _ => None,
        }
    }

    fn reading_of_settings(&self) -> Option<Reading<'_>> {
        self.settings()?.read(self.text).ok()
    }
}

fn is_at(entry: &Entry, start: u32) -> bool {
    entry.span.start <= start && start <= entry.span.end
}

fn node(kind: Kind, style: Style, span: Span) -> Node {
    Node {
        kind,
        style,
        span,
        outer_start: span.start,
        anchor: None,
        tag: None,
        indent: 0,
        text_start: 0,
        has_action: false,
        is_bare: false,
        document: 0,
        parent: None,
        first: None,
        last: None,
        next: None,
    }
}

fn append(nodes: &mut Nodes, parent: NodeId, child: NodeId) {
    match nodes[parent].last {
        Some(last) => nodes[last].next = Some(child),
        None => nodes[parent].first = Some(child),
    }
    nodes[parent].last = Some(child);
    nodes[child].parent = Some(parent);
}

/// The known parts, and tokens for everything between them.
fn tokens(text: &str, settings: Settings, parts: &[(TokenKind, Span)]) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut at = 0;
    let mut add = |kind, end: usize| {
        if end > at {
            tokens.push(Token {
                kind,
                span: Span::new(at, end),
            });
            at = end;
        }
        end
    };
    let mut here = 0;
    if text.starts_with(BYTE_ORDER_MARK) {
        here = add(TokenKind::ByteOrderMark, BYTE_ORDER_MARK.len());
    }
    let end = [(TokenKind::Unread, Span::new(text.len(), text.len()))];
    for (kind, span) in parts.iter().chain(&end) {
        while here < span.start as usize {
            let rest = slice(text, here, span.start as usize);
            let line = rest.find(['\n', '\r']).unwrap_or(rest.len());
            let blanks = rest.len() - rest.trim_start_matches([' ', '\t']).len();
            let word = rest.find([' ', '\t', '\n', '\r', '=']).unwrap_or(rest.len());
            here = match rest.chars().next() {
                Some('#') => add(TokenKind::Comment, here + line),
                Some(';') if !settings.is_env() => add(TokenKind::Comment, here + line),
                Some('=') => add(TokenKind::Equals, here + 1),
                _ if blanks > 0 => add(TokenKind::Space, here + blanks),
                _ if line == 0 => add(TokenKind::Break, here + break_length(text.as_bytes(), here).max(1)),
                _ => add(TokenKind::Unread, here + word),
            };
        }
        here = add(*kind, (span.end as usize).max(here));
    }
    tokens
}

fn with_quotes(entry: &Entry, value: Span) -> Span {
    let around = usize::from(entry.quote.is_some());
    Span::new(value.start as usize - around, value.end as usize + around)
}

/// The text between the quotes, or all lines of a value for Python. Escapes stay, because programs read them in different
/// ways.
pub(crate) fn value(style: Style, raw: &str) -> Cow<'_, str> {
    match style {
        Style::Single | Style::Double => raw.get(1..raw.len().saturating_sub(1)).unwrap_or_default().into(),
        _ if raw.contains('\n') => {
            let lines = raw.lines().map(str::trim);
            let lines: Vec<&str> = lines.filter(|line| !line.starts_with(['#', ';'])).collect();
            lines.join("\n").into()
        }
        _ => raw.into(),
    }
}

/// Equal for two values that the usual programs read in the same way.
pub(crate) fn meaning(tree: &Tree, id: NodeId) -> String {
    let node = tree.node(id);
    let text = value(node.style, tree.raw(node.span));
    let mark = match node.style {
        Style::Double if text.contains(['\\', '$']) => "\"",
        Style::Plain if text.contains(['\\', '$', '#', '`']) => " ",
        Style::Empty => "\0",
        _ => "",
    };
    format!("{mark}{text}")
}

/// The answer for `get`, with a note if programs read this value in different ways.
pub(crate) fn show(tree: &Tree, path: &Path) -> Result<Shown> {
    let id = tree.find(0, path)?.value;
    let node = tree.node(id);
    if !node.is_collection() {
        return Ok(Shown {
            text: tree.raw(node.span).to_string(),
            single: Some(tree.value(id).into_owned()),
        });
    }
    let name = path.steps().last().and_then(Step::as_key);
    let (Some(name), Some(reading)) = (name, tree.reading_of_settings()) else {
        return Ok(Shown {
            text: tree.text().to_string(),
            single: None,
        });
    };
    let parts = parts_of(&reading, name).into_iter();
    let lines = parts.map(|(section, end)| slice(tree.text(), section.end, end));
    Ok(Shown {
        text: lines.collect(),
        single: None,
    })
}

/// Every part of a section with the end of its last key.
fn parts_of<'reading, 'text>(reading: &'reading Reading<'text>, name: &str) -> Vec<(&'reading Section<'text>, usize)> {
    let mut parts = Vec::new();
    for (number, section) in reading.sections.iter().enumerate() {
        let next = reading.sections.get(number + 1).map_or(usize::MAX, |next| next.start);
        let is_inside = |entry: &&Entry| (section.end..next).contains(&(entry.span.start as usize));
        let last = reading.entries.iter().rfind(is_inside);
        if section.name == name {
            parts.push((section, last.map_or(section.end, |entry| entry.span.end as usize)));
        }
    }
    parts
}

fn change(path: &Path, action: Action) -> Vec<Change> {
    vec![Change {
        document: 0,
        path: path.clone(),
        action,
    }]
}

fn check_path(settings: Settings, path: &Path) -> Result<()> {
    let count = path.steps().len();
    let (message, hint) = if settings.is_env() {
        (
            "a .env file has only names, and nothing is below a name",
            "write one name such as PORT",
        )
    } else {
        (
            "an INI file has only sections with keys in them",
            "write a path such as server.port",
        )
    };
    let is_right = count == 1 || count == 2 && !settings.is_env();
    if is_right {
        Ok(())
    } else {
        Err(Problem::new("wrong-path", message, hint))
    }
}

pub(crate) fn set(settings: Settings, text: &str, path: &Path, value: &str, creates: bool) -> Result<Done> {
    check_path(settings, path)?;
    let tree = parse_settings(text, settings).valid()?;
    let old = tree.find(0, path);
    if old.as_ref().is_ok_and(|old| tree.node(old.value).is_collection()) {
        let message = format!("{path} is a section, and a section has no value of its own");
        return Err(Problem::new("whole-section", message, "name a key in it"));
    }
    let (after, notes) = settings.set(text, path, value, creates)?;
    let action = if old.is_err() { Action::Add } else { Action::Replace };
    done(settings, after, change(path, action(value.to_string())), notes)
}

fn done(settings: Settings, text: String, changes: Vec<Change>, notes: Vec<Note>) -> Result<Done> {
    let tree = parse_settings(&text, settings).valid()?;
    let nodes = tree.first_root().map_or(0, |root| tree.below(root).count());
    let checked = Checked {
        nodes,
        comments: tree.all_comments().len(),
    };
    Ok(Done {
        checked,
        changes,
        notes,
        text,
    })
}

/// What a path leads to.
enum Target<'text> {
    Section(&'text str),
    /// The start of its value.
    Entry(u32),
}

fn target<'text>(tree: &Tree<'text>, path: &Path) -> Result<Target<'text>> {
    let found = tree.find(0, path)?;
    let name = found.key.map(|key| tree.raw(tree.node(key).span));
    match (tree.node(found.value).kind, name) {
        (Kind::Map, Some(name)) => Ok(Target::Section(name)),
        (Kind::Map, None) => Err(Problem::new(
            "whole-document",
            "the whole file cannot be changed here",
            "",
        )),
        _ => Ok(Target::Entry(tree.node(found.value).span.start)),
    }
}

pub(crate) fn delete(settings: Settings, text: &str, path: &Path) -> Result<Done> {
    check_path(settings, path)?;
    let tree = parse_settings(text, settings).valid()?;
    match target(&tree, path)? {
        Target::Section(name) => delete_section(settings, text, path, name),
        Target::Entry(start) => delete_at(settings, text, |entry| is_at(entry, start)),
    }
}

/// The key on a line, also if it is there twice.
pub(crate) fn delete_on_line(settings: Settings, text: &str, line: usize) -> Result<Done> {
    let reading = settings.read(text)?;
    if let Some(section) = section_on_line(&reading, line) {
        let path = Path::from_iter([Step::Key(section.name.to_string())]);
        return delete_section(settings, text, &path, section.name);
    }
    let span = on_line(&reading, line)?.span;
    delete_at(settings, text, |entry| entry.span == span)
}

fn on_line<'reading, 'text>(reading: &'reading Reading<'text>, line: usize) -> Result<&'reading Entry<'text>> {
    let is_here = |entry: &&Entry| {
        let first = reading.place(entry.span).line;
        let count = slice_of(reading.text, entry.span).lines().count().max(1);
        (first..first + count).contains(&line)
    };
    let entry = reading.entries.iter().find(is_here);
    entry.ok_or_else(|| Problem::new("no-such-line", format!("there is no name on line {line}"), ""))
}

fn section_on_line<'reading, 'text>(
    reading: &'reading Reading<'text>,
    line: usize,
) -> Option<&'reading Section<'text>> {
    let is_here = |section: &&Section| reading.place(section.name_span).line == line;
    reading.sections.iter().find(is_here)
}

fn path_of(entry: &Entry) -> Path {
    let keys = entry.section.into_iter().chain([entry.key]);
    keys.map(|key| Step::Key(key.to_string())).collect()
}

/// Stops if some programs find the end of an entry at another place.
fn check_end(settings: Settings, reading: &Reading, at: usize, has_lines: bool) -> Result<()> {
    let ends_open = |entry: &Entry| slice_of(reading.text, entry.span).trim_end().ends_with('\\');
    let Some(entry) = reading.entries.get(at).filter(|_| settings.form == Form::Ini) else {
        return Ok(());
    };
    let before = at.checked_sub(1).and_then(|before| reading.entries.get(before));
    let is_open = before.is_some_and(|before| before.span.end == entry.span.start && ends_open(before));
    let is_long = has_lines && (ends_open(entry) || slice_of(reading.text, entry.span).lines().count() > 1);
    if !is_open && !is_long {
        return Ok(());
    }
    let message = format!(
        "{} cannot be changed safely: programs do not agree where it ends",
        path_of(entry)
    );
    Err(Problem::new("unsure-value", message, BY_HAND).at(reading.place(entry.span)))
}

fn delete_at(settings: Settings, text: &str, is_meant: impl Fn(&Entry) -> bool) -> Result<Done> {
    let reading = settings.read(text)?;
    let mut entries = reading.entries.iter().enumerate();
    let Some((at, entry)) = entries.find(|(_, entry)| is_meant(entry)) else {
        return Err(Problem::new("no-such-key", "there is no such name", ""));
    };
    check_end(settings, &reading, at, true)?;
    let next = reading.entries.get(at + 1);
    let is_followed = next.is_some_and(|next| next.span.start == entry.span.end);
    let mut notes = Vec::new();
    let start = match comments_above(settings, text, entry.span.start as usize) {
        Some(_) if is_followed => {
            let message = "the comment above stays, because it can be about the lines below it too";
            notes.push(Note::new(message));
            entry.span.start as usize
        }
        Some(start) => start,
        None => entry.span.start as usize,
    };
    let span = without_double_gap(text, Span::new(start, entry.span.end as usize));
    let after = apply(text, &[edit(span, String::new())])?;
    let expected = all_lines(&reading, |number, _| number != at);
    check_rest(settings, &after, &expected)?;
    notes.extend(users(
        settings,
        &reading,
        entry.key,
        at,
        "is gone, but this value uses it",
    ));
    done(settings, after, change(&path_of(entry), Action::Delete), notes)
}

/// The header with all keys below it, in every part of the file.
fn delete_section(settings: Settings, text: &str, path: &Path, name: &str) -> Result<Done> {
    let reading = settings.read(text)?;
    let parts = parts_of(&reading, name);
    let is_inside = |include: &&Span| {
        let mut parts = parts.iter();
        parts.any(|(section, end)| (section.start..*end).contains(&(include.start as usize)))
    };
    if let Some(include) = reading.includes.iter().find(is_inside) {
        let message =
            format!("the section {name} has an !include between its keys, and it can be about more than them");
        return Err(Problem::new("unsure-value", message, BY_HAND).at(reading.place(*include)));
    }
    let edits = parts.into_iter().map(|(section, end)| {
        let start = comments_above(settings, text, section.start).unwrap_or(section.start);
        edit(
            without_double_gap(text, Span::new(start, end_with_comments(settings, text, end))),
            String::new(),
        )
    });
    let after = apply(text, &edits.collect::<Vec<Edit>>())?;
    let expected = all_lines(&reading, |_, entry| entry.section != Some(name));
    check_rest(settings, &after, &expected)?;
    done(settings, after, change(path, Action::Delete), Vec::new())
}

/// The section, the key and the line of the entries.
type Lines = Vec<(Option<String>, String)>;

fn all_lines(reading: &Reading, is_wanted: impl Fn(usize, &Entry) -> bool) -> Lines {
    let entries = reading.entries.iter().enumerate();
    let entries = entries.filter(|(number, entry)| is_wanted(*number, entry));
    let line = |(_, entry): (usize, &Entry)| {
        let line = slice_of(reading.text, entry.span).trim_end().to_string();
        (entry.section.map(str::to_string), line)
    };
    let includes = reading.includes.iter();
    let includes = includes.map(|include| (None, slice_of(reading.text, *include).to_string()));
    entries.map(line).chain(includes).collect()
}

fn check_rest(settings: Settings, after: &str, expected: &Lines) -> Result<()> {
    if all_lines(&settings.read(after)?, |_, _| true) == *expected {
        return Ok(());
    }
    let message = "something outside of the change would be different";
    Err(Problem::new("other-data", message, MISTAKE))
}

/// Two groups keep one blank line between them, and the file does not end with blank lines.
fn without_double_gap(text: &str, span: Span) -> Span {
    let (start, end) = (span.start as usize, span.end as usize);
    let above = slice(text, 0, start);
    let has_gap_above = start == text_start(text) || above.ends_with("\n\n") || above.ends_with("\r\n\r\n");
    let below = next_line(text, end);
    if has_gap_above && below > end && slice(text, end, below).trim().is_empty() {
        return Span::new(start, below);
    }
    if has_gap_above && end == text.len() && start > text_start(text) {
        let kept = above.trim_end_matches(['\n', '\r']).len();
        return Span::new(next_line(text, kept), end);
    }
    span
}

fn is_comment(settings: Settings, line: &str) -> bool {
    line.starts_with('#') || line.starts_with(';') && !settings.is_env()
}

/// Takes the comments directly below a section, but not the ones of the next header.
fn end_with_comments(settings: Settings, text: &str, end: usize) -> usize {
    let mut last = end;
    while last < text.len() {
        let next = next_line(text, last);
        let line = slice(text, last, next).trim();
        if line.is_empty() {
            return last;
        }
        if !is_comment(settings, line) {
            return end;
        }
        last = next;
    }
    last
}

/// The start of the comments directly above a line. The ones at the start of the file belong to the file.
fn comments_above(settings: Settings, text: &str, start: usize) -> Option<usize> {
    let mut first = start;
    while first > text_start(text) {
        let above = slice(text, 0, first);
        let above = above.strip_suffix('\n').unwrap_or(above);
        let above = above.strip_suffix('\r').unwrap_or(above).len();
        let line = line_start_of_text(text, above);
        if line >= first || !is_comment(settings, slice(text, line, above).trim_start()) {
            break;
        }
        first = line;
    }
    (first < start && first > text_start(text)).then_some(first)
}

/// Other values with `$NAME`, `${NAME}` or `%(NAME)s` in them.
fn users(settings: Settings, reading: &Reading, name: &str, own: usize, what: &str) -> Vec<Note> {
    let for_python = format!("%({name})s");
    let is_used = |value: &str| {
        !settings.is_env() && value.contains(&for_python)
            || value.match_indices(name).any(|(at, _)| {
                let is_start = slice(value, 0, at).ends_with(['$', '{']) && slice(value, 0, at).contains('$');
                let next = slice(value, at + name.len(), value.len()).chars().next();
                is_start && !next.is_some_and(|next| next.is_alphanumeric() || next == '_')
            })
    };
    let owner = reading.entries.get(own).map(|entry| entry.section);
    let entries = reading.entries.iter().enumerate();
    let using = entries.filter(|(number, entry)| {
        let value = entry.value.map_or("", |value| slice_of(reading.text, value));
        // DEFAULT is for all sections
        let is_near = owner.is_none_or(|owner| entry.section == owner || owner == Some("DEFAULT"));
        *number != own && is_near && entry.quote != Some('\'') && is_used(value)
    });
    let note = |(_, entry): (usize, &Entry)| {
        let note = Note::new(format!("{name} {what}")).at(reading.place(entry.span));
        note.advise(Advice::ChangeOthers)
    };
    using.map(note).collect()
}

pub(crate) fn rename(settings: Settings, text: &str, paths: &[(usize, Path)], name: &str) -> Result<Done> {
    let tree = parse_settings(text, settings).valid()?;
    let [(_, path)] = paths else {
        return rename_all(settings, text, paths, name);
    };
    check_path(settings, path)?;
    match target(&tree, path)? {
        Target::Section(old) => rename_section(settings, text, path, (old, name)),
        Target::Entry(start) => rename_at(settings, text, name, |entry| is_at(entry, start)),
    }
}

/// The same key in several sections. The lines stay where they are, so one after the other works.
fn rename_all(settings: Settings, text: &str, paths: &[(usize, Path)], name: &str) -> Result<Done> {
    let (mut text, mut changes, mut notes) = (text.to_string(), Vec::new(), Vec::new());
    for path in paths {
        let done = rename(settings, &text, std::slice::from_ref(path), name)?;
        text = done.text;
        changes.extend(done.changes);
        notes.extend(done.notes);
    }
    done(settings, text, changes, notes)
}

/// The key on a line, also if it is there twice.
pub(crate) fn rename_on_line(settings: Settings, text: &str, line: usize, name: &str) -> Result<Done> {
    let reading = settings.read(text)?;
    if let Some(section) = section_on_line(&reading, line) {
        let path = Path::from_iter([Step::Key(section.name.to_string())]);
        return rename_section(settings, text, &path, (section.name, name));
    }
    let span = on_line(&reading, line)?.span;
    rename_at(settings, text, name, |entry| entry.span == span)
}

fn rename_section(settings: Settings, text: &str, path: &Path, (old, name): (&str, &str)) -> Result<Done> {
    let reading = settings.read(text)?;
    let stop = |reason: String| {
        Problem::new(
            "wrong-key",
            format!("the section {old} cannot be renamed: {reason}"),
            "",
        )
    };
    let is_wrong = |letter: char| letter.is_control() || matches!(letter, '[' | ']' | '#' | ';');
    if name.is_empty() || name.trim() != name || name.contains(is_wrong) {
        return Err(stop("this is no name for a section".into()));
    }
    if let Some(other) = reading
        .sections
        .iter()
        .find(|section| section.name == name && name != old)
    {
        let line = reading.place(other.name_span).line;
        return Err(stop(format!("{name} is there already, on line {line}")));
    }
    let edits = reading.sections.iter().filter(|section| section.name == old);
    let edits: Vec<Edit> = edits.map(|section| edit(section.name_span, name.to_string())).collect();
    let after = apply(text, &edits)?;
    let mut expected = all_lines(&reading, |_, _| true);
    let sections = expected.iter_mut().filter_map(|(section, _)| section.as_mut());
    sections
        .filter(|section| *section == old)
        .for_each(|section| *section = name.to_string());
    check_rest(settings, &after, &expected)?;
    done(
        settings,
        after,
        change(path, Action::Rename(name.to_string())),
        Vec::new(),
    )
}

fn rename_at(settings: Settings, text: &str, name: &str, is_meant: impl Fn(&Entry) -> bool) -> Result<Done> {
    let reading = settings.read(text)?;
    let mut entries = reading.entries.iter().enumerate();
    let Some((at, entry)) = entries.find(|(_, entry)| is_meant(entry)) else {
        return Err(Problem::new("no-such-key", "there is no such name", ""));
    };
    check_end(settings, &reading, at, false)?;
    let old = entry.key;
    let stop = |reason: String| {
        let message = format!("{old} cannot be renamed: {reason}");
        Problem::new("wrong-key", message, "").at(reading.place(entry.span))
    };
    if !settings.is_usual_name(name) {
        let others = if settings.is_env() { " and _" } else { ", _, - and ." };
        let reason = format!("a name that every program can read has only letters, digits{others}");
        return Err(stop(reason));
    }
    let mut others = reading.entries.iter().enumerate();
    let is_there = |(number, other): &(usize, &Entry)| {
        *number != at && other.section == entry.section && settings.is_same_name(other.key, name)
    };
    if let Some((_, other)) = others.find(is_there) {
        let line = reading.place(other.span).line;
        return Err(stop(format!("{} is there already, on line {line}", other.key)));
    }
    let after = apply(text, &[edit(entry.key_span, name.to_string())])?;
    let of = |reading: &Reading| -> Vec<(Option<String>, String, Option<String>)> {
        let value = |entry: &Entry| entry.value.map(|value| slice_of(reading.text, value).to_string());
        let entries = reading.entries.iter();
        let whole = entries.map(|entry| (entry.section.map(str::to_string), entry.key.to_string(), value(entry)));
        whole.collect()
    };
    let mut expected = of(&reading);
    if let Some((_, key, _)) = expected.get_mut(at) {
        *key = name.to_string();
    }
    if of(&settings.read(&after)?) != expected {
        let message = "something outside of the change would be different";
        return Err(Problem::new("other-data", message, MISTAKE));
    }
    let what = format!("is {name} now, but this value still uses the old name");
    let notes = users(settings, &reading, old, at, &what);
    done(
        settings,
        after,
        change(&path_of(entry), Action::Rename(name.to_string())),
        notes,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{Editor, SetOptions};
    use crate::lint::lint_settings;
    use crate::settings::Settings;

    fn env() -> Settings {
        Settings::of_name(".env").unwrap()
    }

    fn change(text: &str, change: impl FnOnce(&mut Editor) -> Result<()>) -> String {
        let tree = parse_settings(text, env()).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        match change(&mut editor) {
            Err(problem) => problem.to_string(),
            Ok(()) => {
                let changed = editor.finish().unwrap();
                let notes = changed.notes.iter().map(|note| format!("({note})"));
                changed.text + &notes.collect::<String>()
            }
        }
    }

    fn delete(text: &str, name: &str) -> String {
        change(text, |editor| editor.delete(0, &name.parse().unwrap()).map(drop))
    }

    #[test]
    fn every_byte_belongs_to_one_token_and_every_comment_is_known() {
        for text in [
            "",
            "\u{FEFF}# a\r\n\r\nexport A=1 # b\r\nB = \"x # y\nz\" # c\n",
            "A\nB: 1\n= x\n  C='1'#d\nä ö\n\tD=`x` #e",
            "A=\"1",
        ] {
            let tree = parse_settings(text, env());
            let pieces: String = tree.tokens().iter().map(|token| tree.raw(token.span)).collect();
            assert_eq!(pieces, text);
        }
        let tree = parse_settings("# a\nA=1 # b\nB='#'#c\nC=x#y\n", env());
        let comments: Vec<_> = tree.comments().map(|comment| tree.raw(comment.span)).collect();
        assert_eq!(comments, ["# a", "# b", "#c"]);
        let root = tree.first_root().unwrap();
        let entries = tree
            .entries(root)
            .map(|(key, value)| format!("{}={}", tree.value(key), tree.value(value)));
        assert_eq!(entries.collect::<Vec<_>>(), ["A=1", "B=#", "C=x#y"]);
    }

    #[test]
    fn an_ini_file_has_sections() {
        let text = "\u{FEFF}; a\na=1 ; b\r\n[s]\nB: \"x\"\nc\n  [t] # d\n\nl =\n  1\n  # e\n  2\n[s]\nd = 4\n[u]\n";
        let settings = |name: &str| Settings::of_name(name).unwrap();
        for name in ["a.ini", "setup.cfg", ".npmrc"] {
            let tree = parse_settings(text, settings(name));
            let pieces: String = tree.tokens().iter().map(|token| tree.raw(token.span)).collect();
            assert_eq!(pieces, text, "{name}");
        }
        let tree = parse_settings(text, settings("a.ini"));
        let get = |path: &str| {
            tree.find(0, &path.parse().unwrap())
                .map(|found| tree.value(found.value))
        };
        for (path, expected) in [("a", "1"), ("s.B", "x"), ("s.d", "4"), ("t.l", "\n1\n2")] {
            assert_eq!(get(path).unwrap(), expected, "{path}");
        }
        assert!(get("u").is_ok());
    }

    #[test]
    fn a_section_goes_with_its_comments() {
        let ini = Settings::of_name("a.ini").unwrap();
        let change = |text: &str, to: Option<&str>| {
            let paths = [(0, "s".parse().unwrap())];
            let done = match to {
                Some(name) => rename(ini, text, &paths, name),
                None => super::delete(ini, text, &paths[0].1),
            };
            done.map_or_else(|problem| problem.to_string(), |done| done.text)
        };
        for (text, expected) in [
            ("[s]\na = 1\n", ""),
            ("a = 1\n[s]\nb = 1", "a = 1\n"),
            (
                "[r]\na = 1\n\n; about s\n[s]\nb = 1\n\n; about t\n[t]\n",
                "[r]\na = 1\n\n; about t\n[t]\n",
            ),
            ("[s]\na = 1\n[t]\nb = 1\n[s]\nc = 1\n", "[t]\nb = 1\n"),
            ("[t]\r\nb = 1\r\n\r\n[s]\r\na = 1\r\n", "[t]\r\nb = 1\r\n"),
        ] {
            assert_eq!(change(text, None), expected, "{text:?}");
        }
        assert_eq!(change("[s] ; a\nb = s\n[ s ]\n", Some("t")), "[t] ; a\nb = s\n[ t ]\n");
        for (name, words) in [
            ("t", "t is there already, on line 2"),
            ("a]", "no name for a section"),
            ("", "no name"),
        ] {
            assert!(change("[s]\n[t]\n", Some(name)).contains(words), "{name}");
        }
    }

    #[test]
    fn names_can_have_dots() {
        let text = "[s.t]\nlog.level = 1\n[tool:x]\na = 2\n";
        let tree = parse_settings(text, Settings::of_name("a.ini").unwrap());
        let exact = |typed: &str| {
            let path: Path = typed.parse().unwrap();
            let steps: Vec<&Step> = path.steps().iter().collect();
            tree.path_in_settings(&steps).map(|path| path.to_string())
        };
        assert_eq!(exact("s.t.log.level").as_deref(), Some("\"s.t\".\"log.level\""));
        assert_eq!(exact("s.t").as_deref(), Some("\"s.t\""));
        assert_eq!(exact("s.t.new").as_deref(), Some("\"s.t\".new"));
        for typed in ["tool:x.a", "x.y"] {
            assert_eq!(exact(typed), None, "{typed}");
        }
    }

    #[test]
    fn delete_takes_only_what_belongs_to_the_name() {
        for (text, expected) in [
            ("A=1\nB=2\n", "B=2\n"),
            ("B=2\nA=1", "B=2\n"),
            ("# top\nA=1\n", "# top\n"),
            ("B=2\n\n# a\nA=1\n\nC=3\n", "B=2\n\nC=3\n"),
            ("B=2\r\n\r\n# a\r\nA=1\r\n\r\nC=3\r\n", "B=2\r\n\r\nC=3\r\n"),
            ("B=2\n# a\nA='1\n2'\n# c\nC=3\n", "B=2\n# c\nC=3\n"),
            (
                "B=2\n\n# all\nA=1\nC=3\n",
                "B=2\n\n# all\nC=3\n(the comment above stays, because it can be about the lines below it too)",
            ),
            (
                "A=1\nB=\"${A}/x\"\nC='$A'\nD=$AB\n",
                "B=\"${A}/x\"\nC='$A'\nD=$AB\n(line 2, column 1: A is gone, but this value uses it)",
            ),
        ] {
            assert_eq!(delete(text, "A"), expected, "{text:?}");
        }
    }

    #[test]
    fn a_new_name_is_one_that_every_program_reads() {
        let rename = |text: &str, name: &str| {
            let places = [(0, "A".parse().unwrap())];
            change(text, |editor| {
                editor.rename(&places, name).map(drop).map_err(|(_, problem)| problem)
            })
        };
        assert_eq!(rename("export A = 1 # A\nAB=A\n", "B"), "export B = 1 # A\nAB=A\n");
        for name in ["", "1A", "A-B", "A.B", "A B", "Ä"] {
            assert!(rename("A=1\n", name).contains("only letters, digits and _"), "{name}");
        }
        assert!(rename("A=1\nB=2\n", "B").contains("on line 2"));
    }

    #[test]
    fn a_new_name_goes_to_the_end_as_the_others_are_written() {
        let set = |text: &str| {
            change(text, |editor| {
                editor
                    .set(0, &"NEW".parse().unwrap(), "1", SetOptions::default())
                    .map(drop)
            })
        };
        for (text, expected) in [
            ("", "NEW=1\n"),
            ("# a\n", "# a\nNEW=1\n"),
            ("export A = 1", "export A = 1\nexport NEW=1\n"),
            ("export port=1\r\n", "export port=1\r\nexport NEW=1\r\n"),
        ] {
            assert_eq!(set(text), format!("{expected}(NEW is a new key)"), "{text:?}");
        }
    }

    #[test]
    fn lint_names_no_value() {
        let findings = |text: &str| -> Vec<String> {
            let report = lint_settings(text.as_bytes(), env(), &[]).unwrap();
            let show = |finding: &crate::lint::Finding| format!("{}:{}", finding.place.line, finding.rule);
            report.findings.iter().map(show).collect()
        };
        assert_eq!(findings("A=1\nexport A\nB\nB: 2\nC D=1\n  # x\n"), Vec::<String>::new());
        assert_eq!(findings("A=1\nmy secret\nA=2\n"), ["2:syntax", "3:duplicate-key"]);
        assert_eq!(findings("A=1\nA='secret\n"), ["2:syntax"]);
        assert_eq!(
            findings("A=1\nA=2 # ymlio: ignore duplicate-key\n"),
            Vec::<String>::new()
        );
        let hash = |text: &str| {
            lint_settings(text.as_bytes(), env(), &[]).unwrap().findings[0]
                .line_hash
                .clone()
        };
        assert_eq!(hash("A=1\nA=secret\n"), hash("A=1\nA=other\n"));
    }
}
