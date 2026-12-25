//! The data of a text, with aliases and merge keys resolved.

use crate::double_keys::DoubleKey;
use crate::problem::{Problem, Result};
use crate::reader::{Form, Meaning, read};
use crate::settings;
use crate::text::{excerpt, shown_name};
use crate::toml::meaning_in_json;
use crate::tree::{Kind, NodeId, Tree, Visit};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Nested merge keys can grow without limit.
const MOST_MERGED_ENTRIES: usize = 1_000_000;

pub(super) const COMMON_TAG: &str = "tag:yaml.org,2002:";

/// The index of a value in [`Data`].
pub(super) type ValueId = usize;

#[derive(Clone, Debug)]
pub(super) struct Value<'tree> {
    /// `None` for a file without a value.
    pub(super) node: Option<NodeId>,
    pub(super) kind: Kind,
    pub(super) text: Cow<'tree, str>,
    /// Unquoted and without a tag.
    pub(super) is_plain: bool,
    pub(super) tag: Option<String>,
    pub(super) entries: Vec<(ValueId, ValueId)>,
    pub(super) items: Vec<ValueId>,
    /// Two values of one text have the same number if their data is the same.
    pub(super) meaning: usize,
}

/// The data of a value without its style. Collections refer to other meanings by number.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum Shape {
    Text(String),
    /// Text for some programs, something else for others.
    Ambiguous(String),
    Null,
    Boolean(bool),
    Integer(String),
    Decimal(String),
    Date(String),
    Tagged(String, String),
    /// Such as `var.x` in HCL.
    Expression(String),
    Map(Option<String>, Vec<(usize, usize)>),
    List(Option<String>, Vec<usize>),
    /// The name of a section, because a key beside it can have the same name.
    Section(String),
}

/// The data of all documents of a text.
#[derive(Clone, Debug)]
pub struct Data<'tree> {
    pub(super) tree: &'tree Tree<'tree>,
    pub(super) documents: Vec<ValueId>,
    pub(super) values: Vec<Value<'tree>>,
    /// Each distinct meaning once, children first.
    pub(super) shapes: Vec<Rc<Shape>>,
    pub(super) meanings: HashMap<Rc<Shape>, usize>,
    /// For any other language than HCL that is compared with it.
    pub(super) is_beside_hcl: bool,
}

struct Open {
    node: NodeId,
    items: Vec<ValueId>,
    entries: Vec<(ValueId, ValueId)>,
    /// A key that still waits for its value.
    key: Option<(NodeId, ValueId)>,
    merged: Vec<ValueId>,
    keys: HashSet<usize>,
}

impl<'tree> Data<'tree> {
    /// Reads the data of a text. Fails for mistakes, templates, duplicate keys and unknown or endless aliases.
    pub fn read(tree: &'tree Tree<'tree>) -> Result<Data<'tree>> {
        Data::read_beside(tree, tree)
    }

    /// The same to compare it with another text. Beside HCL, `"${var.x}"` is `var.x`, and there is only one kind of number.
    pub fn read_beside(tree: &'tree Tree<'tree>, other: &Tree) -> Result<Data<'tree>> {
        Data::read_with(tree, other.is_hcl() && !tree.is_hcl(), tree.is_settings())
    }

    /// The same for a comparison with YAML, where a section is a key like any other.
    pub(super) fn without_sections(&self) -> Option<Data<'tree>> {
        let has_sections = self.shapes.iter().any(|shape| matches!(**shape, Shape::Section(_)));
        has_sections.then(|| Data::read_with(self.tree, false, false).ok())?
    }

    fn read_with(tree: &'tree Tree<'tree>, is_beside_hcl: bool, has_sections: bool) -> Result<Data<'tree>> {
        tree.check()?;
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
                is_beside_hcl,
            },
            anchored: HashMap::new(),
            merged_entries: 0,
            has_sections,
        };
        let is_problem = |double: &DoubleKey| tree.key_and_section(double.first, double.second).is_none();
        if let Some(double) = tree.double_keys().into_iter().find(is_problem) {
            return Err(tree.problem_of(double));
        }
        for root in tree.roots() {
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
    /// Complete values with an anchor.
    anchored: HashMap<NodeId, ValueId>,
    merged_entries: usize,
    has_sections: bool,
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
                        keys: HashSet::new(),
                    });
                    continue;
                }
                Visit::Enter(id) if tree.node(id).kind == Kind::Alias => (id, self.behind_alias(id)?),
                Visit::Enter(id) => {
                    let is_key = open
                        .last()
                        .is_some_and(|around| tree.node(around.node).kind == Kind::Map && around.key.is_none());
                    (id, self.add_scalar(id, is_key))
                }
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
            let name = excerpt(shown_name(tree.alias(alias)));
            let message = format!("the anchor {name} contains itself, such values cannot be compared");
            Problem::new("endless-alias", message, "").at(tree.place(tree.node(target).outer_start))
        })
    }

    fn put(&mut self, around: &mut Open, id: NodeId, value: ValueId) -> Result<()> {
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
        let is_section = tree.is_settings() && self.data.value(value).kind == Kind::Map;
        let key = if is_section && (self.has_sections || around.keys.contains(&self.data.meaning(key))) {
            let name = self.data.value(key).clone();
            let shape = Shape::Section(name.text.to_string());
            self.add(name, shape)
        } else {
            key
        };
        if !around.keys.insert(self.data.meaning(key)) {
            let place = tree.place_of(key_node);
            if tree.is_settings() {
                let message = format!("the name {} appears twice", self.data.show(key));
                return Err(Problem::new("double-key", message, "").at(place));
            }
            let message = format!("the key {} appears twice", self.data.show(key));
            return Err(Problem::new("double-key", message, "remove one of them").at(place));
        }
        around.entries.push((key, value));
        Ok(())
    }

    /// The maps behind `<<`, `None` for a normal key.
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
                    let place = tree.place_of(collection.node);
                    return Err(Problem::new("too-large", message, "").at(place));
                }
                if collection.keys.insert(self.data.meaning(*key)) {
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

    fn add_scalar(&mut self, id: NodeId, is_key: bool) -> ValueId {
        let tree = self.data.tree;
        let text = tree.value(id);
        // a key means the same with and without quotes in HCL
        let is_plain = tree.node(id).is_plain() && !(is_key && tree.is_hcl());
        let tag = tree.explicit_tag(id).filter(|tag| tag != "!");
        let expression = if is_key {
            tree.meaning_of_key(id)
        } else {
            tree.meaning_of_expression(id)
        };
        let shape = match &tag {
            _ if let Some(expression) = expression => Shape::Expression(expression),
            // a key is always a text in TOML
            _ if tree.is_toml() && is_key => Shape::Text(text.to_string()),
            _ if tree.is_toml() => in_toml(tree, id),
            _ if tree.is_settings() && is_key => Shape::Text(text.to_string()),
            _ if tree.is_settings() => Shape::Text(settings::meaning(tree, id)),
            Some(tag) => with_tag(tag, &text),
            // HCL has only one kind of number
            None if is_plain && tree.is_hcl() && text.contains(|letter: char| letter.is_ascii_digit()) => {
                Shape::Decimal(decimal(&text, 0.0))
            }
            None if is_plain => without_quotes(&text),
            None => Shape::Text(text.to_string()),
        };
        let shape = if self.data.is_beside_hcl {
            as_in_hcl(shape)
        } else {
            shape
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

fn in_toml(tree: &Tree, id: NodeId) -> Shape {
    let text = tree.one_spelling_in_toml(id).unwrap_or_default();
    match tree.meaning_in_toml(id) {
        Some(Meaning::Boolean(value)) => Shape::Boolean(value),
        Some(Meaning::Integer(_)) => Shape::Integer(text),
        Some(Meaning::Float(_)) => Shape::Decimal(text),
        Some(Meaning::Date) => Shape::Date(text),
        _ => Shape::Text(text),
    }
}

/// What the JSON of Terraform means with a value.
fn as_in_hcl(shape: Shape) -> Shape {
    match shape {
        Shape::Integer(number) if number.trim_start_matches('-').bytes().all(|byte| byte.is_ascii_digit()) => {
            Shape::Decimal(decimal(&number, 0.0))
        }
        Shape::Text(text) => meaning_in_json(&text).map_or(Shape::Text(text), Shape::Expression),
        other => other,
    }
}

/// Forms that only a few programs know count as text.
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

fn large_integer(text: &str) -> String {
    let small = text.to_ascii_lowercase().replace('_', "");
    small.strip_prefix('+').map(String::from).unwrap_or(small)
}

/// Normalized digits and exponent, so that large numbers are not rounded.
pub(crate) fn decimal(text: &str, number: f64) -> String {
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
