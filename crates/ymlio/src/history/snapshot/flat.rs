//! Turns the tree of a file into a flat list of places.

use super::spelling::{form_in_toml, one_spelling};
use super::{Content, Entry, Reading, Shape};
use crate::history::names::{DocumentName, Field, Names, PathId, Step, TextId, WHOLE_FILE};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;
use ymlio_core::reader::Form;
use ymlio_core::{Kind, NodeId, Span, Style, Tree};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Care {
    Usual,
    /// A key appears twice, so each key has to be remembered.
    DoubleKeys,
}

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
pub(super) struct Flat<'run, 'text> {
    tree: &'run Tree<'text>,
    names: &'run mut Names,
    reading: Reading<'run>,
    pub(super) entries: Vec<Entry>,
    pub(super) aliases: HashMap<PathId, Entry>,
    pub(super) objects: Vec<(PathId, TextId)>,
    /// Where the nodes with an anchor are written.
    anchors: HashMap<NodeId, PathId>,
    /// A table of TOML is not one part of the text, so its lines are looked up here.
    tables: HashMap<NodeId, Span>,
    /// A hash of everything at a node.
    meanings: HashMap<NodeId, u64>,
    pub(super) follows_aliases: bool,
    /// How many more places may come from aliases.
    budget: usize,
    pub(super) variable_keys: HashSet<TextId>,
    pub(super) doubles: HashMap<PathId, Vec<PathId>>,
    no_text: TextId,
}

impl<'run, 'text> Flat<'run, 'text> {
    pub(super) fn new(tree: &'run Tree<'text>, names: &'run mut Names, reading: Reading<'run>) -> Flat<'run, 'text> {
        Flat {
            no_text: names.add_text(""),
            tree,
            names,
            reading,
            entries: Vec::with_capacity(tree.tokens().len() / 4),
            aliases: HashMap::new(),
            objects: Vec::new(),
            anchors: HashMap::new(),
            tables: tree.table_spans(),
            meanings: HashMap::new(),
            follows_aliases: true,
            budget: 0,
            variable_keys: HashSet::new(),
            doubles: HashMap::new(),
        }
    }

    /// Lists under the same key are read in the same way. So an entry keeps its name if another one comes or goes.
    pub(super) fn find_variable_keys(&mut self) {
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

    pub(super) fn read_documents(&mut self, care: Care) {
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

    pub(super) fn has_double_paths(&self) -> bool {
        let mut pairs = self.entries.iter().zip(self.entries.iter().skip(1));
        pairs.any(|(one, two)| one.path == two.path)
    }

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

    /// The key can have quotes. If it appears twice, the last one counts.
    fn value_of(&self, map: NodeId, wanted: &str) -> Option<NodeId> {
        let is_wanted = |key: NodeId| {
            let raw = self.tree.raw(self.tree.node(key).span);
            raw == wanted || raw.starts_with(['"', '\'']) && self.tree.value(key) == wanted
        };
        let entries = self.tree.entries(map).filter(|(key, _)| is_wanted(*key));
        entries.last().map(|(_, value)| value)
    }

    /// `None` if it is empty.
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
            if self.tree.is_list_of_blocks(next.node) {
                self.names.add_repeated_block(next.path);
            }
            let is_first_block = self.tree.is_block(next.node) && self.names.add_single_block(next.path);
            match node.kind {
                Kind::Map if is_first_block => self.read_list(next, &[next.node], &mut open),
                Kind::Map => self.read_map(next, &mut open, care),
                Kind::List => {
                    let items: Vec<_> = self.tree.children(next.node).collect();
                    self.read_list(next, &items, &mut open);
                }
                Kind::Scalar | Kind::Alias => {}
            }
            let is_value = open.len() == first && self.tree.children(next.node).next().is_none();
            let mut content = self.content(next.node);
            if is_first_block {
                content.0.shape = Shape::List;
            }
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
        let span = Span {
            start: key.map_or(node.outer_start, |key| key.start),
            end: key.map_or(node.span.end, |key| key.end.max(node.span.end)),
        };
        let table = self.tables.get(&from.node);
        Entry {
            path: from.path,
            content,
            written,
            is_value,
            span: table.copied().unwrap_or(span),
            value_start: table.map_or(node.outer_start, |table| table.start),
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
                let expression = self.tree.meaning_of_expression(node);
                let (form, other) = if expression.is_some() {
                    (Form::Text, expression)
                } else if let Some(meaning) = self.tree.meaning_in_toml(node) {
                    (form_in_toml(meaning), self.tree.one_spelling_in_toml(node))
                } else if self.tree.is_settings() {
                    (Form::Text, self.tree.one_spelling_in_settings(node))
                } else if self.tree.node(node).is_plain() {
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

    /// The merge key itself is one entry with what is written after it.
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

    /// A hash of everything at a node and behind its aliases.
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
                    let entries = tree.entries(next).map(|(key, value)| {
                        // `<<` and `!!merge <<` are the same key
                        let key = if tree.is_merge_key(key) { 0 } else { of(&key) };
                        hasher.hash_one((key, of(&value)))
                    });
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

    fn read_list(&mut self, list: Open, items: &[NodeId], open: &mut Vec<Open>) {
        let mut known = HashSet::new();
        let key = self.names.key_above(list.path).unwrap_or(self.no_text);
        let may_have_variables = !self.tree.is_toml();
        let has_variables =
            may_have_variables && (self.variable_keys.contains(&key) || self.names.variable_keys().contains(&key));
        if may_have_variables && !has_variables && items.iter().any(|item| self.lonely_name(*item).is_some()) {
            self.names.add_numbered_key(key);
        }
        for (number, item) in items.iter().copied().enumerate() {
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

    /// Where `PORT=80` can be, `HOST` alone is a name too: its value comes from outside.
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

    /// A comment after a value belongs to it, a comment on its own line belongs to what comes next.
    pub(super) fn add_comments(&mut self) {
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
