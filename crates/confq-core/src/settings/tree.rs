//! `.env` and INI in the same tree as YAML, so paths, conditions and answers are the same.

use super::{Entry, Form, Reading, Section, Settings, git, slice_of};
use crate::cut::Shown;
use crate::find::Found;
use crate::lines::slice;
use crate::parser::Json;
use crate::path::{Path, Step};
use crate::problem::{Note, Problem, Result};
use crate::text::{BYTE_ORDER_MARK, Lines, Span, break_length};
use crate::tree::{Document, Kind, Node, NodeId, Nodes, Style, Syntax, Token, TokenKind, Tree};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Reads a text as `.env` or as INI. Always returns a tree, a mistake is in [`Tree::problems`].
pub fn parse_settings(text: &str, settings: Settings) -> Tree<'_> {
    let mut problems = Vec::new();
    let reading = settings.read(text).unwrap_or_else(|problem| {
        problems.push(problem);
        Reading::new(text, false)
    });
    let mut nodes = Nodes::with_capacity(text.len() / 16);
    let root = nodes.add(node(Kind::Map, Style::Block, Span::new(0, text.len())));
    let mut parts = add_nodes(&mut nodes, root, settings, &reading);
    if !problems.is_empty() {
        parts = vec![(TokenKind::Unread, Span::new(0, text.len()))];
    }
    Tree {
        text,
        tokens: tokens(text, settings, &parts),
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
        first_line_end: OnceLock::new(),
        is_quiet: false,
    }
}

type Part = (TokenKind, Span);

/// A map for each section, and a list for a key that makes one. Returns the parts of the text with a meaning.
fn add_nodes(nodes: &mut Nodes, root: NodeId, settings: Settings, reading: &Reading) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut maps: HashMap<Vec<String>, NodeId> = HashMap::new();
    let mut lists: HashMap<(Vec<String>, String), NodeId> = HashMap::new();
    let mut counts: HashMap<(Vec<String>, String), usize> = HashMap::new();
    let name_of = |entry: &Entry| (settings.id_of_section(entry.section), settings.id_of_key(entry.key));
    for entry in &reading.entries {
        *counts.entry(name_of(entry)).or_default() += 1;
    }
    let mut sections = reading.sections.iter().peekable();
    let mut map = root;
    for entry in reading.entries.iter().map(Some).chain([None]) {
        let start = entry.map_or(u32::MAX, |entry| entry.span.start) as usize;
        while let Some(section) = sections.next_if(|section| section.start <= start) {
            let id = settings.id_of_section(Some(section.name));
            map = root;
            for (depth, (name, _)) in settings.names_of(section.name).into_iter().enumerate() {
                let from = section.name_span.start as usize;
                let name = Span::new(from + name.start, from + name.end);
                let style = match depth {
                    0 => Style::Plain,
                    _ if slice_of(reading.text, name).starts_with('"') => Style::Single,
                    _ => Style::Literal,
                };
                parts.push((TokenKind::Plain, name));
                let owner = map;
                map = *maps
                    .entry(id.iter().take(depth + 1).cloned().collect())
                    .or_insert_with(|| {
                        let key = nodes.add(node(Kind::Scalar, style, name));
                        let map = nodes.add(node(Kind::Map, Style::Block, Span::new(section.start, section.end)));
                        append(nodes, owner, key);
                        append(nodes, owner, map);
                        map
                    });
            }
        }
        let Some(entry) = entry else { break };
        let Some((value, style)) = value_of(settings, reading.text, entry) else {
            continue;
        };
        parts.push((TokenKind::Plain, entry.key_span));
        let name = name_of(entry);
        let list = lists.get(&name).copied();
        let owner = list.unwrap_or_else(|| {
            let key = nodes.add(node(Kind::Scalar, Style::Plain, entry.key_span));
            append(nodes, map, key);
            if !settings.makes_list(entry.key, counts.get(&name).copied().unwrap_or(1)) {
                return map;
            }
            let list = nodes.add(node(Kind::List, Style::Block, value));
            append(nodes, map, list);
            lists.insert(name, list);
            list
        });
        let id = nodes.add(node(Kind::Scalar, style, value));
        append(nodes, owner, id);
        let kind = match style {
            Style::Double => TokenKind::Double,
            Style::Single => TokenKind::Single,
            _ => TokenKind::Plain,
        };
        parts.push((kind, value));
    }
    parts
}

fn value_of(settings: Settings, text: &str, entry: &Entry) -> Option<(Span, Style)> {
    match (entry.value, entry.quote) {
        (Some(value), Some('"')) => Some((with_quotes(entry, value), Style::Double)),
        (Some(value), Some(_)) => Some((with_quotes(entry, value), Style::Single)),
        (Some(value), None) if settings.form == Form::Git => {
            let is_plain = !slice_of(text, value).contains(['"', '\\']);
            Some((value, if is_plain { Style::Plain } else { Style::Double }))
        }
        (Some(value), None) => Some((value, Style::Plain)),
        // such as skip-networking in my.cnf
        (None, _) if !settings.is_env() => {
            let end = entry.key_span.end as usize;
            Some((Span::new(end, end), Style::Empty))
        }
        // docker run takes the value from outside
        (None, _) => None,
    }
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
        self.is_quiet || self.settings().is_some_and(Settings::has_passwords)
    }

    /// For a file with passwords that is written as YAML.
    pub fn quiet(self) -> Self {
        Tree { is_quiet: true, ..self }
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

    /// Where the keys of a `.env` file start that are only there because a quote is missing. The wanted name can be a hidden one, which
    /// has a problem of its own.
    pub(crate) fn wrong_names(&self, wanted: &str) -> Result<Vec<u32>> {
        let Some(reading) = self.reading_of_settings() else {
            return Ok(Vec::new());
        };
        reading.check_new_name(wanted)?;
        let Some(second) = &reading.second else {
            return Ok(Vec::new());
        };
        let wrong = reading.entries.iter().filter(|entry| !second.has_name_of(entry));
        Ok(wrong.map(|entry| entry.key_span.start).collect())
    }

    /// The section, if a key beside it has the same name.
    pub(crate) fn section_beside_key(&self, map: NodeId, name: &str) -> Option<Found> {
        self.key_and_section_of(map, name).map(|(_, section)| section)
    }

    /// The key, if a section beside it has the same name.
    pub(crate) fn key_beside_section(&self, map: NodeId, name: &str) -> Option<Found> {
        self.key_and_section_of(map, name).map(|(key, _)| key)
    }

    fn key_and_section_of(&self, map: NodeId, name: &str) -> Option<(Found, Found)> {
        self.settings()?;
        let named = self.entries(map).filter(|(key, _)| self.value(*key) == name);
        let found = named.map(|(key, value)| Found {
            key: Some(key),
            value,
            alias: None,
        });
        let is_section = |found: &Found| self.node(found.value).kind == Kind::Map;
        let (sections, keys): (Vec<_>, Vec<_>) = found.partition(is_section);
        match (keys.as_slice(), sections.as_slice()) {
            ([key], [section]) => Some((*key, *section)),
            _ => None,
        }
    }

    /// `home = 1` and `[home]` are two things.
    pub(crate) fn key_and_section(&self, first: NodeId, second: NodeId) -> Option<Problem> {
        let name = self.value(first);
        self.section_beside_key(self.parent(first)?, &name)
            .filter(|found| found.key == Some(second))?;
        let [key, section] = [first, second].map(|key| self.place(self.node(key).span.start));
        let message = format!(
            "{name} is a key on line {} and a section on line {}",
            key.line, section.line
        );
        Some(Problem::new("double-key", message, "name a key in the section").at(key))
    }

    /// The same text with a list for each name that is there more than once, to compare it with another one.
    pub fn with_all_lists(self) -> Self {
        match self.settings() {
            Some(settings) => parse_settings(self.text, settings.with_all_lists()),
            None => self,
        }
    }

    /// The lines in which no program finds a name, also not if a missing quote stood there.
    pub(crate) fn useless_lines(&self) -> Vec<Span> {
        let Some(mut reading) = self.reading_of_settings() else {
            return Vec::new();
        };
        if let Some(second) = &reading.second {
            let find = |line: &Span| second.useless.binary_search_by_key(&line.start, |other| other.start);
            reading.useless.retain(|line| find(line).is_ok());
        }
        reading.useless
    }

    /// Quotes that are probably closed by the wrong one, each with a message and what helps.
    pub(crate) fn wrong_quotes(&self) -> Vec<(Span, String, &'static str)> {
        let Some(second) = self.reading_of_settings().and_then(|reading| reading.second) else {
            return Vec::new();
        };
        let lines = Lines::new(self.text);
        let found = second.open.iter().map(|open| {
            let line = lines.line(open.end.start as usize);
            let (message, fix) = if open.is_sure {
                let message =
                    format!("The quote that opens here is closed only on line {line}, probably by the wrong one.");
                (message, "Add the missing quote.")
            } else {
                let message = format!("It is not clear if the value in this quote really goes on to line {line}.");
                (message, "Check the quotes on both lines.")
            };
            (open.quote, message, fix)
        });
        found.collect()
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
                settings.id_of_section(other.section) == settings.id_of_section(entry.section)
                    && is_same
                    && !settings.makes_list(entry.key, 2)
            };
            let Some(first) = entries.iter().take(number).find(is_first) else {
                continue;
            };
            let what = match settings.form {
                Form::Env | Form::Npm | Form::Git => "programs take the last one",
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
        self.settings()?;
        let typed: Path = steps.iter().map(|step| (*step).clone()).collect();
        if steps.is_empty() || self.find(0, &typed).is_ok() {
            return None;
        }
        // the number of a line in a list
        if let Some((Step::Key(number) | Step::Pointer(number), list)) = steps.split_last()
            && let Ok(number) = number.parse()
        {
            let typed = || list.iter().map(|step| (*step).clone()).collect();
            let list = self.path_of_names(list).unwrap_or_else(typed);
            let is_list = |found: Found| self.node(found.value).kind == Kind::List;
            if self.find(0, &list).is_ok_and(is_list) {
                return Some(list.join(Step::Index(number)));
            }
        }
        let count = steps.iter().take_while(|step| step.as_key().is_some()).count();
        let (keys, rest) = steps.split_at_checked(count)?;
        let path = self.path_of_names(keys)?;
        let rest = rest.iter().map(|step| (*step).clone());
        Some(path.steps().iter().cloned().chain(rest).collect())
    }

    fn path_of_names(&self, steps: &[&Step]) -> Option<Path> {
        let (settings, reading) = (self.settings()?, self.reading_of_settings()?);
        let keys: Vec<&str> = steps.iter().filter_map(|step| step.as_key()).collect();
        if settings.form == Form::Git {
            return self.path_in_git(&keys);
        }
        let mut joined = vec![keys.join(".")];
        if steps.iter().any(|step| matches!(step, Step::Pointer(_))) {
            // //registry.npmjs.org/:_authToken looks like a JSON Pointer
            joined.insert(0, format!("/{}", keys.join("/")));
        }
        let path = |keys: &[&str]| keys.iter().map(|key| Step::Key((*key).to_string())).collect::<Path>();
        for name in &joined {
            if let Some(section) = reading.sections.iter().find(|section| section.name == name) {
                return Some(path(&[section.name]));
            }
            let mut named = reading.entries.iter().filter(|entry| entry.is_named(name));
            if let Some(entry) = named.next() {
                // a.b in [s] and b in [s.a]
                let is_other = |other: &Entry| (other.section, other.key) != (entry.section, entry.key);
                let keys: Vec<&str> = entry.section.into_iter().chain([entry.key]).collect();
                return (!named.any(is_other)).then(|| path(&keys));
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

    /// The first name is the section and the last one the key. What is between them is one name, also with dots in it.
    fn path_in_git(&self, keys: &[&str]) -> Option<Path> {
        let root = self.first_root()?;
        let (first, rest) = keys.split_first()?;
        let named = |map: Option<NodeId>, is_name: &dyn Fn(&str) -> bool| {
            let mut entries = self.entries(map?);
            entries
                .find(|(key, _)| is_name(&self.value(*key)))
                .map(|(key, value)| (self.value(key).into_owned(), value))
        };
        let (first, section) = named(Some(root), &|name| name.eq_ignore_ascii_case(first))
            .map_or_else(|| ((*first).to_string(), None), |(name, map)| (name, Some(map)));
        let is_map = |id: &NodeId| self.node(*id).kind == Kind::Map;
        let mut path = vec![first];
        let whole = rest.join(".");
        if let Some((part, _)) = named(section, &|name| name == whole).filter(|(_, map)| is_map(map)) {
            path.push(part);
        } else if let Some((key, parts)) = rest.split_last() {
            let part = parts.join(".");
            let map = if parts.is_empty() {
                section
            } else {
                path.push(part.clone());
                named(section, &|name| name == part).map(|(_, map)| map).filter(is_map)
            };
            let known = named(map, &|name| name.eq_ignore_ascii_case(key));
            path.push(known.map_or_else(|| (*key).to_string(), |(name, _)| name));
        }
        Some(path.into_iter().map(Step::Key).collect())
    }

    fn reading_of_settings(&self) -> Option<Reading<'_>> {
        self.settings()?.read(self.text).ok()
    }
}

pub(super) fn is_at(entry: &Entry, start: u32) -> bool {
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
pub(crate) fn value(settings: Option<Settings>, style: Style, raw: &str) -> Cow<'_, str> {
    if settings.is_some_and(|settings| settings.form == Form::Git) {
        return match style {
            Style::Double => git::value(raw).into(),
            Style::Single => git::name_in_quotes(raw).into(),
            Style::Literal => raw.to_ascii_lowercase().into(),
            _ => raw.into(),
        };
    }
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
    let text = tree.value(id);
    let is_git = tree.settings().is_some_and(|settings| settings.form == Form::Git);
    let mark = match node.style {
        Style::Double | Style::Plain if is_git => "",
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
            notes: Vec::new(),
        });
    }
    let whole = || Shown {
        text: tree.text().to_string(),
        single: None,
        notes: Vec::new(),
    };
    let (Some(settings), Some(reading)) = (tree.settings(), tree.reading_of_settings()) else {
        return Ok(whole());
    };
    if path.is_empty() {
        return Ok(whole());
    }
    let text = if node.kind == Kind::List {
        let starts: Vec<u32> = tree.children(id).map(|item| tree.node(item).span.start).collect();
        let is_item = |entry: &&Entry| starts.iter().any(|start| is_at(entry, *start));
        let items = reading.entries.iter().filter(is_item);
        items.map(|entry| slice_of(tree.text(), entry.span)).collect()
    } else {
        let is_whole = |section: &Section| settings.names_of(section.name).len() == path.steps().len();
        // the sections in a section are shown with their headers
        let start = |section: &Section| if is_whole(section) { section.end } else { section.start };
        let parts = parts_of(&reading, settings, path).into_iter();
        parts
            .map(|(section, end)| slice(tree.text(), start(section), end))
            .collect()
    };
    Ok(Shown { text, ..whole() })
}

/// Every part of a section with the end of its last key. For git, the sections in it too.
pub(super) fn parts_of<'reading, 'text>(
    reading: &'reading Reading<'text>,
    settings: Settings,
    path: &Path,
) -> Vec<(&'reading Section<'text>, usize)> {
    let wanted = settings.id_of(path.steps().iter().filter_map(Step::as_key));
    let mut parts = Vec::new();
    for (number, section) in reading.sections.iter().enumerate() {
        let next = reading.sections.get(number + 1).map_or(usize::MAX, |next| next.start);
        let is_inside = |entry: &&Entry| (section.end..next).contains(&(entry.span.start as usize));
        let last = reading.entries.iter().rfind(is_inside);
        if settings.id_of_section(Some(section.name)).starts_with(&wanted) {
            parts.push((section, last.map_or(section.end, |entry| entry.span.end as usize)));
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{Editor, SetOptions};
    use crate::language::Language;
    use crate::lint::{Format, lint_in, text_to_mark};
    use crate::settings::{self, Settings};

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
                Some(name) => settings::rename(ini, text, &paths, name),
                None => settings::delete(ini, text, &paths[0].1),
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
            let report = lint_in(text.as_bytes(), Language::Settings(env()), &[]).unwrap();
            let show = |finding: &crate::lint::Finding| format!("{}:{}", finding.place.line, finding.rule);
            report.findings.iter().map(show).collect()
        };
        assert_eq!(findings("A=1\nexport A\nB\nB: 2\nC D=1\n  # x\n"), Vec::<String>::new());
        assert_eq!(findings("A=1\nmy secret\nA=2\n"), ["2:syntax", "3:duplicate-key"]);
        assert_eq!(findings("A=1\nA='secret\n"), ["2:syntax"]);
        // the quote is closed by the one of another value
        assert_eq!(findings("A=1\nB=\"secret\nC=2\nD=\"y\"\n"), ["2:syntax"]);
        assert_eq!(findings("B='secret\nD='y'\n"), ["1:syntax"]);
        for right in [
            "A=\"one\nB=2\ntwo\" # c\n",
            "A=\"-----BEGIN\nabc=\n-----END\"\n",
            "A=\"abc\nZm9v=\"\n",
            "A=\"one\nB=2\"#c\n",
            "A=\"x\" y\n",
        ] {
            assert_eq!(findings(right), Vec::<String>::new(), "{right}");
        }
        assert_eq!(
            findings("A=1\nA=2 # confq: ignore duplicate-key\n"),
            Vec::<String>::new()
        );
        let hash = |text: &str| {
            let env = Language::Settings(env());
            let mut findings = lint_in(text.as_bytes(), env, &[]).unwrap().findings;
            Format::Sarif.mark_lines(&text_to_mark(text, env), &mut findings);
            Format::GitLab.mark_lines(&text_to_mark(text, env), &mut findings);
            (findings[0].line_hash.clone(), findings[0].line_key)
        };
        assert_eq!(hash("A=1\nA=secret\n"), hash("A=1\nA=other\n"));
    }
}
