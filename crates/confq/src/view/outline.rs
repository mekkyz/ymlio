//! What the screen needs of one text. It owns the text, so it can go from the thread that reads to the one that draws.

use confq_core::reader::{Meaning, read};
use confq_core::{Json, Kind, NodeId, Path, Problem, Step, Style, Tree, parse_as};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

pub(super) type EntryId = usize;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Holds {
    Map,
    List,
    Text,
    Number,
    Switch,
    #[default]
    Nothing,
    Date,
    Alias,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Class {
    Key,
    Value(Holds),
    Anchor,
    Comment,
    Template,
}

#[derive(Clone, Debug)]
pub(super) struct Run {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) class: Class,
}

/// A key with its value, an item of a list, or a whole document.
#[derive(Clone, Debug, Default)]
pub(super) struct Entry {
    pub(super) parent: Option<EntryId>,
    pub(super) document: usize,
    pub(super) depth: usize,
    pub(super) holds: Holds,
    /// The place in the map or the list around, the first one is 0.
    pub(super) index: usize,
    /// How many entries are directly in it.
    pub(super) count: usize,
    /// The first entry that is not below this one.
    pub(super) after: EntryId,
    /// The key, empty for an item and for a document.
    pub(super) name: Box<str>,
    /// The key is a map, a list or an alias, so no path can name it.
    is_odd_key: bool,
    pub(super) key: Option<Range<usize>>,
    /// The value without its anchor and its tag.
    pub(super) value: Range<usize>,
    /// Where the value starts together with its anchor and its tag.
    pub(super) outer_start: usize,
    /// The value as programs read it, empty for a map and a list.
    pub(super) text: Box<str>,
    pub(super) anchor: Box<str>,
    /// The entry with the anchor of an alias.
    target: Option<EntryId>,
    pub(super) is_block_text: bool,
    pub(super) is_quoted: bool,
    /// Only the template knows the value.
    pub(super) has_action: bool,
    /// The same key is in this map once more. [`Outline::mark_double_keys`] finds out later.
    pub(super) is_double: bool,
    /// Stays the same when something else in the text changes.
    pub(super) identity: u64,
}

impl Entry {
    pub(super) fn is_collection(&self) -> bool {
        matches!(self.holds, Holds::Map | Holds::List)
    }

    /// The last step of its path, `None` for a document and for a key that no path can name.
    fn step(&self) -> Option<Step> {
        match &self.key {
            Some(_) if self.is_odd_key => None,
            Some(_) => Some(Step::Key(self.name.to_string())),
            None => (!self.is_document()).then_some(Step::Index(self.index)),
        }
    }

    fn is_meant(&self, step: &Step) -> bool {
        match step {
            Step::Key(key) => self.key.is_some() && !self.is_odd_key && *self.name == **key,
            Step::Index(index) => self.key.is_none() && self.index == *index,
            Step::NewItem | Step::Pointer(_) => false,
        }
    }

    pub(super) fn is_document(&self) -> bool {
        self.parent.is_none()
    }

    pub(super) fn start(&self) -> usize {
        self.key.as_ref().map_or(self.value.start, |key| key.start)
    }

    fn end(&self) -> usize {
        self.key
            .as_ref()
            .map_or(self.value.end, |key| key.end.max(self.value.end))
    }
}

/// A node that becomes an entry.
struct Open {
    key: Option<NodeId>,
    value: NodeId,
    parent: Option<EntryId>,
    index: usize,
}

#[derive(Debug, Default)]
pub(super) struct Outline {
    pub(super) text: String,
    line_starts: Vec<usize>,
    pub(super) entries: Vec<Entry>,
    runs: Vec<Run>,
    pub(super) documents: usize,
    pub(super) problem: Option<Problem>,
    pub(super) is_template: bool,
    pub(super) json: Json,
    pub(super) is_json: bool,
    /// False if `p` cannot take it apart. The parts of JSON are YAML files here, and those cannot hold its comments.
    pub(super) has_parts: bool,
    anchored: HashMap<NodeId, EntryId>,
    /// Takes the place of an entry that is not there.
    nothing: Entry,
}

impl Outline {
    pub(super) fn new(tree: &Tree) -> Outline {
        let mut outline = Outline {
            text: tree.text().to_string(),
            line_starts: line_starts(tree.text()),
            documents: tree.documents().len(),
            problem: tree.problems().first().cloned(),
            is_template: tree.is_template(),
            json: tree.json(),
            is_json: tree.is_json(),
            has_parts: !tree.is_json() || tree.comments().next().is_none() && tree.documents().len() < 2,
            ..Outline::default()
        };
        for (number, root) in tree.documents().iter().map(|document| document.root).enumerate() {
            if let Some(root) = root {
                outline.add_document(tree, number, root);
            }
        }
        outline.count_entries();
        outline.add_runs(tree);
        outline.has_parts &= !outline.is_template;
        outline
    }

    /// Reads another version of the same file.
    pub(super) fn read<'text>(&self, text: &'text str) -> Tree<'text> {
        parse_as(text, self.json)
    }

    fn add_document(&mut self, tree: &Tree, number: usize, root: NodeId) {
        let mut open = vec![Open {
            key: None,
            value: root,
            parent: None,
            index: number,
        }];
        while let Some(next) = open.pop() {
            let id = self.add_entry(tree, &next);
            if is_code(tree, next.value) {
                self.is_template = true;
                continue;
            }
            let first = open.len();
            let parent = Some(id);
            if tree.node(next.value).kind == Kind::Map {
                open.extend(tree.entries(next.value).enumerate().map(|(index, (key, value))| Open {
                    key: Some(key),
                    value,
                    parent,
                    index,
                }));
            } else {
                open.extend(tree.children(next.value).enumerate().map(|(index, value)| Open {
                    key: None,
                    value,
                    parent,
                    index,
                }));
            }
            if let Some(added) = open.get_mut(first..) {
                added.reverse();
            }
        }
    }

    fn add_entry(&mut self, tree: &Tree, from: &Open) -> EntryId {
        let Open {
            key,
            value,
            parent,
            index,
        } = *from;
        let node = tree.node(value);
        let name = key.map(|key| name_of_key(tree, key)).unwrap_or_default();
        let above = parent.and_then(|parent| self.entries.get(parent));
        let mut hasher = DefaultHasher::new();
        (
            above.map(|above| above.identity),
            key.is_some(),
            index_for_identity(key, index),
            &name,
        )
            .hash(&mut hasher);
        let has_action = node.has_action || is_code(tree, value);
        let text = if has_action {
            tree.raw(node.span).into()
        } else if node.kind == Kind::Alias {
            format!("*{}", tree.alias(value))
        } else {
            tree.value(value).into_owned()
        };
        if node.anchor.is_some() {
            self.anchored.insert(value, self.entries.len());
        }
        let target = tree.anchors().target(value);
        self.entries.push(Entry {
            target: target.and_then(|target| self.anchored.get(&target).copied()),
            parent,
            document: node.document as usize,
            depth: above.map_or(0, |above| above.depth + 1),
            holds: if has_action && !node.has_action {
                Holds::Text
            } else {
                what_it_holds(tree, value, &text)
            },
            index,
            count: 0,
            after: 0,
            identity: hasher.finish(),
            name: name.into(),
            is_odd_key: key.is_some_and(|key| tree.node(key).kind != Kind::Scalar),
            key: key.map(|key| tree.node(key).span.range()),
            value: node.span.range(),
            outer_start: node.outer().range().start,
            text: text.into(),
            anchor: tree.anchor(value).unwrap_or_default().into(),
            is_block_text: matches!(node.style, Style::Literal | Style::Folded),
            is_quoted: matches!(node.style, Style::Single | Style::Double),
            has_action,
            is_double: false,
        });
        self.entries.len() - 1
    }

    fn count_entries(&mut self) {
        let mut sizes = vec![1; self.entries.len()];
        for id in (0..self.entries.len()).rev() {
            let size = sizes.get(id).copied().unwrap_or(1);
            let Some(entry) = self.entries.get_mut(id) else {
                continue;
            };
            entry.after = id + size;
            let Some(parent) = entry.parent else { continue };
            if let Some(sum) = sizes.get_mut(parent) {
                *sum += size;
            }
            if let Some(parent) = self.entries.get_mut(parent) {
                parent.count += 1;
            }
        }
    }

    /// Marks the entries whose keys start at these places.
    pub(super) fn mark_double_keys(&mut self, starts: &[usize]) {
        for start in starts {
            let first = self.entries.partition_point(|entry| entry.start() < *start);
            let same = self.entries.iter_mut().skip(first);
            let mut same = same.take_while(|entry| entry.start() == *start);
            if let Some(entry) = same.find(|entry| entry.key.is_some()) {
                entry.is_double = true;
            }
        }
    }

    fn add_runs(&mut self, tree: &Tree) {
        use confq_core::TokenKind as Token;
        let mut scalars = Vec::new();
        for entry in &self.entries {
            if let Some(key) = &entry.key {
                scalars.push((key.clone(), Class::Key));
            }
            if !entry.is_collection() && !entry.value.is_empty() {
                let is_code = entry.has_action && entry.text.starts_with("{{") && entry.text.ends_with("}}");
                let class = if is_code {
                    Class::Template
                } else {
                    Class::Value(entry.holds)
                };
                scalars.push((entry.value.clone(), class));
            }
        }
        let mut scalars = scalars.into_iter().peekable();
        for token in tree.tokens() {
            let span = token.span.range();
            let class = match token.kind {
                Token::Comment => Class::Comment,
                Token::Template => Class::Template,
                Token::Anchor | Token::Tag => Class::Anchor,
                Token::Alias | Token::Plain | Token::Single | Token::Double | Token::BlockHeader | Token::BlockText => {
                    while scalars.next_if(|(place, _)| place.end <= span.start).is_some() {}
                    match scalars.peek() {
                        Some((place, class)) if place.start <= span.start => *class,
                        _ => Class::Value(Holds::Text),
                    }
                }
                // the braces of code that is valid YAML by accident
                Token::OpenMap | Token::CloseMap if self.is_template => match scalars.peek() {
                    Some((place, Class::Template)) if place.contains(&span.start) => Class::Template,
                    _ => continue,
                },
                _ => continue,
            };
            let raw = tree.raw(token.span);
            if self.is_template && class != Class::Template && raw.contains("{{") {
                self.add_runs_with_actions(raw, span.start, class);
            } else {
                self.runs.push(Run {
                    start: span.start,
                    end: span.end,
                    class,
                });
            }
        }
    }

    fn add_runs_with_actions(&mut self, raw: &str, start: usize, class: Class) {
        let mut at = 0;
        let mut add = |from: usize, to: usize, class| {
            if from < to {
                self.runs.push(Run {
                    start: start + from,
                    end: start + to,
                    class,
                });
            }
        };
        while let Some(open) = raw.get(at..).and_then(|rest| rest.find("{{")).map(|found| at + found) {
            let close = raw.get(open..).and_then(|rest| rest.find("}}"));
            let end = close.map_or(raw.len(), |found| open + found + 2);
            add(at, open, class);
            add(open, end, Class::Template);
            at = end;
        }
        add(at, raw.len(), class);
    }

    // ---- lines

    /// The number of lines. A line break at the end does not start one more.
    pub(super) fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// How many digits a line number has on the screen.
    pub(super) fn digits(&self) -> usize {
        self.line_count().to_string().len().max(3)
    }

    /// The first line is 0.
    pub(super) fn line_of(&self, at: usize) -> usize {
        self.line_starts.partition_point(|start| *start <= at).saturating_sub(1)
    }

    pub(super) fn line_start(&self, line: usize) -> usize {
        self.line_starts.get(line).copied().unwrap_or(self.text.len())
    }

    pub(super) fn line(&self, line: usize) -> &str {
        let (start, end) = (self.line_start(line), self.line_start(line + 1));
        let text = self.text.get(start..end).unwrap_or_default();
        text.trim_end_matches(['\n', '\r'])
    }

    pub(super) fn runs_of_line(&self, line: usize) -> impl Iterator<Item = &Run> {
        let start = self.line_start(line);
        let end = start + self.line(line).len();
        let first = self.runs.partition_point(|run| run.end <= start);
        self.runs.iter().skip(first).take_while(move |run| run.start < end)
    }

    pub(super) fn comments(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let comments = self.runs.iter().filter(|run| run.class == Class::Comment);
        comments.map(|run| run.start..run.end)
    }

    // ---- entries

    /// A wrong number gives an empty entry.
    pub(super) fn entry(&self, id: EntryId) -> &Entry {
        self.entries.get(id).unwrap_or(&self.nothing)
    }

    pub(super) fn has_several_documents(&self) -> bool {
        self.documents > 1
    }

    /// A single document is not shown as an entry of its own.
    pub(super) fn is_hidden(&self, id: EntryId) -> bool {
        self.entry(id).is_document() && !self.has_several_documents()
    }

    /// How far the tree moves an entry in.
    pub(super) fn level(&self, id: EntryId) -> usize {
        let hidden = usize::from(!self.has_several_documents());
        self.entry(id).depth.saturating_sub(hidden)
    }

    pub(super) fn children(&self, id: EntryId) -> impl Iterator<Item = EntryId> + '_ {
        let end = self.entry(id).after;
        let first = Some(id + 1).filter(|first| *first < end);
        std::iter::successors(first, move |child| {
            Some(self.entry(*child).after).filter(|next| *next < end && *next > *child)
        })
    }

    /// The entry itself and everything around it.
    pub(super) fn upwards(&self, id: EntryId) -> impl Iterator<Item = EntryId> + '_ {
        let first = Some(id).filter(|id| *id < self.entries.len());
        std::iter::successors(first, |id| self.entry(*id).parent)
    }

    /// The first and the last line of an entry, with its key.
    pub(super) fn lines_of(&self, id: EntryId) -> (usize, usize) {
        let entry = self.entry(id);
        let (start, end) = (entry.start(), entry.end());
        let used = self.text.get(start..end).map_or(0, |text| text.trim_end().len());
        let first = self.line_of(start);
        (first, self.line_of(start + used.saturating_sub(1)).max(first))
    }

    /// The first entry that starts on a line, or the one that goes on there.
    pub(super) fn at_line(&self, line: usize) -> Option<EntryId> {
        let start = self.line_start(line);
        let end = start + self.line(line).len();
        let behind = self.entries.partition_point(|entry| entry.start() <= end);
        let first = self.entries.partition_point(|entry| entry.start() < start);
        let starts_here = (first..behind).find(|id| !self.is_hidden(*id));
        let goes_on = || behind.checked_sub(1).or((!self.entries.is_empty()).then_some(0));
        starts_here.or_else(goes_on).map(|id| self.shown(id))
    }

    /// The innermost entry at a place of the text.
    pub(super) fn at_place(&self, at: usize) -> Option<EntryId> {
        let line = self.line_of(at);
        let behind = self.entries.partition_point(|entry| entry.start() <= at);
        let Some(last) = behind.checked_sub(1) else {
            return self.at_line(line);
        };
        let around = self.upwards(last).find(|id| self.entry(*id).end() >= at);
        match around.filter(|id| self.lines_of(*id).0 == line || !self.entry(*id).is_collection()) {
            Some(id) => Some(self.shown(id)),
            None => self.at_line(line),
        }
    }

    /// The same entry, or the first one in it if it is not shown itself.
    pub(super) fn shown(&self, id: EntryId) -> EntryId {
        if self.is_hidden(id) && self.entry(id).count > 0 {
            id + 1
        } else {
            id
        }
    }

    /// `None` if a key on the way is a map or a list.
    pub(super) fn path(&self, id: EntryId) -> Option<Path> {
        let around = self.upwards(id).filter(|id| !self.entry(*id).is_document());
        let mut steps: Vec<Step> = around.map(|id| self.entry(id).step()).collect::<Option<_>>()?;
        steps.reverse();
        Some(steps.into_iter().collect())
    }

    /// Also for an entry that no path can reach.
    pub(super) fn path_for_people(&self, id: EntryId) -> String {
        let path = self.path(id).map(|path| path.to_string());
        let path = path.unwrap_or_else(|| {
            let mut names: Vec<_> = self.upwards(id).map(|id| self.name(id)).collect();
            names.reverse();
            names.join(".")
        });
        if path.is_empty() { self.name(id) } else { path }
    }

    pub(super) fn with_identity(&self, identity: u64) -> Option<EntryId> {
        self.entries.iter().position(|entry| entry.identity == identity)
    }

    pub(super) fn find(&self, document: usize, path: &Path) -> Option<EntryId> {
        let is_root = |entry: &Entry| entry.is_document() && entry.document == document;
        let root = self.entries.iter().position(is_root)?;
        path.steps().iter().try_fold(root, |at, step| {
            self.children(at).find(|child| self.entry(*child).is_meant(step))
        })
    }

    pub(super) fn target(&self, alias: EntryId) -> Option<EntryId> {
        self.entry(alias).target
    }

    pub(super) fn users(&self, id: EntryId) -> Vec<EntryId> {
        if self.entry(id).anchor.is_empty() {
            return Vec::new();
        }
        let aliases = self.entries.iter().enumerate().skip(id);
        aliases
            .filter(|(_, entry)| entry.target == Some(id))
            .map(|(alias, _)| alias)
            .collect()
    }

    pub(super) fn name(&self, id: EntryId) -> String {
        let entry = self.entry(id);
        if entry.is_document() {
            let title = self.title(id);
            return title.unwrap_or_else(|| format!("document {}", entry.document + 1));
        }
        if entry.key.is_none() {
            return format!("[{}]", entry.index);
        }
        entry.name.to_string()
    }

    /// What an item or a document is about: its kind and its name.
    pub(super) fn title(&self, id: EntryId) -> Option<String> {
        // a map of this size has its name near its start
        const MOST_SEARCHED: usize = 40;
        let below = |id: EntryId, name: &str| {
            let mut children = self.children(id).take(MOST_SEARCHED);
            children.find(|child| *self.entry(*child).name == *name)
        };
        let word = |id: EntryId, name: &str| {
            let text = first_line(&self.entry(below(id, name)?).text);
            Some(text).filter(|text| !text.is_empty())
        };
        if self.entry(id).holds != Holds::Map {
            return None;
        }
        let name = word(id, "name").or_else(|| word(below(id, "metadata")?, "name"));
        match (word(id, "kind"), name) {
            (Some(kind), Some(name)) => Some(format!("{kind}/{name}")),
            (kind, name) => kind.or(name).or_else(|| {
                let first = self.entry(self.children(id).next()?);
                let is_long = first.is_collection() || first.text.is_empty();
                let value = first_line(&first.text);
                Some(if is_long {
                    first.name.to_string()
                } else {
                    format!("{}: {value}", first.name)
                })
            }),
        }
    }

    pub(super) fn summary(&self, id: EntryId, room: usize) -> String {
        let entry = self.entry(id);
        match entry.holds {
            Holds::Map if entry.count == 0 => return "{}".into(),
            Holds::List if entry.count == 0 => return "[]".into(),
            Holds::Map | Holds::List => {}
            _ => return first_line(&entry.text),
        }
        let mut words = String::new();
        for (number, child) in self.children(id).enumerate() {
            let inner = self.entry(child);
            let word = if inner.key.is_some() {
                inner.name.to_string()
            } else if inner.is_collection() {
                self.title(child).unwrap_or_else(|| "…".into())
            } else {
                first_line(&inner.text)
            };
            let left = entry.count - number;
            let is_full = words.chars().count() + word.chars().count() + 6 > room;
            match (words.is_empty(), is_full) {
                (true, true) => return count_in_words(entry),
                (false, true) => return format!("{words} +{left}"),
                (true, false) => words = word,
                (false, false) => words.push_str(&format!(", {word}")),
            }
        }
        words
    }

    pub(super) fn describe(&self, id: EntryId) -> String {
        let entry = self.entry(id);
        match entry.holds {
            _ if entry.has_action => "only the template knows this value".into(),
            Holds::Map | Holds::List => count_in_words(entry),
            Holds::Text => "text".into(),
            Holds::Number => "number".into(),
            Holds::Switch => "true or false".into(),
            Holds::Nothing => "empty".into(),
            Holds::Date => "date".into(),
            Holds::Alias => "points to another place".into(),
        }
    }
}

fn count_in_words(entry: &Entry) -> String {
    match (entry.holds, entry.count) {
        (Holds::List, 1) => "list, 1 item".into(),
        (Holds::List, count) => format!("list, {count} items"),
        (_, 1) => "map, 1 entry".into(),
        (_, count) => format!("map, {count} entries"),
    }
}

/// The first line of a text, with a sign if there is more.
pub(super) fn first_line(text: &str) -> String {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or_default();
    if lines.next().is_some() {
        format!("{first} …")
    } else {
        first.into()
    }
}

fn line_starts(text: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let is_break = |at: usize| match bytes.get(at) {
        Some(b'\n') => true,
        Some(b'\r') => bytes.get(at + 1) != Some(&b'\n'),
        _ => false,
    };
    let starts = (0..bytes.len()).filter(|at| is_break(*at)).map(|at| at + 1);
    let behind_the_end = |start: &usize| *start < bytes.len();
    std::iter::once(0).chain(starts.filter(behind_the_end)).collect()
}

/// Code such as `type: {{ .Values.type }}` is valid YAML by accident, a map whose key is a map.
fn is_code(tree: &Tree, id: NodeId) -> bool {
    let is_flow_map = |id| tree.node(id).kind == Kind::Map && tree.node(id).style == Style::Flow;
    let first = tree.entries(id).next();
    is_flow_map(id) && first.is_some_and(|(key, _)| is_flow_map(key)) && tree.raw(tree.node(id).span).starts_with("{{")
}

fn name_of_key(tree: &Tree, key: NodeId) -> String {
    const LONGEST: usize = 40;
    let node = tree.node(key);
    if node.kind == Kind::Scalar {
        return tree.value(key).into_owned();
    }
    first_line(tree.raw(node.span)).chars().take(LONGEST).collect()
}

/// An item is known by its place, a key by its name. The place of a key may change.
fn index_for_identity(key: Option<NodeId>, index: usize) -> usize {
    if key.is_some() { 0 } else { index }
}

fn what_it_holds(tree: &Tree, id: NodeId, text: &str) -> Holds {
    let node = tree.node(id);
    match node.kind {
        Kind::Map => return Holds::Map,
        Kind::List => return Holds::List,
        Kind::Alias => return Holds::Alias,
        Kind::Scalar => {}
    }
    if node.tag.is_some() {
        return match tree.tag(id).strip_prefix("tag:yaml.org,2002:").unwrap_or_default() {
            "int" | "float" => Holds::Number,
            "bool" => Holds::Switch,
            "null" => Holds::Nothing,
            "timestamp" => Holds::Date,
            _ => Holds::Text,
        };
    }
    if !node.is_plain() || node.has_action {
        return Holds::Text;
    }
    let reading = read(text);
    match reading.yaml12 {
        Meaning::Integer(_) | Meaning::Float(_) => Holds::Number,
        Meaning::Boolean(_) => Holds::Switch,
        Meaning::Null => Holds::Nothing,
        Meaning::Date => Holds::Date,
        _ if reading.yaml11 == Meaning::Date => Holds::Date,
        _ => Holds::Text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use confq_core::parse;

    const SHOP: &str = "name: shop\nservices:\n  web:\n    image: nginx:1.27   # note\n    ports:\n      - \"80:80\"\n      - 443:443\n  db: {a: 1, b: no}\nlast: |\n  one\n  two\n\nend: 3.10\n";

    fn outline(text: &str) -> Outline {
        Outline::new(&parse(text))
    }

    fn find(outline: &Outline, path: &str) -> EntryId {
        outline.find(0, &path.parse().unwrap()).unwrap()
    }

    #[test]
    fn entries_know_their_paths_and_places() {
        let shop = outline(SHOP);
        for (path, raw) in [
            ("services.web.image", "nginx:1.27"),
            ("services.web.ports[0]", "\"80:80\""),
            ("services.db.b", "no"),
            ("end", "3.10"),
            ("services.db", "{a: 1, b: no}"),
        ] {
            let id = find(&shop, path);
            assert_eq!(shop.text.get(shop.entry(id).value.clone()), Some(raw));
            assert_eq!(shop.path(id).unwrap().to_string(), path);
        }
        assert_eq!(shop.lines_of(find(&shop, "last")), (8, 10));
        assert_eq!(shop.lines_of(find(&shop, "services")), (1, 7));
        assert_eq!(shop.entry(find(&shop, "services")).count, 2);
        assert_eq!(shop.children(find(&shop, "services.web.ports")).count(), 2);
    }

    #[test]
    fn only_the_tags_of_yaml_itself_say_what_a_value_holds() {
        for (text, expected) in [
            ("a: !!int \"3\"\n", Holds::Number),
            ("a: !!bool yes\n", Holds::Switch),
            ("a: !my:int 3\n", Holds::Text),
            ("a: !<tag:my.org,2002:null> ~\n", Holds::Text),
        ] {
            let outline = outline(text);
            assert_eq!(outline.entry(find(&outline, "a")).holds, expected, "{text}");
        }
    }

    #[test]
    fn a_line_and_a_place_lead_to_their_entry() {
        let shop = outline(SHOP);
        let path = |id: Option<EntryId>| shop.path(id.unwrap()).unwrap().to_string();
        for (line, expected) in [
            (0, "name"),
            (5, "services.web.ports[0]"),
            (7, "services.db"),
            (9, "last"),
            (11, "last"),
        ] {
            assert_eq!(path(shop.at_line(line)), expected);
        }
        let comment = outline("# above\n\na: 1\n");
        assert_eq!((comment.at_line(0), comment.at_place(3)), (Some(1), Some(1)));
        let at = SHOP.find("no}").unwrap();
        assert_eq!(path(shop.at_place(at)), "services.db.b");
        assert_eq!(path(shop.at_place(SHOP.find("# note").unwrap())), "services.web.image");
    }

    #[test]
    fn an_empty_or_broken_text_still_has_lines() {
        assert_eq!((outline("").line_count(), outline("").at_line(0)), (1, None));
        assert_eq!(outline("a: 1\n\n").line_count(), 2);
        assert_eq!(outline("a: 1\r\nb: 2\rc: 3").line_count(), 3);
        let broken = outline("a: 1\nb:\n  c: 2\n  d: \"x\n  e: 3\n");
        assert_eq!(broken.problem.as_ref().unwrap().place.unwrap().line, 4);
        assert_eq!(broken.path_for_people(find(&broken, "b.c")), "b.c");
        assert_eq!(broken.entry(99).count, 0);
    }

    #[test]
    fn double_keys_are_marked_both() {
        let tree = parse("a: 1\nb: {c: 1, d: 2, c: 3}\na: 2\n");
        let mut double = Outline::new(&tree);
        double.mark_double_keys(&crate::view::engine::starts_of_double_keys(&tree));
        let marked: Vec<_> = double.entries.iter().filter(|entry| entry.is_double).collect();
        assert_eq!(
            marked.iter().map(|entry| &*entry.name).collect::<Vec<_>>(),
            ["a", "c", "c", "a"]
        );
    }

    #[test]
    fn parts_of_a_line_have_their_colours() {
        let text = "a: &x 1   # note\nb: |\n  text # no comment\nc: {d: yes}\ne: *x\n";
        let outline = outline(text);
        let runs = |line| {
            let runs = outline.runs_of_line(line);
            runs.map(|run| (text.get(run.start..run.end).unwrap(), run.class))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            runs(0),
            [
                ("a", Class::Key),
                ("&x", Class::Anchor),
                ("1", Class::Value(Holds::Number)),
                ("# note", Class::Comment)
            ]
        );
        assert_eq!(runs(2).first().unwrap().1, Class::Value(Holds::Text));
        assert_eq!(runs(2).len(), 1);
        assert_eq!(runs(4), [("e", Class::Key), ("*x", Class::Value(Holds::Alias))]);
    }

    #[test]
    fn actions_of_a_template_are_marked() {
        let text = "{{- if .x }}\na: v{{ .y }}-c\nb: 2\n{{- end }}\n";
        let outline = outline(text);
        assert!(outline.is_template);
        let runs: Vec<_> = outline
            .runs_of_line(1)
            .map(|run| (text.get(run.start..run.end).unwrap(), run.class))
            .collect();
        let value = Class::Value(Holds::Text);
        assert_eq!(
            runs,
            [
                ("a", Class::Key),
                ("v", value),
                ("{{ .y }}", Class::Template),
                ("-c", value)
            ]
        );
        assert!(outline.entry(find(&outline, "a")).has_action);
        assert!(!outline.entry(find(&outline, "b")).has_action);
    }

    #[test]
    fn code_that_is_valid_yaml_by_accident_is_still_code() {
        let text = "type: {{ .Values.type }}\nlist:\n  - {{ x }}\nmap: {b: {c: 1}}\n";
        let tree = parse(text);
        assert!(!tree.is_template());
        let code = Outline::new(&tree);
        assert!(code.is_template && !outline("a: \"{{ x }}\"\nb: ${{ x }}\n").is_template);
        let entry = code.entry(find(&code, "type"));
        assert!(entry.has_action && entry.count == 0);
        assert_eq!((&*entry.text, entry.holds), ("{{ .Values.type }}", Holds::Text));
        assert!(code.entry(find(&code, "list[0]")).has_action);
        assert!(!code.entry(find(&code, "map.b")).has_action);
        assert!(code.runs_of_line(0).skip(1).all(|run| run.class == Class::Template));
    }

    #[test]
    fn aliases_lead_to_their_anchor_and_back() {
        let outline = outline("a: &x {b: 1}\nc: *x\nd: &x 2\ne: *x\nf: *unknown\n---\ng: *x\n");
        let [a, c, d, e] = ["a", "c", "d", "e"].map(|path| find(&outline, path));
        assert_eq!((outline.target(c), outline.target(e)), (Some(a), Some(d)));
        assert_eq!(
            (outline.users(a), outline.users(d), outline.users(c)),
            (vec![c], vec![e], vec![])
        );
        // an anchor only counts in its own document
        let others = [
            outline.find(0, &"f".parse().unwrap()),
            outline.find(1, &"g".parse().unwrap()),
        ];
        assert!(others.iter().all(|alias| outline.target(alias.unwrap()).is_none()));
    }

    #[test]
    fn documents_and_items_have_a_title() {
        let outline =
            outline("kind: Service\nmetadata:\n  name: web\n---\n- name: one\n- image: two\n  tag: 3\n- [1]\n---\n5\n");
        let names: Vec<_> = (0..outline.entries.len())
            .filter(|id| outline.entry(*id).is_document())
            .map(|id| outline.name(id))
            .collect();
        assert_eq!(names, ["Service/web", "document 2", "document 3"]);
        let list = outline.find(1, &Path::default()).unwrap();
        let titles: Vec<_> = outline.children(list).map(|id| outline.title(id)).collect();
        assert_eq!(titles, [Some("one".into()), Some("image: two".into()), None]);
        assert_eq!(outline.summary(list, 40), "one, image: two, …");
        assert_eq!(outline.summary(list, 12), "one +2");
    }

    #[test]
    fn an_entry_keeps_its_identity_when_others_change() {
        let (before, after) = (
            outline("a: 1\nb: [x, y]\n"),
            outline("# new\nz: 0\nb: [x, y, 5]\na: 2\n"),
        );
        for path in ["a", "b", "b[1]"] {
            let identity = before.entry(find(&before, path)).identity;
            assert_eq!(after.with_identity(identity), Some(find(&after, path)), "{path}");
        }
    }
}
