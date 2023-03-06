//! One version of a file: all its places with what stands there, in an order that makes two versions quick to compare.

use super::names::{DocumentName, Field, Names, PathId, Step, TextId, WHOLE_FILE};
use super::numbering::Numbering;
use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::ops::Range;
use std::rc::Rc;
use ymlio_core::reader::{Form, Meaning, read};
use ymlio_core::text::{decode, line_start};
use ymlio_core::{Kind, NodeId, Problem, Result, Span, Style, Tree, parse};

/// What stands at a place. Two of them are equal if every program reads the same.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) struct Content {
    pub(super) shape: Shape,
    form: Form,
    /// Only tags that are written in the file and say something new.
    tag: Option<TextId>,
    /// The same for `False` and `false`, and for `1.0` and `1.00`.
    text: TextId,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Shape {
    Map,
    List,
    Single,
    /// An alias that is not followed, and the value of a merge key.
    Alias,
    Comment,
}

/// One place in one version.
#[derive(Clone, Copy, Debug)]
pub(super) struct Entry {
    pub(super) path: PathId,
    pub(super) content: Content,
    /// A single value without its quotes.
    pub(super) written: TextId,
    /// A single value, or a map or a list with nothing in it.
    pub(super) is_value: bool,
    /// The key with its value.
    pub(super) span: Span,
    value_start: u32,
    /// The number among its neighbours, the first one is 0.
    pub(super) position: u32,
    /// Where the value is written, if it comes through an alias.
    pub(super) origin: Option<PathId>,
    /// It comes through a merge key, which has its own entry.
    pub(super) is_merged: bool,
    /// For a merge key: what is behind it. Another name for the same values is no change.
    target: u64,
}

impl Entry {
    /// What stands there, equal for two entries if every program reads the same.
    pub(super) fn meaning(&self) -> (Option<Content>, u64) {
        let is_followed = self.content.shape == Shape::Alias && self.target != 0;
        ((!is_followed).then_some(self.content), self.target)
    }

    pub(super) fn is_same(&self, other: &Entry) -> bool {
        let has_targets = self.target != 0 && other.target != 0;
        let is_same = if has_targets {
            self.target == other.target
        } else {
            self.content == other.content
        };
        is_same && !self.is_only_filled(other)
    }

    /// The same merge key with other values behind it.
    pub(super) fn is_other_behind(&self, other: &Entry) -> bool {
        self.content == other.content && self.target != other.target
    }

    /// A list or a map that is empty on one side only.
    pub(super) fn is_only_filled(&self, other: &Entry) -> bool {
        self.content == other.content && self.is_value != other.is_value
    }

    /// A value that is hardly twice in a file by chance. Others say nothing about where a value came from.
    pub(super) fn is_telling(&self, names: &Names) -> bool {
        const SHORTEST: usize = 4;
        let is_text = matches!(self.content.shape, Shape::Single)
            && !matches!(
                self.content.form,
                Form::Null | Form::Boolean | Form::Switch | Form::Letter
            );
        is_text && names.text(self.written).len() >= SHORTEST
    }
}

/// All places of one version, sorted by their path.
#[derive(Debug)]
pub(super) struct Snapshot {
    text: Rc<str>,
    /// Where each line after the first one starts.
    line_starts: OnceCell<Vec<usize>>,
    entries: Vec<Entry>,
    /// The numbers of the entries directly below a place, in the order of the file.
    inner: OnceCell<HashMap<PathId, Vec<usize>>>,
    /// The places where an alias is written, with the alias itself and not with what is behind it.
    aliases: HashMap<PathId, Entry>,
    /// The documents that are Kubernetes objects, with their names.
    pub(super) objects: Vec<(PathId, TextId)>,
    /// Aliases were not followed, because they would write out far too much.
    pub(super) has_open_aliases: bool,
    /// Keys whose lists hold texts such as `PORT=80`.
    pub(super) variable_keys: HashSet<TextId>,
    /// Names that several entries of a list have. The first entry is known by its name, the others by their number.
    doubles: HashMap<PathId, Vec<PathId>>,
}

/// How versions are read.
#[derive(Clone, Copy, Debug)]
pub(super) struct Reading<'run> {
    pub(super) has_comments: bool,
    pub(super) hasher: &'run RandomState,
}

impl Snapshot {
    /// Reads a version. A file that is not valid YAML is an error, templates are read as far as the parser knows them.
    pub(super) fn read(bytes: Vec<u8>, names: &mut Names, reading: Reading) -> Result<Snapshot> {
        let text = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(error) => return Err(decode(error.as_bytes()).err().unwrap_or_else(unreadable)),
        };
        let tree = parse(&text).valid()?;
        let mut flat = Flat::new(&tree, names, reading);
        flat.find_variable_keys();
        flat.read_documents(Care::Usual);
        if flat.has_double_paths() {
            flat.read_documents(Care::DoubleKeys);
        }
        if reading.has_comments {
            flat.add_comments();
        }
        let (entries, objects, has_open_aliases) = (flat.entries, flat.objects, !flat.follows_aliases);
        let (aliases, variable_keys, doubles) = (flat.aliases, flat.variable_keys, flat.doubles);
        drop(tree);
        Ok(Snapshot {
            text: text.into(),
            line_starts: OnceCell::new(),
            entries,
            inner: OnceCell::new(),
            aliases,
            objects,
            has_open_aliases,
            variable_keys,
            doubles,
        })
    }

    /// A file with nothing in it.
    pub(super) fn empty() -> Snapshot {
        Snapshot {
            text: "".into(),
            line_starts: OnceCell::new(),
            entries: Vec::new(),
            inner: OnceCell::new(),
            aliases: HashMap::new(),
            objects: Vec::new(),
            has_open_aliases: false,
            variable_keys: HashSet::new(),
            doubles: HashMap::new(),
        }
    }

    /// The same version with the numbers that the entries of its lists have in a newer one.
    pub(super) fn with_numbers(&self, numbering: &Numbering, names: &mut Names) -> Snapshot {
        let mut renamed = |entry: &Entry| Entry {
            path: numbering.newer(entry.path, names),
            origin: entry.origin.map(|origin| numbering.newer(origin, names)),
            ..*entry
        };
        let mut entries: Vec<_> = self.entries.iter().map(&mut renamed).collect();
        entries.sort_unstable_by_key(|entry| entry.path);
        let aliases = self.aliases.values().map(renamed);
        Snapshot {
            text: Rc::clone(&self.text),
            line_starts: self.line_starts.clone(),
            entries,
            inner: OnceCell::new(),
            aliases: aliases.map(|entry| (entry.path, entry)).collect(),
            objects: self.objects.clone(),
            has_open_aliases: self.has_open_aliases,
            variable_keys: self.variable_keys.clone(),
            doubles: HashMap::new(),
        }
    }

    /// The other entries with the name of this one.
    pub(super) fn doubles_of(&self, path: PathId) -> Option<&[PathId]> {
        self.doubles.get(&path).map(Vec::as_slice)
    }

    pub(super) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The aliases that are written in the file and followed.
    pub(super) fn aliases(&self) -> impl Iterator<Item = &Entry> {
        self.aliases.values()
    }

    /// The alias that is written at a place.
    pub(super) fn alias_at(&self, path: PathId) -> Option<&Entry> {
        self.aliases.get(&path)
    }

    pub(super) fn get(&self, path: PathId) -> Option<&Entry> {
        let index = self.entries.binary_search_by_key(&path, |entry| entry.path).ok()?;
        self.entries.get(index)
    }

    pub(super) fn has(&self, path: PathId) -> bool {
        path == WHOLE_FILE || self.get(path).is_some()
    }

    /// The entries directly below a place with their comments, in the order of the file.
    fn inner(&self, around: PathId, names: &Names) -> impl DoubleEndedIterator<Item = &Entry> {
        let inner = self.inner.get_or_init(|| {
            let mut inner: HashMap<_, Vec<_>> = HashMap::new();
            for (number, entry) in self.entries.iter().enumerate() {
                if let Some(parent) = names.parent(entry.path) {
                    inner.entry(parent).or_default().push(number);
                }
            }
            let place = |number: &usize| {
                self.entries
                    .get(*number)
                    .map(|entry| (entry.position, entry.span.start))
            };
            for numbers in inner.values_mut() {
                numbers.sort_by_key(place);
            }
            inner
        });
        let numbers = inner.get(&around).into_iter().flatten();
        numbers.filter_map(|number| self.entries.get(*number))
    }

    /// The place itself and everything below it.
    pub(super) fn below<'all>(&'all self, around: PathId, names: &'all Names) -> impl Iterator<Item = &'all Entry> {
        let mut open: Vec<_> = self.get(around).into_iter().collect();
        if around == WHOLE_FILE {
            open.extend(self.inner(around, names).rev());
        }
        std::iter::from_fn(move || {
            let next = open.pop()?;
            open.extend(self.inner(next.path, names).rev());
            Some(next)
        })
    }

    /// The single values at a place and below it, without comments.
    pub(super) fn values<'all>(&'all self, around: PathId, names: &'all Names) -> impl Iterator<Item = &'all Entry> {
        self.below(around, names)
            .filter(|entry| entry.is_value && entry.content.shape != Shape::Comment)
    }

    /// The entries directly below a place, in the order of the file.
    pub(super) fn children(&self, around: PathId, names: &Names) -> Vec<&Entry> {
        let inner = self.inner(around, names);
        inner.filter(|entry| entry.content.shape != Shape::Comment).collect()
    }

    /// The child of a list at a position.
    pub(super) fn child_at(&self, list: PathId, position: usize, names: &Names) -> Option<&Entry> {
        let is_list = self.get(list)?.content.shape == Shape::List;
        let children = self.children(list, names);
        is_list.then(|| children.get(position).copied())?
    }

    /// The value as it is written, without its key.
    pub(super) fn raw_value(&self, entry: &Entry) -> &str {
        let range = entry.value_start as usize..entry.span.end as usize;
        self.text.get(range).unwrap_or_default()
    }

    /// Number of the first line, and all lines of an entry.
    pub(super) fn lines(&self, entry: &Entry) -> (usize, &str) {
        let Range { start, end } = self.line_range(entry);
        let starts = self.line_starts.get_or_init(|| line_starts(&self.text));
        let before = starts.partition_point(|other| *other <= start);
        (before + 1, self.text.get(start..end).unwrap_or_default())
    }

    fn line_range(&self, entry: &Entry) -> Range<usize> {
        let start = line_start(&self.text, entry.span.start as usize);
        let end = entry.span.end as usize;
        let inside = self.text.get(..end).unwrap_or_default();
        if !entry.span.is_empty() && inside.ends_with(['\n', '\r']) {
            return start..inside.trim_end_matches(['\n', '\r']).len().max(start);
        }
        let rest = self.text.get(end..).unwrap_or_default();
        start..end + rest.find(['\n', '\r']).unwrap_or(rest.len())
    }

    /// First and last line of an entry, and the place in it that a line and a column mean.
    pub(super) fn line_numbers(&self, entry: &Entry) -> (usize, usize) {
        let (first, lines) = self.lines(entry);
        (first, first + line_starts(lines).len())
    }

    /// The byte at a line and a column, both counted from 1.
    pub(super) fn offset(&self, line: usize, column: usize) -> Option<usize> {
        let mut start = 0;
        for _ in 1..line {
            let rest = self.text.get(start..)?;
            let end = rest.find(['\n', '\r'])?;
            start += end + ymlio_core::text::break_length(rest.as_bytes(), end);
        }
        let rest = self.text.get(start..)?;
        let line = rest.get(..rest.find(['\n', '\r']).unwrap_or(rest.len()))?;
        let inside = line.char_indices().nth(column.checked_sub(1)?);
        Some(start + inside.map_or(line.len(), |(offset, _)| offset))
    }
}

fn unreadable() -> Problem {
    Problem::new("unreadable", "the file is not UTF-8", "save the file as UTF-8")
}

/// The places behind all line breaks.
fn line_starts(text: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let is_break = |(at, byte): (usize, &u8)| match byte {
        b'\n' => true,
        b'\r' => bytes.get(at + 1) != Some(&b'\n'),
        _ => false,
    };
    let breaks = bytes.iter().enumerate().filter(|pair| is_break(*pair));
    breaks.map(|(at, _)| at + 1).collect()
}

/// The tag in short, such as `str` or `!Sub`.
pub(super) fn type_name<'names>(entry: &Entry, names: &'names Names) -> &'names str {
    let content = &entry.content;
    let tag = match (content.shape, content.tag) {
        (_, Some(tag)) => names.text(tag),
        (Shape::Map, _) => "map",
        (Shape::List, _) => "seq",
        (Shape::Alias, _) => "alias",
        (Shape::Comment, _) => "comment",
        (Shape::Single, _) if content.form == Form::Text => "str",
        (Shape::Single, _) => read(names.text(entry.written)).yaml12.tag(),
    };
    tag.strip_prefix("tag:yaml.org,2002:").unwrap_or(tag)
}

/// One spelling for words that every program reads as the same, such as `False` and `false`.
fn one_spelling(word: &str) -> (Form, Option<String>) {
    let reading = read(word);
    if reading.is_ambiguous() {
        return (reading.form, None);
    }
    match reading.yaml12 {
        Meaning::Boolean(value) => (reading.form, Some(value.to_string())),
        Meaning::Integer(Some(number)) => (Form::Integer, Some(number.to_string())),
        Meaning::Float(number) if !number.is_finite() => (reading.form, Some(number.to_string())),
        Meaning::Float(_) => (reading.form, shortest_number(word)),
        _ => (reading.form, None),
    }
}

/// Digits and a power of ten. A `f64` would round them.
fn shortest_number(word: &str) -> Option<String> {
    let (sign, word) = match word.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", word.strip_prefix('+').unwrap_or(word)),
    };
    let (number, power) = word.split_once(['e', 'E']).unwrap_or((word, "0"));
    let (whole, part) = number.split_once('.').unwrap_or((number, ""));
    let power = power
        .parse::<i64>()
        .ok()?
        .checked_sub(i64::try_from(part.len()).ok()?)?;
    let digits = format!("{whole}{part}");
    let digits = digits.trim_start_matches('0');
    let short = digits.trim_end_matches('0');
    if short.is_empty() {
        return Some(format!("{sign}0"));
    }
    let power = power.checked_add(i64::try_from(digits.len() - short.len()).ok()?)?;
    Some(format!("{sign}{short}e{power}"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Care {
    Usual,
    /// A key is there twice, so each key has to be remembered.
    DoubleKeys,
}

/// A node that is still to be read.
#[derive(Clone, Copy)]
struct Open {
    node: NodeId,
    path: PathId,
    key: Option<NodeId>,
    position: u32,
    origin: Option<PathId>,
    is_merged: bool,
}

/// Turns a tree into a flat list of places.
struct Flat<'run, 'text> {
    tree: &'run Tree<'text>,
    names: &'run mut Names,
    reading: Reading<'run>,
    entries: Vec<Entry>,
    aliases: HashMap<PathId, Entry>,
    objects: Vec<(PathId, TextId)>,
    /// Where the nodes with an anchor are written.
    anchors: HashMap<NodeId, PathId>,
    /// Everything at a node as one number.
    meanings: HashMap<NodeId, u64>,
    follows_aliases: bool,
    /// How many more places may come from aliases.
    budget: usize,
    /// Keys whose lists hold texts such as `PORT=80` in this version.
    variable_keys: HashSet<TextId>,
    doubles: HashMap<PathId, Vec<PathId>>,
    no_text: TextId,
}

impl<'run, 'text> Flat<'run, 'text> {
    fn new(tree: &'run Tree<'text>, names: &'run mut Names, reading: Reading<'run>) -> Flat<'run, 'text> {
        Flat {
            no_text: names.add_text(""),
            tree,
            names,
            reading,
            entries: Vec::with_capacity(tree.tokens().len() / 4),
            aliases: HashMap::new(),
            objects: Vec::new(),
            anchors: HashMap::new(),
            meanings: HashMap::new(),
            follows_aliases: true,
            budget: 0,
            variable_keys: HashSet::new(),
            doubles: HashMap::new(),
        }
    }

    /// Lists under the same key are read in the same way. So an entry keeps its name if another one comes or goes.
    fn find_variable_keys(&mut self) {
        let tree = self.tree;
        let mut is_variable_key = self.names.variable_keys().clone();
        if is_variable_key.is_empty() && !tree.text().contains('=') {
            return;
        }
        let mut lists = HashMap::new();
        let mut aliases = Vec::new();
        let roots = tree.documents().iter().filter_map(|document| document.root);
        let mut open: Vec<_> = roots.map(|root| (root, self.no_text)).collect();
        while let Some((node, key)) = open.pop() {
            match tree.node(node).kind {
                Kind::Map => {
                    for (key, value) in tree.entries(node) {
                        if tree.node(value).kind != Kind::Scalar {
                            open.push((value, self.text_of_key(key)));
                        }
                    }
                }
                Kind::List => {
                    lists.insert(node, key);
                    if tree.children(node).any(|item| self.variable(item).is_some()) {
                        self.variable_keys.insert(key);
                    }
                    let inner = tree.children(node).filter(|item| tree.node(*item).kind != Kind::Scalar);
                    open.extend(inner.map(|item| (item, key)));
                }
                Kind::Alias => aliases.extend(tree.anchors().target(node).map(|target| (target, key))),
                Kind::Scalar => {}
            }
        }
        // a list that is used under another key has the same names there
        let pairs = aliases
            .iter()
            .filter_map(|(target, key)| Some([*lists.get(target)?, *key]));
        let mut pairs: Vec<_> = pairs.filter(|[written, used]| written != used).collect();
        is_variable_key.extend(&self.variable_keys);
        loop {
            let count = pairs.len();
            pairs.retain(|pair| {
                let is_found = pair.iter().any(|key| is_variable_key.contains(key));
                if is_found {
                    is_variable_key.extend(pair);
                    self.variable_keys.extend(pair);
                }
                !is_found
            });
            if pairs.len() == count {
                return;
            }
        }
    }

    fn read_documents(&mut self, care: Care) {
        const MOST_FROM_ALIASES: usize = 20_000;
        loop {
            self.entries.clear();
            self.aliases.clear();
            self.objects.clear();
            self.anchors.clear();
            self.doubles.clear();
            self.budget = MOST_FROM_ALIASES;
            for (path, root) in self.name_documents() {
                self.read_document(path, root, care);
            }
            if self.budget > 0 || !self.follows_aliases {
                break;
            }
            self.follows_aliases = false;
        }
        self.entries.sort_unstable_by_key(|entry| entry.path);
    }

    fn has_double_paths(&self) -> bool {
        let mut pairs = self.entries.iter().zip(self.entries.iter().skip(1));
        pairs.any(|(one, two)| one.path == two.path)
    }

    /// The only document has no name, others are known by their object or by their number.
    fn name_documents(&mut self) -> Vec<(PathId, NodeId)> {
        let roots: Vec<_> = self
            .tree
            .documents()
            .iter()
            .enumerate()
            .filter_map(|(number, document)| Some((number, document.root?)))
            .filter(|(_, root)| self.tree.node(*root).style != Style::Empty)
            .collect();
        let objects: Vec<_> = roots.iter().map(|(_, root)| self.object_name(*root)).collect();
        let mut named = Vec::with_capacity(roots.len());
        for ((number, root), object) in roots.iter().zip(&objects) {
            let is_unique = || objects.iter().filter(|other| *other == object).count() == 1;
            let name = match object {
                _ if roots.len() == 1 => DocumentName::Only,
                Some(object) if is_unique() => DocumentName::Object(*object),
                _ => DocumentName::Number(u32::try_from(number + 1).unwrap_or(u32::MAX)),
            };
            let path = self.names.add(WHOLE_FILE, Step::Document(name));
            self.objects.extend(object.map(|object| (path, object)));
            named.push((path, *root));
        }
        named
    }

    /// Kind and name of a Kubernetes object.
    fn object_name(&mut self, root: NodeId) -> Option<TextId> {
        let kind = self.single_value(root, "kind")?;
        let metadata = self.value_of(root, "metadata")?;
        let name = self.single_value(metadata, "name")?;
        Some(self.names.add_text(&format!("{kind}/{name}")))
    }

    /// The value of a key, with or without quotes around the key. The last one counts if it is there twice.
    fn value_of(&self, map: NodeId, wanted: &str) -> Option<NodeId> {
        let is_wanted = |key: NodeId| {
            let raw = self.tree.raw(self.tree.node(key).span);
            raw == wanted || raw.starts_with(['"', '\'']) && self.tree.value(key) == wanted
        };
        let entries = self.tree.entries(map).filter(|(key, _)| is_wanted(*key));
        entries.last().map(|(_, value)| value)
    }

    /// The text of a single value that is not empty.
    fn single_value(&self, map: NodeId, wanted: &str) -> Option<String> {
        let value = self.value_of(map, wanted)?;
        let text = (self.tree.node(value).kind == Kind::Scalar).then(|| self.tree.value(value))?;
        (!text.is_empty()).then(|| text.into_owned())
    }

    fn read_document(&mut self, path: PathId, root: NodeId, care: Care) {
        let mut open = vec![Open {
            node: root,
            path,
            key: None,
            position: 0,
            origin: None,
            is_merged: false,
        }];
        while let Some(next) = open.pop() {
            if next.origin.is_some() {
                let Some(left) = self.budget.checked_sub(1).filter(|left| *left > 0) else {
                    self.budget = 0;
                    return;
                };
                self.budget = left;
            }
            let node = self.tree.node(next.node);
            if node.anchor.is_some() {
                self.anchors
                    .entry(next.node)
                    .or_insert(next.origin.unwrap_or(next.path));
            }
            if let Some((target, origin)) = self.target(next.node) {
                if next.origin.is_none() {
                    let content = self.content(next.node);
                    self.aliases.insert(next.path, self.entry(next, content, true, 0));
                }
                let key = self.key_of(target);
                open.push(Open {
                    node: target,
                    key,
                    origin: Some(origin),
                    ..next
                });
                continue;
            }
            let first = open.len();
            match node.kind {
                Kind::Map => self.read_map(next, &mut open, care),
                Kind::List => self.read_list(next, &mut open),
                Kind::Scalar | Kind::Alias => {}
            }
            let is_value = open.len() == first && self.tree.children(next.node).next().is_none();
            let content = self.content(next.node);
            self.entries.push(self.entry(next, content, is_value, 0));
            // the last one is read first
            if let Some(added) = open.get_mut(first..) {
                added.reverse();
            }
        }
    }

    fn entry(&self, from: Open, (content, written): (Content, TextId), is_value: bool, target: u64) -> Entry {
        let node = self.tree.node(from.node);
        let key = from.key.map(|key| self.tree.node(key).outer());
        Entry {
            path: from.path,
            content,
            written,
            is_value,
            span: Span {
                start: key.map_or(node.outer_start, |key| key.start),
                end: key.map_or(node.span.end, |key| key.end.max(node.span.end)),
            },
            value_start: node.outer_start,
            position: from.position,
            origin: from.origin,
            is_merged: from.is_merged,
            target,
        }
    }

    /// The node behind an alias and the place where it is written.
    fn target(&self, alias: NodeId) -> Option<(NodeId, PathId)> {
        if self.tree.node(alias).kind != Kind::Alias || !self.follows_aliases {
            return None;
        }
        let target = self.tree.anchors().target(alias)?;
        Some((target, *self.anchors.get(&target)?))
    }

    /// The key before a value in a map.
    fn key_of(&self, value: NodeId) -> Option<NodeId> {
        let parent = self.tree.parent(value)?;
        let mut entries = self.tree.entries(parent);
        entries.find(|(_, candidate)| *candidate == value).map(|(key, _)| key)
    }

    /// What a program reads at a node, and the value as it is written.
    fn content(&mut self, node: NodeId) -> (Content, TextId) {
        const TEXT: &str = "tag:yaml.org,2002:str";
        let (kind, has_tag) = (self.tree.node(node).kind, self.tree.node(node).tag.is_some());
        let tag = if has_tag { self.tree.explicit_tag(node) } else { None };
        let tag = tag.filter(|tag| tag != "!" && tag != TEXT);
        let shape = match kind {
            Kind::Map => Shape::Map,
            Kind::List => Shape::List,
            Kind::Scalar => Shape::Single,
            Kind::Alias => Shape::Alias,
        };
        let (form, text, written) = match shape {
            Shape::Single => {
                let value = self.tree.value(node);
                let (form, other) = if self.tree.node(node).is_plain() {
                    one_spelling(&value)
                } else {
                    (Form::Text, None)
                };
                // null has several words that all mean the same
                if form == Form::Null {
                    (form, self.no_text, self.no_text)
                } else {
                    let written = self.names.add_text(&value);
                    (
                        form,
                        other.map_or(written, |other| self.names.add_text(&other)),
                        written,
                    )
                }
            }
            Shape::Alias => {
                let name = self.names.add_text(&format!("*{}", self.tree.alias(node)));
                (Form::Text, name, name)
            }
            _ => (Form::Text, self.no_text, self.no_text),
        };
        let content = Content {
            shape,
            form,
            tag: tag.map(|tag| self.names.add_text(&tag)),
            text,
        };
        (content, written)
    }

    fn text_of_key(&mut self, key: NodeId) -> TextId {
        let text = match self.tree.node(key).kind {
            Kind::Scalar => self.tree.value(key),
            _ => self.tree.raw(self.tree.node(key).span).into(),
        };
        self.names.add_text(&text)
    }

    fn step_of_key(&mut self, key: NodeId) -> Step {
        Step::Key(self.text_of_key(key))
    }

    fn read_map(&mut self, map: Open, open: &mut Vec<Open>, care: Care) {
        let tree = self.tree;
        let first = open.len();
        let mut merged = Vec::new();
        // how often each key is still to come, and how often it was there
        let mut counts: HashMap<Step, (u32, u32)> = HashMap::new();
        if care == Care::DoubleKeys {
            for (key, _) in tree.entries(map.node) {
                counts.entry(self.step_of_key(key)).or_default().0 += 1;
            }
        }
        for (position, (key, value)) in tree.entries(map.node).enumerate() {
            let step = self.step_of_key(key);
            let mut path = self.names.add(map.path, step);
            if let Some((left, number)) = counts.get_mut(&step) {
                (*left, *number) = (left.saturating_sub(1), *number + 1);
                if *left > 0 {
                    path = self.names.add(path, Step::Again(*number));
                }
            }
            let child = Open {
                node: value,
                path,
                key: Some(key),
                position: u32::try_from(position).unwrap_or(u32::MAX),
                origin: map.origin.map(|origin| self.names.add(origin, step)),
                is_merged: map.is_merged,
            };
            let may_merge = tree.raw(tree.node(key).span) == "<<" || tree.node(key).tag.is_some();
            if may_merge && tree.is_merge_key(key) && self.follows_aliases {
                merged.push(child);
            } else {
                open.push(child);
            }
        }
        if merged.is_empty() {
            return;
        }
        let mut known: HashSet<PathId> = open.iter().skip(first).map(|child| child.path).collect();
        for merge in merged {
            self.add_merge_key(merge);
            self.read_merged(map, merge, &mut known, open);
        }
    }

    /// The merge key itself is one entry with what is written behind it.
    fn add_merge_key(&mut self, merge: Open) {
        let tree = self.tree;
        let raw = self.names.add_text(tree.raw(tree.node(merge.node).span));
        let content = Content {
            shape: Shape::Alias,
            form: Form::Merge,
            tag: None,
            text: raw,
        };
        let target = self.meaning(merge.node);
        self.entries.push(self.entry(merge, (content, raw), true, target));
    }

    /// Everything at a node and behind its aliases as one number.
    fn meaning(&mut self, node: NodeId) -> u64 {
        let tree = self.tree;
        let mut started = HashSet::new();
        let mut open = vec![node];
        while let Some(next) = open.last().copied() {
            let inner: Vec<_> = match tree.node(next).kind {
                Kind::Alias => tree.anchors().target(next).into_iter().collect(),
                _ => tree.children(next).collect(),
            };
            // an alias can lead back to the part around it
            if !self.meanings.contains_key(&next) && started.insert(next) {
                open.extend(inner.iter().filter(|inner| !started.contains(inner)));
                continue;
            }
            open.pop();
            if self.meanings.contains_key(&next) {
                continue;
            }
            let hasher = self.reading.hasher;
            let of = |node: &NodeId| self.meanings.get(node).copied().unwrap_or_default();
            let meaning = match tree.node(next).kind {
                Kind::Alias => inner.first().map(of).unwrap_or_default(),
                Kind::List => hasher.hash_one(inner.iter().map(of).collect::<Vec<_>>()),
                Kind::Map => {
                    let entries = tree.entries(next);
                    let entries = entries.map(|(key, value)| hasher.hash_one((of(&key), of(&value))));
                    hasher.hash_one(entries.fold(1_u64, u64::wrapping_add))
                }
                Kind::Scalar => {
                    let (content, _) = self.content(next);
                    hasher.hash_one(content)
                }
            };
            self.meanings.insert(next, meaning.max(1));
        }
        self.meanings.get(&node).copied().unwrap_or(1)
    }

    /// Adds the entries that a map takes over, the first source wins.
    fn read_merged(&mut self, map: Open, merge: Open, known: &mut HashSet<PathId>, open: &mut Vec<Open>) {
        let tree = self.tree;
        let mut visited = HashSet::new();
        let mut sources = vec![(merge.node, merge.origin.unwrap_or(merge.path))];
        while let Some((source, written)) = sources.pop() {
            let (source, written) = self.target(source).unwrap_or((source, written));
            if !visited.insert(source) {
                continue;
            }
            match tree.node(source).kind {
                Kind::List => {
                    let items: Vec<_> = tree.children(source).collect();
                    for (number, item) in items.into_iter().enumerate().rev() {
                        let step = Step::Number(u32::try_from(number).unwrap_or(u32::MAX));
                        sources.push((item, self.names.add(written, step)));
                    }
                }
                Kind::Map => {
                    for (position, (key, value)) in tree.entries(source).enumerate() {
                        let step = self.step_of_key(key);
                        let origin = self.names.add(written, step);
                        if tree.is_merge_key(key) {
                            sources.push((value, origin));
                            continue;
                        }
                        let path = self.names.add(map.path, step);
                        if known.insert(path) {
                            open.push(Open {
                                node: value,
                                path,
                                key: Some(key),
                                position: u32::try_from(position).unwrap_or(u32::MAX),
                                origin: Some(origin),
                                is_merged: true,
                            });
                        }
                    }
                }
                Kind::Scalar | Kind::Alias => {}
            }
        }
    }

    /// An entry of a list is known by its name or its id, otherwise by its number.
    fn read_list(&mut self, list: Open, open: &mut Vec<Open>) {
        let tree = self.tree;
        let mut known = HashSet::new();
        let key = self.names.key_above(list.path).unwrap_or(self.no_text);
        let has_variables = self.variable_keys.contains(&key) || self.names.variable_keys().contains(&key);
        if !has_variables && tree.children(list.node).any(|item| self.lonely_name(item).is_some()) {
            self.names.add_numbered_key(key);
        }
        for (number, item) in tree.children(list.node).enumerate() {
            let position = u32::try_from(number).unwrap_or(u32::MAX);
            let named = self.name_of(item, has_variables);
            let step = named
                .filter(|step| known.insert(*step))
                .unwrap_or(Step::Number(position));
            if let Some(named) = named.filter(|named| *named != step) {
                let [named, other] = [named, step].map(|step| self.names.add(list.path, step));
                self.doubles.entry(named).or_default().push(other);
            }
            open.push(Open {
                node: item,
                path: self.names.add(list.path, step),
                key: None,
                position,
                origin: list.origin.map(|origin| self.names.add(origin, step)),
                is_merged: list.is_merged,
            });
        }
    }

    fn name_of(&mut self, item: NodeId, has_variables: bool) -> Option<Step> {
        match self.tree.node(item).kind {
            Kind::Map => {
                let named = [(Field::Name, "name"), (Field::Id, "id")];
                let (field, name) = named
                    .into_iter()
                    .find_map(|(field, key)| Some((field, self.single_value(item, key)?)))?;
                Some(Step::Entry(field, self.names.add_text(&name)))
            }
            Kind::Scalar if has_variables => {
                let name = self.variable(item).or_else(|| self.lonely_name(item))?;
                Some(Step::Entry(Field::Variable, self.names.add_text(&name)))
            }
            Kind::Scalar | Kind::List | Kind::Alias => None,
        }
    }

    /// Where `PORT=80` can stand, a lonely `HOST` is a name too: its value comes from outside.
    fn lonely_name(&self, item: NodeId) -> Option<Cow<'run, str>> {
        if self.tree.node(item).kind != Kind::Scalar {
            return None;
        }
        let value = self.tree.value(item);
        let is_option = value.starts_with('-');
        let is_mark = |character: char| matches!(character, '_' | '-') || is_option && character == '.';
        let is_name = value.starts_with(|first: char| first.is_ascii_alphabetic() || is_mark(first))
            && value.contains(|character: char| character.is_ascii_alphanumeric())
            && !value.contains(|character: char| !character.is_ascii_alphanumeric() && !is_mark(character));
        is_name.then_some(value)
    }

    /// The part before the first `=` of a text such as `PORT=80`.
    fn variable(&self, item: NodeId) -> Option<Cow<'run, str>> {
        const LONGEST: usize = 200;
        if self.tree.node(item).kind != Kind::Scalar || !self.tree.raw(self.tree.node(item).span).contains('=') {
            return None;
        }
        let value = self.tree.value(item);
        let (name, _) = value.split_once('=')?;
        let is_special = |character: char| character.is_whitespace() || "\"'{}[]()$".contains(character);
        (!name.is_empty() && name.len() <= LONGEST && !name.contains(is_special)).then(|| name.to_string().into())
    }

    /// A comment behind a value belongs to it, a comment on its own line belongs to what comes next.
    fn add_comments(&mut self) {
        let written = |entry: &&Entry| entry.origin.is_none();
        let mut places: Vec<_> = self.entries.iter().filter(written).copied().collect();
        // of two entries with the same start the outer one is first
        places.sort_by_key(|entry| (entry.span.start, std::cmp::Reverse(entry.span.end)));
        let mut found: HashMap<PathId, (String, Span)> = HashMap::new();
        for comment in self.tree.comments() {
            let after = places.partition_point(|entry| entry.span.start <= comment.span.start);
            let before = || after.checked_sub(1).and_then(|last| places.get(last));
            let owner = if comment.has_own_line {
                places.get(after).or_else(|| places.first())
            } else {
                before().or_else(|| places.first())
            };
            let Some(owner) = owner else {
                continue;
            };
            let text = self.tree.raw(comment.span);
            found
                .entry(owner.path)
                .and_modify(|(all, span)| {
                    all.push('\n');
                    all.push_str(text);
                    span.end = comment.span.end;
                })
                .or_insert_with(|| (text.to_string(), comment.span));
        }
        for (owner, (text, span)) in found {
            let content = Content {
                shape: Shape::Comment,
                form: Form::Text,
                tag: None,
                text: self.names.add_text(&text),
            };
            self.entries.push(Entry {
                path: self.names.add(owner, Step::Comment),
                content,
                written: content.text,
                is_value: true,
                span,
                value_start: span.start,
                position: 0,
                origin: None,
                is_merged: false,
                target: 0,
            });
        }
        self.entries.sort_unstable_by_key(|entry| entry.path);
    }
}

/// A place that two versions do not share in the same way.
#[derive(Clone, Copy, Debug)]
pub(super) struct Difference<'all> {
    pub(super) path: PathId,
    pub(super) old: Option<&'all Entry>,
    pub(super) new: Option<&'all Entry>,
}

/// Two versions with everything that is different between them.
#[derive(Debug)]
pub(super) struct Compared<'all> {
    pub(super) old: Option<&'all Snapshot>,
    pub(super) new: Option<&'all Snapshot>,
    pub(super) differences: Vec<Difference<'all>>,
}

impl<'all> Compared<'all> {
    pub(super) fn new(old: Option<&'all Snapshot>, new: Option<&'all Snapshot>) -> Compared<'all> {
        let differences = differences(old, new);
        Compared { old, new, differences }
    }
}

/// Everything that is different between two versions. A missing file has no places.
pub(super) fn differences<'all>(old: Option<&'all Snapshot>, new: Option<&'all Snapshot>) -> Vec<Difference<'all>> {
    let mut found = Vec::new();
    let mut old = old.map_or(&[][..], Snapshot::entries).iter().peekable();
    let mut new = new.map_or(&[][..], Snapshot::entries).iter().peekable();
    loop {
        let order = match (old.peek(), new.peek()) {
            (None, None) => return found,
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (Some(old), Some(new)) => old.path.cmp(&new.path),
        };
        let old = if order.is_le() { old.next() } else { None };
        let new = if order.is_ge() { new.next() } else { None };
        let is_same = old.zip(new).is_some_and(|(old, new)| old.is_same(new));
        if let Some(entry) = old.or(new).filter(|_| !is_same) {
            found.push(Difference {
                path: entry.path,
                old,
                new,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_that_every_program_reads_as_the_same_have_one_spelling() {
        for (one, two) in [
            ("False", "false"),
            ("TRUE", "true"),
            ("1.0", "1.00"),
            ("+1.50", "1.5"),
            (".5", "0.50"),
            ("1.5e+3", "1500.0"),
            ("0x1F", "31"),
            ("+3", "3"),
            (".inf", ".INF"),
            (".nan", ".NaN"),
        ] {
            assert_eq!(one_spelling(one), one_spelling(two), "{one} {two}");
        }
        for (one, two) in [
            ("1", "1.0"),
            ("-0.0", "0.0"),
            ("010", "10"),
            ("010", "8"),
            ("yes", "true"),
            ("Yes", "yes"),
            ("1_000", "1000"),
            ("1e3", "1000.0"),
            ("1.1", "1.10000000000000000001"),
            ("-.inf", ".inf"),
        ] {
            let full = |word: &str| {
                let (form, other) = one_spelling(word);
                (form, other.unwrap_or_else(|| word.to_string()))
            };
            assert_ne!(full(one), full(two), "{one} {two}");
        }
    }
}
