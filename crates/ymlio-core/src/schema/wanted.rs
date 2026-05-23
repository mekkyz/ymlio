//! What a schema says about one place in a file, for an editor that shows it while somebody types.

use super::checker::{Checker, Mistake};
use super::kinds::Kinds;
use super::rules::{Rules, Type};
use super::sources::{At, Sources};
use super::{DEEPEST, Schema};
use crate::parser::template::prints;
use crate::text::line_start;
use crate::tree::{Kind, NodeId, TokenKind, Tree};
use std::collections::BTreeMap;

/// What a schema says about a value.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Wanted {
    /// The keys that a map can have. The ones that it needs come first.
    pub keys: Vec<WantedKey>,
    /// The words that the value can be, if the schema names them.
    pub words: Vec<String>,
    /// The key of the value, or for an item the key of its list.
    pub key: Option<WantedKey>,
}

/// A key that a schema knows.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct WantedKey {
    /// Its name.
    pub name: String,
    /// True if the map has to have it.
    pub is_required: bool,
    /// Such as `a list`. Empty if the schema does not say it.
    pub kinds: Vec<&'static str>,
    /// Where the schema knows it, such as `/definitions/apps.v1.DeploymentSpec`.
    pub owners: Vec<String>,
}

/// A schema that counts for a value.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Form {
    at: At,
    /// False for one of several forms that a value can still have.
    is_sure: bool,
}

impl Schema<'_> {
    /// `None` for a value that the schema does not know. Keywords such as `if` do not count here.
    pub fn wanted(&self, tree: &Tree, value: NodeId) -> Option<Wanted> {
        let mut search = Search {
            checker: self.book.checker(tree),
        };
        search.wanted(self.root, &way(tree, value))
    }
}

impl Kinds<'_> {
    /// `None` for a value that is not in an object with a known kind.
    pub fn wanted(&self, tree: &Tree, value: NodeId) -> Option<Wanted> {
        let way = way(tree, value);
        let mut way = way.as_slice();
        while is_list_of_objects(tree, *way.first()?) {
            way = way.get(2..)?;
        }
        let object = *way.first()?;
        let mut search = Search {
            checker: self.book.checker(tree),
        };
        let schema = self.schema_of(tree, object);
        let wanted = schema.and_then(|schema| search.wanted(schema, way));
        let own_key = tree.entries(object).find(|(_, other)| *other == value);
        let words = own_key.map(|(key, _)| self.words_for(tree, object, &tree.value(key)));
        match words.filter(|words| !words.is_empty()) {
            Some(words) => Some(Wanted {
                words,
                ..wanted.unwrap_or_default()
            }),
            None => wanted,
        }
    }
}

/// True for `kind: List`, whose `items` are objects.
fn is_list_of_objects(tree: &Tree, map: NodeId) -> bool {
    let has = |wanted: (&str, &str)| {
        let mut entries = tree.entries(map);
        entries.any(|(key, value)| (&*tree.value(key), &*tree.value(value)) == wanted)
    };
    has(("apiVersion", "v1")) && has(("kind", "List"))
}

/// From the root of the document to the value.
fn way(tree: &Tree, value: NodeId) -> Vec<NodeId> {
    let mut way: Vec<NodeId> = std::iter::successors(Some(value), |node| tree.parent(*node)).collect();
    way.reverse();
    way
}

struct Search<'c> {
    checker: Checker<'c, 'c>,
}

impl Search<'_> {
    fn wanted(&mut self, schema: At, way: &[NodeId]) -> Option<Wanted> {
        let (first, inner) = way.split_first()?;
        let mut forms = Vec::new();
        self.add_forms(
            Form {
                at: schema,
                is_sure: true,
            },
            *first,
            &mut forms,
        );
        let (mut around, mut key) = (*first, None);
        for value in inner {
            if self.checker.tree.node(around).kind == Kind::Map {
                let tree = self.checker.tree;
                let (name, _) = tree.entries(around).find(|(_, other)| other == value)?;
                let name = tree.value(name);
                key = self.keys(&forms).remove(&*name).map(|(_, key)| key);
            }
            forms = self.inner(&forms, around, *value);
            around = *value;
        }
        if forms.is_empty() {
            return None;
        }
        let mut keys: Vec<_> = self.keys(&forms).into_values().collect();
        keys.sort_by_key(|(rank, _)| *rank);
        Some(Wanted {
            keys: keys.into_iter().map(|(_, key)| key).collect(),
            words: self.words(&forms),
            key,
        })
    }

    /// The schemas that count for a value in `around`, which has these forms.
    fn inner(&mut self, forms: &[Form], around: NodeId, value: NodeId) -> Vec<Form> {
        let tree = self.checker.tree;
        let name = tree.entries(around).find(|(_, other)| *other == value);
        let name = name.map(|(name, _)| tree.value(name));
        let index = tree.children(around).position(|item| item == value);
        let mut found = Vec::new();
        for form in forms {
            let rules = self.checker.book.rules(form.at);
            let schemas = match &name {
                Some(name) => schemas_of(&rules, name),
                None => {
                    let first = index.and_then(|index| rules.first_items.get(index));
                    first.or(rules.other_items.as_ref()).into_iter().copied().collect()
                }
            };
            for at in schemas {
                self.add_forms(Form { at, ..*form }, value, &mut found);
            }
        }
        found
    }

    /// Adds a schema and the parts of it that the value can be meant for.
    fn add_forms(&mut self, form: Form, value: NodeId, found: &mut Vec<Form>) {
        if found.iter().any(|known| known.at == form.at) || found.len() > DEEPEST {
            return;
        }
        found.push(form);
        let rules = self.checker.book.rules(form.at);
        let target = rules.reference.iter().filter_map(|target| target.as_ref().ok());
        for at in target.chain(&rules.all) {
            self.add_forms(Form { at: *at, ..form }, value, found);
        }
        if let (Some(condition), Some(then)) = (rules.condition, rules.then)
            && self.checker.check(condition, value).fits()
        {
            self.add_forms(Form { at: then, ..form }, value, found);
        }
        for parts in [&rules.any, &rules.one] {
            let likely = self.likely(parts, value);
            let is_sure = form.is_sure && likely.len() == 1;
            for at in likely {
                self.add_forms(Form { at, is_sure }, value, found);
            }
        }
    }

    /// The parts with the fewest mistakes. What is missing is none, because somebody is still writing.
    fn likely(&mut self, parts: &[At], value: NodeId) -> Vec<At> {
        let mut mistakes = |at: &At| {
            let found = self.checker.check(*at, value).found;
            let is_other = |mistake: &Mistake| matches!(mistake, Mistake::WrongType(_) | Mistake::Forbidden);
            let is_missing = |mistake: &Mistake| matches!(mistake, Mistake::MissingKeys(_) | Mistake::MissingWith(..));
            let is_other = found
                .iter()
                .any(|found| found.node == value && is_other(&found.mistake));
            (
                is_other,
                found.iter().filter(|found| !is_missing(&found.mistake)).count(),
                *at,
            )
        };
        let parts: Vec<_> = parts.iter().map(&mut mistakes).collect();
        let fewest = parts.iter().map(|(is_other, count, _)| (*is_other, *count)).min();
        let is_likely = |(is_other, count, _): &(bool, usize, At)| Some((*is_other, *count)) == fewest;
        parts.into_iter().filter(is_likely).map(|(_, _, at)| at).collect()
    }

    /// The keys that a map with these forms can have, by name, each with its rank.
    fn keys(&self, forms: &[Form]) -> BTreeMap<String, (u8, WantedKey)> {
        let mut found: BTreeMap<String, (u8, WantedKey)> = BTreeMap::new();
        for form in forms {
            let rules = self.checker.book.rules(form.at);
            for name in rules.names() {
                let is_needed = rules.required.contains(&name);
                let rank = match (is_needed, form.is_sure) {
                    (true, true) => 0,
                    (true, false) => 1,
                    _ => 2,
                };
                let (known, key) = found.entry(name.clone()).or_insert_with(|| {
                    let key = WantedKey {
                        name: name.clone(),
                        ..WantedKey::default()
                    };
                    (rank, key)
                });
                *known = rank.min(*known);
                key.is_required |= is_needed && form.is_sure;
                key.owners.push(pointer(&self.checker.book.sources, form.at));
                let mut types = Vec::new();
                if let Some(at) = rules.properties.get(&name) {
                    self.add_types(*at, &mut types, 0);
                }
                for kind in types.into_iter().map(Type::words) {
                    if !key.kinds.contains(&kind) {
                        key.kinds.push(kind);
                    }
                }
            }
        }
        found
    }

    fn add_types(&self, at: At, found: &mut Vec<Type>, depth: usize) {
        if depth > DEEPEST {
            return;
        }
        let rules = self.checker.book.rules(at);
        let target = rules.reference.iter().filter_map(|target| target.as_ref().ok());
        for at in target.chain(&rules.all).chain(&rules.any).chain(&rules.one) {
            self.add_types(*at, found, depth + 1);
        }
        let has = |wanted| rules.types.contains(&wanted);
        // such a value is read as a text, whatever it looks like
        let is_any_text = has(Type::Text) && has(Type::Number) && has(Type::Boolean);
        let is_word = rules.types.is_empty() && !rules.allowed.is_empty();
        let types: &[Type] = if is_any_text || is_word {
            &[Type::Text]
        } else {
            &rules.types
        };
        for one in types {
            if *one != Type::Null && !found.contains(one) {
                found.push(*one);
            }
        }
    }

    fn words(&self, forms: &[Form]) -> Vec<String> {
        let mut words: Vec<String> = Vec::new();
        for form in forms {
            let rules = self.checker.book.rules(form.at);
            let allowed = rules.allowed.iter().flat_map(|allowed| allowed.shown.iter().flatten());
            let is_switch = rules.types == [Type::Boolean] && rules.allowed.is_empty();
            let switch = ["true", "false"].map(String::from);
            let new = allowed
                .chain(&rules.usual_words)
                .chain(switch.iter().filter(|_| is_switch));
            for word in new {
                if !words.contains(word) {
                    words.push(word.clone());
                }
            }
        }
        words
    }
}

/// The schemas for the value of a key.
fn schemas_of(rules: &Rules, name: &str) -> Vec<At> {
    let own = rules.properties.get(name);
    let patterns = rules
        .patterns
        .iter()
        .filter(|(pattern, _)| pattern.fits(name) == Some(true));
    let mut found: Vec<At> = own
        .into_iter()
        .chain(patterns.map(|(_, schema)| schema))
        .copied()
        .collect();
    if found.is_empty() {
        found.extend(rules.other_properties);
    }
    found
}

/// Such as `/definitions/apps.v1.DeploymentSpec`.
fn pointer(sources: &Sources, at: At) -> String {
    let tree = sources.tree(at);
    let (mut steps, mut node) = (Vec::new(), at.node);
    while let Some(around) = tree.parent(node) {
        let key = tree.entries(around).find(|(_, value)| *value == node);
        steps.push(match key {
            Some((key, _)) => tree.value(key).into_owned(),
            None => tree
                .children(around)
                .take_while(|item| *item != node)
                .count()
                .to_string(),
        });
        node = around;
    }
    steps.reverse();
    steps.into_iter().map(|step| format!("/{step}")).collect()
}

/// True if an action of a template can write more keys into a map than the ones that are seen.
pub fn can_have_more(tree: &Tree, map: NodeId) -> bool {
    let is_behind = |id: &NodeId| tree.node(*id).next;
    let next = std::iter::successors(Some(map), |node| tree.parent(*node)).find_map(|node| is_behind(&node));
    let end = next.map_or(u32::MAX, |next| tree.node(next).outer_start);
    let around = tree.parent(map).into_iter().flat_map(|around| tree.entries(around));
    let mut keys = around.filter(|(_, value)| *value == map);
    let start = keys
        .next()
        .map_or(tree.node(map).outer_start, |(key, _)| tree.node(key).span.end);
    let tokens = tree.tokens().iter().filter(|token| token.kind == TokenKind::Template);
    let mut actions = tokens.filter(|token| (start..end).contains(&token.span.start));
    actions.any(|action| {
        let at = action.span.start as usize;
        let text = tree.raw(action.span);
        // such as {{ include "labels" . | nindent 4 }}
        let named = text.rsplit_once("indent ").map(|(_, number)| {
            let digits = number.split(|letter: char| !letter.is_ascii_digit()).next();
            digits.unwrap_or_default().parse::<usize>().ok()
        });
        let level = named.unwrap_or_else(|| Some(at - line_start(tree.text(), at)));
        prints(text) && level.is_none_or(|level| level == tree.node(map).indent as usize)
    })
}
