//! What a text means: its values with aliases and merge keys resolved.

use crate::problem::{Problem, Result};
use crate::reader::{Form, Meaning, read};
use crate::text::excerpt;
use crate::tree::{Kind, NodeId, Tree, Visit};
use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

/// Merge keys can make a file grow without end.
const MOST_MERGED_ENTRIES: usize = 1_000_000;

/// The start of the tags that every program knows.
pub(super) const COMMON_TAG: &str = "tag:yaml.org,2002:";

/// The place of a value in [`Data`].
pub(super) type ValueId = usize;

/// One value with everything that decides its meaning.
#[derive(Clone, Debug)]
pub(super) struct Value<'tree> {
    /// Where it is written, `None` for a file without a value.
    pub(super) node: Option<NodeId>,
    pub(super) kind: Kind,
    pub(super) text: Cow<'tree, str>,
    /// It has no quotes and no tag.
    pub(super) is_plain: bool,
    /// The tag that is written there.
    pub(super) tag: Option<String>,
    pub(super) entries: Vec<(ValueId, ValueId)>,
    pub(super) items: Vec<ValueId>,
    /// Equal for two values of one text exactly if they mean the same.
    pub(super) meaning: usize,
}

/// What a value means, without the way it is written. Maps and lists hold the numbers of other meanings.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum Shape {
    Text(String),
    /// Text for some programs and something else for others.
    Ambiguous(String),
    Null,
    Boolean(bool),
    Integer(String),
    Decimal(String),
    Date(String),
    Tagged(String, String),
    Map(Option<String>, Vec<(usize, usize)>),
    List(Option<String>, Vec<usize>),
}

/// The meaning of all documents of one text.
#[derive(Clone, Debug)]
pub struct Data<'tree> {
    pub(super) tree: &'tree Tree<'tree>,
    pub(super) documents: Vec<ValueId>,
    pub(super) values: Vec<Value<'tree>>,
    /// Each meaning once, after those that it holds.
    pub(super) shapes: Vec<Rc<Shape>>,
    pub(super) meanings: HashMap<Rc<Shape>, usize>,
}

/// A map or a list whose end has not come yet.
struct Open {
    node: NodeId,
    items: Vec<ValueId>,
    entries: Vec<(ValueId, ValueId)>,
    /// The key whose value has not come yet.
    key: Option<(NodeId, ValueId)>,
    /// The maps behind merge keys.
    merged: Vec<ValueId>,
    /// The meaning of each key.
    keys: HashMap<usize, ()>,
}

impl<'tree> Data<'tree> {
    /// Works out what a text means. A text without any value counts as null.
    ///
    /// Refused are texts with a mistake, templates, a key that is there twice, aliases without an anchor, and anchors
    /// that contain themselves.
    pub fn read(tree: &'tree Tree<'tree>) -> Result<Data<'tree>> {
        if let Some(problem) = tree.problems().first() {
            return Err(problem.clone());
        }
        if tree.is_template() {
            let message = "this is a template, so nobody knows what it means before it has run";
            return Err(Problem::new("template", message, "compare what it produces"));
        }
        let mut collector = Collector {
            data: Data {
                tree,
                documents: Vec::new(),
                values: Vec::new(),
                shapes: Vec::new(),
                meanings: HashMap::new(),
            },
            anchored: HashMap::new(),
            merged_entries: 0,
        };
        if let Some(problem) = tree.double_key_problems().into_iter().next() {
            return Err(problem);
        }
        for root in tree.documents().iter().filter_map(|document| document.root) {
            let value = collector.read_document(root)?;
            collector.data.documents.push(value);
        }
        if collector.data.documents.is_empty() {
            let value = collector.add(
                Value {
                    node: None,
                    kind: Kind::Scalar,
                    text: Cow::Borrowed(""),
                    is_plain: true,
                    tag: None,
                    entries: Vec::new(),
                    items: Vec::new(),
                    meaning: 0,
                },
                Shape::Null,
            );
            collector.data.documents.push(value);
        }
        Ok(collector.data)
    }

    /// A value of this text, the numbers come from the text itself.
    #[expect(
        clippy::indexing_slicing,
        reason = "only Collector::add makes a ValueId, after it has added the value"
    )]
    pub(super) fn value(&self, id: ValueId) -> &Value<'tree> {
        &self.values[id]
    }

    pub(super) fn meaning(&self, id: ValueId) -> usize {
        self.value(id).meaning
    }
}

struct Collector<'tree> {
    data: Data<'tree>,
    /// The values with an anchor that are complete.
    anchored: HashMap<NodeId, ValueId>,
    merged_entries: usize,
}

impl<'tree> Collector<'tree> {
    fn add(&mut self, mut value: Value<'tree>, shape: Shape) -> ValueId {
        let next = self.data.shapes.len();
        let shape = Rc::new(shape);
        value.meaning = *self.data.meanings.entry(Rc::clone(&shape)).or_insert(next);
        if value.meaning == next {
            self.data.shapes.push(shape);
        }
        self.data.values.push(value);
        self.data.values.len() - 1
    }

    fn read_document(&mut self, root: NodeId) -> Result<ValueId> {
        let tree = self.data.tree;
        let mut open: Vec<Open> = Vec::new();
        let mut last = 0;
        for visit in tree.walk(root) {
            let (id, value) = match visit {
                Visit::Enter(id) if tree.node(id).is_collection() => {
                    open.push(Open {
                        node: id,
                        items: Vec::new(),
                        entries: Vec::new(),
                        key: None,
                        merged: Vec::new(),
                        keys: HashMap::new(),
                    });
                    continue;
                }
                Visit::Enter(id) if tree.node(id).kind == Kind::Alias => (id, self.behind_alias(id)?),
                Visit::Enter(id) => (id, self.add_scalar(id)),
                Visit::Leave(id) => match open.pop() {
                    Some(collection) => (id, self.close(collection)?),
                    None => continue,
                },
            };
            if tree.node(id).anchor.is_some() {
                self.anchored.insert(id, value);
            }
            last = value;
            if let Some(around) = open.last_mut() {
                self.put(around, id, value)?;
            }
        }
        Ok(last)
    }

    fn behind_alias(&self, alias: NodeId) -> Result<ValueId> {
        let tree = self.data.tree;
        let target = tree.resolve(alias)?;
        self.anchored.get(&target).copied().ok_or_else(|| {
            let name = excerpt(tree.alias(alias));
            let message = format!("the anchor {name} contains itself, such values cannot be compared");
            Problem::new("endless-alias", message, "").at(tree.place(tree.node(target).outer_start))
        })
    }

    /// Puts a complete value into the map or the list around it.
    fn put(&self, around: &mut Open, id: NodeId, value: ValueId) -> Result<()> {
        let tree = self.data.tree;
        if tree.node(around.node).kind == Kind::List {
            around.items.push(value);
            return Ok(());
        }
        let Some((key_node, key)) = around.key.take() else {
            around.key = Some((id, value));
            return Ok(());
        };
        if tree.is_merge_key(key_node)
            && let Some(sources) = self.merge_sources(value)
        {
            around.merged.extend(sources);
            return Ok(());
        }
        if around.keys.insert(self.data.meaning(key), ()).is_some() {
            let message = format!("the key {} is there twice", self.data.show(key));
            let place = tree.place(tree.node(key_node).span.start);
            return Err(Problem::new("double-key", message, "remove one of them").at(place));
        }
        around.entries.push((key, value));
        Ok(())
    }

    /// The maps behind `<<`. `None` if this is a normal key.
    fn merge_sources(&self, id: ValueId) -> Option<Vec<ValueId>> {
        let value = self.data.value(id);
        match value.kind {
            Kind::Map => Some(vec![id]),
            Kind::List => {
                let is_map = |item: &ValueId| self.data.value(*item).kind == Kind::Map;
                value.items.iter().all(is_map).then(|| value.items.clone())
            }
            Kind::Scalar | Kind::Alias => None,
        }
    }

    fn close(&mut self, mut collection: Open) -> Result<ValueId> {
        let tree = self.data.tree;
        for source in std::mem::take(&mut collection.merged) {
            for (key, value) in &self.data.value(source).entries {
                self.merged_entries += 1;
                if self.merged_entries > MOST_MERGED_ENTRIES {
                    let message = format!(
                        "the merge keys (<<) give more than {MOST_MERGED_ENTRIES} values, the file is too large to compare"
                    );
                    let place = tree.place(tree.node(collection.node).span.start);
                    return Err(Problem::new("too-large", message, "").at(place));
                }
                if collection.keys.insert(self.data.meaning(*key), ()).is_none() {
                    collection.entries.push((*key, *value));
                }
            }
        }
        let kind = tree.node(collection.node).kind;
        let tag = tree.explicit_tag(collection.node).filter(|tag| tag != "!");
        let common = tag.as_deref().and_then(|tag| tag.strip_prefix(COMMON_TAG));
        let tag = if matches!((kind, common), (Kind::Map, Some("map")) | (Kind::List, Some("seq"))) {
            None
        } else {
            tag
        };
        let shape = if kind == Kind::Map {
            let meaning = |(key, value): &(ValueId, ValueId)| (self.data.meaning(*key), self.data.meaning(*value));
            let mut entries: Vec<_> = collection.entries.iter().map(meaning).collect();
            entries.sort_unstable();
            Shape::Map(tag.clone(), entries)
        } else {
            let items = collection.items.iter().map(|item| self.data.meaning(*item));
            Shape::List(tag.clone(), items.collect())
        };
        let value = Value {
            node: Some(collection.node),
            kind,
            text: Cow::Borrowed(""),
            is_plain: false,
            tag,
            entries: collection.entries,
            items: collection.items,
            meaning: 0,
        };
        Ok(self.add(value, shape))
    }

    fn add_scalar(&mut self, id: NodeId) -> ValueId {
        let tree = self.data.tree;
        let text = tree.value(id);
        let is_plain = tree.node(id).is_plain();
        let tag = tree.explicit_tag(id).filter(|tag| tag != "!");
        let shape = match &tag {
            Some(tag) => with_tag(tag, &text),
            None if is_plain => without_quotes(&text),
            None => Shape::Text(text.to_string()),
        };
        let value = Value {
            node: Some(id),
            kind: Kind::Scalar,
            text,
            is_plain,
            tag,
            entries: Vec::new(),
            items: Vec::new(),
            meaning: 0,
        };
        self.add(value, shape)
    }
}

/// What programs make of a word without quotes. Forms that only few programs know count as text.
fn without_quotes(text: &str) -> Shape {
    let reading = read(text);
    let ambiguous = || Shape::Ambiguous(text.strip_prefix('+').unwrap_or(text).to_string());
    if reading.is_rare {
        return Shape::Text(text.to_string());
    }
    match (reading.yaml11, reading.yaml12) {
        (Meaning::Text, Meaning::Text) => Shape::Text(text.to_string()),
        (Meaning::Date, _) => Shape::Date(text.to_string()),
        (Meaning::Null, Meaning::Null) => Shape::Null,
        (Meaning::Boolean(one), Meaning::Boolean(two)) if one == two => Shape::Boolean(one),
        (Meaning::Integer(Some(one)), Meaning::Integer(Some(two))) if one == two => Shape::Integer(one.to_string()),
        (Meaning::Integer(None), Meaning::Integer(None)) => Shape::Integer(large_integer(text)),
        (Meaning::Float(number), Meaning::Float(_)) => Shape::Decimal(decimal(text, number)),
        _ => ambiguous(),
    }
}

fn with_tag(tag: &str, text: &str) -> Shape {
    let tagged = || Shape::Tagged(tag.to_string(), text.to_string());
    let reading = read(text);
    let meanings = [reading.yaml12, reading.yaml11];
    let meaning = meanings.into_iter().find(|meaning| meaning.tag() == tag);
    match (tag.strip_prefix(COMMON_TAG), meaning) {
        (Some("str"), _) => Shape::Text(text.to_string()),
        (Some("null"), _) => Shape::Null,
        (Some("binary"), _) => Shape::Tagged(tag.to_string(), text.split_whitespace().collect()),
        (_, Some(Meaning::Boolean(value))) => Shape::Boolean(value),
        (_, Some(Meaning::Integer(Some(number)))) => Shape::Integer(number.to_string()),
        (_, Some(Meaning::Integer(None))) => Shape::Integer(large_integer(text)),
        (_, Some(Meaning::Float(number))) => Shape::Decimal(decimal(text, number)),
        (_, Some(Meaning::Date)) => Shape::Date(text.to_string()),
        (Some("float"), None) if reading.form == Form::Integer => Shape::Decimal(decimal(text, 0.0)),
        _ => tagged(),
    }
}

/// A number with more than 128 bits.
fn large_integer(text: &str) -> String {
    let small = text.to_ascii_lowercase().replace('_', "");
    small.strip_prefix('+').map(String::from).unwrap_or(small)
}

/// All digits and the exponent in one form, so that large numbers are not rounded.
fn decimal(text: &str, number: f64) -> String {
    let plain = text.replace('_', "");
    if !plain.contains(|letter: char| letter.is_ascii_digit()) || plain.contains(':') {
        return number.to_string();
    }
    let sign = if plain.starts_with('-') { "-" } else { "" };
    let unsigned = plain.trim_start_matches(['-', '+']);
    let (number, exponent) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
    let (whole, part) = number.split_once('.').unwrap_or((number, ""));
    let Ok(exponent) = exponent.parse::<i64>() else {
        return plain.to_ascii_lowercase();
    };
    let digits = format!("{whole}{part}");
    let digits = digits.trim_start_matches('0');
    let short = digits.trim_end_matches('0');
    if short.is_empty() {
        return format!("{sign}0");
    }
    let moved = i64::try_from(digits.len() - short.len()).unwrap_or(0) - i64::try_from(part.len()).unwrap_or(0);
    format!("{sign}{short}e{}", exponent.saturating_add(moved))
}
