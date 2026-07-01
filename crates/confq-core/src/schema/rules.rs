//! What one schema asks for, read from its keywords.

use super::number::Decimal;
use super::pattern::Pattern;
use super::sources::{At, Draft, Sources};
use super::values::{Number, Single, Values};
use crate::tree::{Kind, Tree};
use std::collections::HashMap;

/// A type of JSON Schema.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) enum Type {
    Map,
    List,
    Text,
    Integer,
    Number,
    Boolean,
    Null,
}

impl Type {
    fn named(name: &str) -> Option<Type> {
        Some(match name {
            "object" => Type::Map,
            "array" => Type::List,
            "string" => Type::Text,
            "integer" => Type::Integer,
            "number" => Type::Number,
            "boolean" => Type::Boolean,
            "null" => Type::Null,
            _ => return None,
        })
    }
}

/// A smallest or largest number.
#[derive(Debug)]
pub(super) struct Limit {
    pub(super) value: Decimal,
    pub(super) is_exclusive: bool,
}

/// How many letters, items or keys there have to be.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub(super) struct Count {
    pub(super) least: Option<usize>,
    pub(super) most: Option<usize>,
}

/// The values that are allowed.
#[derive(Debug, Default)]
pub(super) struct Allowed {
    pub(super) numbers: Vec<Number>,
    /// As in the schema, `None` for a map or a list.
    pub(super) shown: Vec<Option<String>>,
    /// The value if there is only one, and whether it is a text.
    pub(super) only: Option<(String, bool)>,
}

const LONGEST_DEFAULT: usize = 30;

#[derive(Debug, Default)]
pub(super) struct Rules {
    /// For the schemas `true` and `false`.
    pub(super) always: Option<bool>,
    /// The error is an address that is nowhere.
    pub(super) reference: Option<Result<At, String>>,
    /// Empty if every type is right.
    pub(super) types: Vec<Type>,
    pub(super) allowed: Vec<Allowed>,
    /// A short value, and whether it is a text.
    pub(super) default: Option<(String, bool)>,
    pub(super) least: Vec<Limit>,
    pub(super) most: Vec<Limit>,
    pub(super) step: Option<Decimal>,
    pub(super) letters: Count,
    pub(super) pattern: Option<Pattern>,
    pub(super) properties: HashMap<String, At>,
    pub(super) patterns: Vec<(Pattern, At)>,
    pub(super) other_properties: Option<At>,
    /// Keys without a schema, in a map that takes every other key too. Only a mistake with a known key is worth saying there.
    pub(super) other_names: Option<Vec<String>>,
    /// The usual words of a text that can also be another one. Only a typing mistake is worth saying there.
    pub(super) usual_words: Vec<String>,
    /// No other keys are allowed than these and the ones in `properties`.
    pub(super) closed: Option<Vec<String>>,
    pub(super) names: Option<At>,
    pub(super) required: Vec<String>,
    /// Keys that the API server adds with a value of their own before it compares the object.
    pub(super) added: Vec<String>,
    /// If the first key is there, the other ones have to be there too.
    pub(super) required_with: Vec<(String, Vec<String>)>,
    pub(super) schemas_with: Vec<(String, At)>,
    pub(super) keys: Count,
    pub(super) first_items: Vec<At>,
    pub(super) other_items: Option<At>,
    pub(super) contained: Option<At>,
    pub(super) contained_count: Count,
    /// From draft 2020-12 on, an item that `contains` finds is no unknown one.
    pub(super) knows_contained: bool,
    pub(super) items: Count,
    pub(super) is_unique: bool,
    pub(super) all: Vec<At>,
    pub(super) any: Vec<At>,
    pub(super) one: Vec<At>,
    pub(super) not: Option<At>,
    pub(super) condition: Option<At>,
    pub(super) then: Option<At>,
    pub(super) otherwise: Option<At>,
    pub(super) unseen_properties: Option<At>,
    pub(super) unseen_items: Option<At>,
}

impl Rules {
    pub(super) fn read(sources: &Sources, at: At, values: &mut Values) -> Rules {
        let tree = sources.tree(at);
        let mut rules = Rules::default();
        if tree.node(at.node).kind != Kind::Map {
            rules.always = boolean(tree, at);
            return rules;
        }
        let draft = sources.draft_of(at);
        let entries = sources.entries(at);
        let text = |value: At| {
            tree.is_tagged(value.node, "str")
                .then(|| tree.value(value.node).into_owned())
        };
        let refers = |keyword: &str| match keyword {
            "$ref" => true,
            "$recursiveRef" => draft == Draft::Of2019,
            "$dynamicRef" => draft >= Draft::Of2020,
            _ => false,
        };
        let mut references = entries.iter().filter(|(keyword, _)| refers(keyword));
        rules.reference = references.find_map(|(_, value)| Some(sources.find(at, &text(*value)?)));
        if rules.reference.is_some() && draft <= Draft::Seven {
            return rules;
        }
        for (keyword, value) in &entries {
            rules.add(sources, draft, keyword, *value, values);
        }
        rules.add_limits(sources, at, draft);
        if sources.is_structural(at) {
            rules.add_structure(sources, at);
        }
        rules
    }

    /// The address of a file or a schema that is nowhere.
    pub(super) fn missing(&self) -> Option<&String> {
        self.reference.as_ref()?.as_ref().err()
    }

    pub(super) fn names(&self) -> Vec<String> {
        let names = self.properties.keys().chain(self.closed.iter().flatten());
        let names = names.chain(self.other_names.iter().flatten());
        names.cloned().collect()
    }

    pub(super) fn unread_patterns(&self) -> usize {
        let patterns = self.patterns.iter().map(|(pattern, _)| pattern).chain(&self.pattern);
        patterns.filter(|pattern| pattern.is_unread()).count()
    }

    fn add(&mut self, sources: &Sources, draft: Draft, keyword: &str, value: At, values: &mut Values) {
        let tree = sources.tree(value);
        let is_schema = tree.node(value.node).kind == Kind::Map || boolean(tree, value).is_some();
        let schema = || is_schema.then_some(value);
        let count = || number(tree, value)?.count();
        let texts = |list: At| -> Vec<String> {
            let items = sources.items(list).into_iter();
            items.map(|item| tree.value(item.node).into_owned()).collect()
        };
        match keyword {
            "type" => {
                let names = if tree.node(value.node).kind == Kind::List {
                    texts(value)
                } else {
                    vec![tree.value(value.node).into_owned()]
                };
                self.types = names.iter().filter_map(|name| Type::named(name)).collect();
            }
            "enum" => self.allowed.push(allowed(tree, &sources.items(value), values)),
            "const" if draft >= Draft::Six => self.allowed.push(allowed(tree, &[value], values)),
            "default" => self.default = short_value(tree, value),
            "multipleOf" => self.step = number(tree, value),
            "minLength" => self.letters.least = count(),
            "maxLength" => self.letters.most = count(),
            "pattern" => self.pattern = Some(Pattern::new(&tree.value(value.node))),
            "properties" => self.properties = sources.entries(value).into_iter().collect(),
            "patternProperties" => {
                let entries = sources.entries(value).into_iter();
                self.patterns = entries
                    .map(|(pattern, schema)| (Pattern::new(&pattern), schema))
                    .collect();
            }
            "additionalProperties" => self.other_properties = schema(),
            "x-other-names" => self.other_names = Some(texts(value)),
            "x-words" => self.usual_words = texts(value),
            "propertyNames" if draft >= Draft::Six => self.names = schema(),
            "required" => self.required = texts(value),
            "dependentRequired" if draft >= Draft::Of2019 => {
                let entries = sources.entries(value).into_iter();
                self.required_with
                    .extend(entries.map(|(key, others)| (key, texts(others))));
            }
            "dependentSchemas" if draft >= Draft::Of2019 => self.schemas_with.extend(sources.entries(value)),
            "dependencies" => {
                for (key, other) in sources.entries(value) {
                    if tree.node(other.node).kind == Kind::List {
                        self.required_with.push((key, texts(other)));
                    } else {
                        self.schemas_with.push((key, other));
                    }
                }
            }
            "minProperties" => self.keys.least = count(),
            "maxProperties" => self.keys.most = count(),
            "prefixItems" if draft >= Draft::Of2020 => self.first_items = sources.items(value),
            "items" if draft < Draft::Of2020 && tree.node(value.node).kind == Kind::List => {
                self.first_items = sources.items(value);
            }
            "items" => self.other_items = schema(),
            "contains" if draft >= Draft::Six => {
                self.contained = schema();
                self.knows_contained = draft >= Draft::Of2020;
            }
            "minContains" if draft >= Draft::Of2019 => self.contained_count.least = count(),
            "maxContains" if draft >= Draft::Of2019 => self.contained_count.most = count(),
            "minItems" => self.items.least = count(),
            "maxItems" => self.items.most = count(),
            "uniqueItems" => self.is_unique = boolean(tree, value) == Some(true),
            "allOf" => self.all = sources.items(value),
            "anyOf" => self.any = sources.items(value),
            "oneOf" => self.one = sources.items(value),
            "not" => self.not = schema(),
            "if" if draft >= Draft::Seven => self.condition = schema(),
            "then" if draft >= Draft::Seven => self.then = schema(),
            "else" if draft >= Draft::Seven => self.otherwise = schema(),
            "unevaluatedProperties" if draft >= Draft::Of2019 => self.unseen_properties = schema(),
            "unevaluatedItems" if draft >= Draft::Of2019 => self.unseen_items = schema(),
            _ => {}
        }
    }

    /// The API server drops keys that a CustomResourceDefinition does not name.
    fn add_structure(&mut self, sources: &Sources, at: At) {
        let is_true = |keyword| {
            let value = sources.get(at, keyword);
            value.is_some_and(|value| boolean(sources.tree(value), value) == Some(true))
        };
        if is_true("x-kubernetes-int-or-string") {
            self.types = vec![Type::Text, Type::Integer];
        }
        if is_true("nullable") && !self.types.is_empty() {
            self.types.push(Type::Null);
        }
        let is_object = sources.is_start(at) || is_true("x-kubernetes-embedded-resource");
        let is_open = self.properties.is_empty()
            || self.other_properties.is_some()
            || is_true("x-kubernetes-preserve-unknown-fields");
        let has_default = |(_, schema): &(&String, &At)| sources.get(**schema, "default").is_some();
        let added = self.properties.iter().filter(has_default);
        self.added = added.map(|(name, _)| name.clone()).collect();
        self.required.retain(|name| !self.added.contains(name));
        if !is_open && !sources.is_condition(at) && !sources.is_metadata(at) {
            let names: &[&str] = if is_object {
                &["apiVersion", "kind", "metadata"]
            } else {
                &[]
            };
            self.closed = Some(names.iter().map(ToString::to_string).collect());
        }
    }

    /// The keywords whose meaning depends on another one.
    fn add_limits(&mut self, sources: &Sources, at: At, draft: Draft) {
        let tree = sources.tree(at);
        let limit = |keyword| sources.get(at, keyword).and_then(|value| number(tree, value));
        for (limits, keyword, exclusive) in [
            (&mut self.least, "minimum", "exclusiveMinimum"),
            (&mut self.most, "maximum", "exclusiveMaximum"),
        ] {
            // in draft 4, it is true or false and belongs to the other one
            let is_exclusive = draft == Draft::Four
                && sources
                    .get(at, exclusive)
                    .is_some_and(|value| boolean(tree, value) == Some(true));
            limits.extend(limit(keyword).map(|value| Limit { value, is_exclusive }));
            if draft > Draft::Four {
                let is_exclusive = true;
                limits.extend(limit(exclusive).map(|value| Limit { value, is_exclusive }));
            }
        }
        if draft < Draft::Of2020
            && !self.first_items.is_empty()
            && let Some(others) = sources.get(at, "additionalItems")
        {
            self.other_items = Some(others);
        }
    }
}

fn boolean(tree: &Tree, at: At) -> Option<bool> {
    match Single::of(tree, at.node, tree.reading(at.node).yaml12) {
        Single::Boolean(value) if tree.node(at.node).kind == Kind::Scalar => Some(value),
        _ => None,
    }
}

fn number(tree: &Tree, at: At) -> Option<Decimal> {
    match Single::of(tree, at.node, tree.reading(at.node).yaml12) {
        Single::Number { value, .. } => value,
        _ => None,
    }
}

/// A value that a title of an offer can show as a whole.
fn short_value(tree: &Tree, at: At) -> Option<(String, bool)> {
    if tree.node(at.node).kind != Kind::Scalar || tree.is_tagged(at.node, "null") {
        return None;
    }
    let value = tree.value(at.node).into_owned();
    let is_short = !value.is_empty() && value.chars().count() <= LONGEST_DEFAULT && !value.contains(['\n', '\r']);
    is_short.then(|| (value, tree.is_tagged(at.node, "str")))
}

fn allowed(tree: &Tree, items: &[At], values: &mut Values) -> Allowed {
    let show = |item: &At| (tree.node(item.node).kind == Kind::Scalar).then(|| tree.value(item.node).into_owned());
    let only = match items {
        [item] => show(item).map(|value| (value, tree.is_tagged(item.node, "str"))),
        _ => None,
    };
    Allowed {
        only,
        numbers: items
            .iter()
            .map(|item| values.number(tree, item.file, item.node))
            .collect(),
        shown: items.iter().map(show).collect(),
    }
}
