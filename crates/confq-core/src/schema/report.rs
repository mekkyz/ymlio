//! Puts what does not fit into words. No message shows a value of the file, because it could be a password.

use super::checker::{Checker, Counted, Found, Mistake};
use super::kinds::Role;
use super::rules::{Count, Type};
use super::sources::At;
use super::values::Single;
use crate::lint::{AnyRule, Cure, Finding, Meant, MissingKey, rule_named};
use crate::path::{Path, Step};
use crate::problem::{Problem, Result};
use crate::reader::read;
use crate::suggest::{closest, slip};
use crate::text::{excerpt, listed};
use crate::tree::{Kind, NodeId, Style, Tree};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;
use std::str::FromStr;

/// What can be wrong in a file that has a schema.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Rule {
    /// The schema does not have this key here.
    UnknownKey,
    /// A key has to be there and is not.
    MissingKey,
    /// Such as a text in place of a number.
    WrongType,
    /// The schema has a list of values, and this is not one of them.
    WrongValue,
    /// A number is too small or too large.
    WrongNumber,
    /// A text, a list or a map is too short or too long.
    WrongLength,
    /// A text does not have the form that the schema wants.
    WrongForm,
    /// A list has the same item twice.
    SameItem,
    /// Something is there that must not be there.
    Forbidden,
    /// A name that nothing in the file has, such as a job in `needs`.
    UnknownName,
}

/// What to do about a key whose name has signs that the schema does not allow. It is no typing mistake.
pub const WRONG_NAME: &str = "Its name needs another form.";

impl Rule {
    /// All rules.
    pub const ALL: [Rule; 10] = [
        Rule::UnknownKey,
        Rule::MissingKey,
        Rule::WrongType,
        Rule::WrongValue,
        Rule::WrongNumber,
        Rule::WrongLength,
        Rule::WrongForm,
        Rule::SameItem,
        Rule::Forbidden,
        Rule::UnknownName,
    ];

    /// The stable name.
    pub fn name(self) -> &'static str {
        match self {
            Rule::UnknownKey => "unknown-key",
            Rule::MissingKey => "missing-key",
            Rule::WrongType => "wrong-type",
            Rule::WrongValue => "wrong-value",
            Rule::WrongNumber => "wrong-number",
            Rule::WrongLength => "wrong-length",
            Rule::WrongForm => "wrong-form",
            Rule::SameItem => "same-item",
            Rule::Forbidden => "forbidden",
            Rule::UnknownName => "unknown-name",
        }
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

impl FromStr for Rule {
    type Err = Problem;

    fn from_str(text: &str) -> Result<Rule> {
        rule_named(text)
    }
}

impl AnyRule for Rule {
    const RULES: &'static [Rule] = &Rule::ALL;
    const CATEGORY: Option<&'static str> = Some("validate/");

    fn name(self) -> &'static str {
        self.name()
    }

    fn summary(self) -> &'static str {
        match self {
            Rule::UnknownKey => "A key that the schema does not know",
            Rule::MissingKey => "A key that has to be there is missing",
            Rule::WrongType => "A value of another type, such as a text for a number",
            Rule::WrongValue => "A value that is not in the list of the schema",
            Rule::WrongNumber => "A number that is too small or too large",
            Rule::WrongLength => "Too few or too many letters, items or keys",
            Rule::WrongForm => "A text with another form than the schema wants",
            Rule::SameItem => "The same item twice in one list",
            Rule::Forbidden => "Something that must not be there",
            Rule::UnknownName => "A name that nothing in the file has",
        }
    }

    fn explanation(self) -> &'static str {
        match self {
            Rule::UnknownKey => {
                "Most programs ignore a key that they do not know, or refuse the file. Often it is a typing mistake, or \
                 the key belongs to another place."
            }
            Rule::MissingKey => {
                "The program needs this key. Add it, or look for a typing mistake in the keys around it."
            }
            Rule::WrongType => {
                "The program expects another type here. A number in quotes is a text, and a version without quotes is a \
                 number."
            }
            Rule::WrongValue => "Only the values in the list of the schema are allowed. Capital letters can count.",
            Rule::WrongNumber => "The schema has a smallest or a largest number, or steps between the numbers.",
            Rule::WrongLength => "The schema says how many letters, items or keys there may be.",
            Rule::WrongForm => "The schema describes the form of the text with a pattern.",
            Rule::SameItem => "Every item of this list may be there only once.",
            Rule::Forbidden => "The schema does not allow this here, or not together with what stands next to it.",
            Rule::UnknownName => {
                "The program looks for this name in another place of the same file, such as a job in needs or a volume, \
                 and refuses the file if it is not there."
            }
        }
    }

    fn is_error(self) -> bool {
        true
    }
}

pub(super) fn findings(checker: &Checker, found: Vec<Found>) -> Vec<Finding<Rule>> {
    let tree = checker.tree;
    let mut unknown: HashMap<NodeId, HashSet<&str>> = HashMap::new();
    for one in &found {
        if let (Mistake::UnknownKey(key, _), Some(map)) = (&one.mistake, tree.parent(one.node)) {
            unknown.entry(map).or_default().insert(key);
        }
    }
    let mut words = Words {
        checker,
        tree,
        found: &found,
        new_keys: HashSet::new(),
        has_new_key: HashSet::new(),
        unknown,
        there: RefCell::default(),
    };
    let new_keys = words.new_keys();
    words.new_keys = new_keys.keys().copied().collect();
    words.has_new_key = new_keys.values().copied().collect();
    let mut findings: Vec<Finding<Rule>> = found.iter().filter_map(|found| words.finding(found)).collect();
    findings.sort_by_key(|finding| (finding.place.offset, finding.rule));
    // two parts of a schema can ask for the same
    findings.dedup();
    findings
}

pub(super) fn wrong_kind(tree: &Tree, kind: NodeId, version: &str, meant: &str) -> Finding<Rule> {
    let message = format!("There is no such kind in {version}.");
    Finding {
        cure: Some(name_cure(meant)),
        ..finding_at(tree, Rule::WrongValue, kind, message, format!("Did you mean {meant}?"))
    }
}

pub(super) fn misspelled(tree: &Tree, key: NodeId, meant: &str) -> Finding<Rule> {
    let message = format!("{} is no key of an object of Kubernetes.", shown(&tree.value(key)));
    Finding {
        cure: Some(name_cure(meant)),
        ..finding_at(tree, Rule::UnknownKey, key, message, format!("Did you mean {meant}?"))
    }
}

pub(super) fn name_cure(name: &str) -> Cure {
    let (name, text) = (name.to_string(), name.to_string());
    Cure::Name(Meant { name, text })
}

pub(super) fn finding_at(tree: &Tree, rule: Rule, node: NodeId, message: String, fix: String) -> Finding<Rule> {
    let span = tree.node(node).span;
    let is_single = !tree.node(node).is_collection();
    let place = tree.place(span.start);
    Finding {
        rule,
        place,
        end: if is_single { tree.place(span.end) } else { place },
        message: capital(message),
        fix,
        cure: None,
        line_hash: String::new(),
        line_key: 0,
    }
}

struct Words<'c, 's, 't> {
    checker: &'c Checker<'s, 't>,
    tree: &'t Tree<'t>,
    found: &'c [Found],
    /// Keys that may be newer than the schema.
    new_keys: HashSet<NodeId>,
    /// The maps with such keys.
    has_new_key: HashSet<NodeId>,
    /// The unknown keys that were found in each map.
    unknown: HashMap<NodeId, HashSet<&'c str>>,
    /// The keys of a map, for each one that was looked at.
    there: RefCell<HashMap<NodeId, Rc<HashSet<String>>>>,
}

impl Words<'_, '_, '_> {
    /// `None` if another finding says the same.
    fn finding(&mut self, found: &Found) -> Option<Finding<Rule>> {
        let node = found.node;
        let name = || self.name(node);
        let mut cure = None;
        let (rule, place, message, fix) = match &found.mistake {
            Mistake::UnknownKey(key, schemas) => {
                let around = self.tree.parent(node)?;
                if self.new_keys.contains(&node) {
                    let start = self.tree.node(node).span.start;
                    self.checker.book.new_keys.borrow_mut().insert((key.clone(), start));
                    return None;
                }
                let is_wrong =
                    || self.meant(around, key, schemas).is_some() || self.checker.belongs_around(around, key).is_some();
                if self.checker.role == Role::Patch && !is_wrong() {
                    return None;
                }
                let meant = self.meant(around, key, schemas);
                cure = match &meant {
                    Some(name) => Some(name_cure(name)),
                    None => self.right_place(around, key).map(Cure::Around),
                };
                let message = format!("{} is no key of {}.", shown(key), self.place_name(around));
                let fix = match &meant {
                    Some(name) => format!("Did you mean {}?", shown(name)),
                    None => self.fix_of_unknown(around, key, schemas),
                };
                (Rule::UnknownKey, node, message, fix)
            }
            Mistake::WrongName(key) => {
                let around = self.tree.parent(node)?;
                let message = format!(
                    "The schema does not allow the key {} in {}.",
                    shown(key),
                    self.name(around)
                );
                (Rule::UnknownKey, node, message, WRONG_NAME.into())
            }
            Mistake::MissingKeys(keys) => return self.missing(node, keys),
            Mistake::MissingWith(key, others) => {
                let message = format!(
                    "{} has the key {}, so it also needs {}.",
                    name(),
                    shown(key),
                    keys(others)
                );
                cure = Some(self.missing_keys(node, others));
                (Rule::MissingKey, self.start(node), message, "Add it.".into())
            }
            Mistake::WrongType(wanted) => {
                let words = one_of(wanted.iter().map(|one| one.words()));
                let message = format!("{} is {}, but it has to be {words}.", name(), self.type_of(node));
                cure = self.is_above_its_entries(node, wanted).then_some(Cure::Inside);
                (Rule::WrongType, node, message, self.fix_of_type(node, wanted))
            }
            Mistake::WrongValue(allowed) => {
                let message = format!("{} has a value that is not allowed.", name());
                let meant = self.meant_value(node, allowed);
                cure = meant.as_deref().map(name_cure);
                let fix = match &meant {
                    Some(value) => format!("Did you mean {}?", in_words(value)),
                    None => fix_of_value(allowed),
                };
                (Rule::WrongValue, node, message, fix)
            }
            Mistake::TooSmall(limit, is_exclusive) => {
                let least = if *is_exclusive { "more than" } else { "at least" };
                let fix = format!("It has to be {least} {limit}.");
                (Rule::WrongNumber, node, format!("{} is too small.", name()), fix)
            }
            Mistake::TooLarge(limit, is_exclusive) => {
                let most = if *is_exclusive { "less than" } else { "at most" };
                let fix = format!("It has to be {most} {limit}.");
                (Rule::WrongNumber, node, format!("{} is too large.", name()), fix)
            }
            Mistake::NoMultiple(step) => {
                let message = format!("{} is no multiple of {step}.", name());
                (Rule::WrongNumber, node, message, "Take the next one that is.".into())
            }
            Mistake::WrongCount(counted, count) => {
                let place = if *counted == Counted::Letters {
                    node
                } else {
                    self.start(node)
                };
                let message = format!("{} has the wrong number of {}.", name(), counted.words());
                (
                    Rule::WrongLength,
                    place,
                    message,
                    format!("Allowed: {}.", count.words()),
                )
            }
            Mistake::WrongForm => {
                let message = format!("{} does not have the form that the schema wants.", name());
                (
                    Rule::WrongForm,
                    node,
                    message,
                    "Look for blanks, capital letters and signs.".into(),
                )
            }
            Mistake::SameItem(first) => {
                let message = format!("{} is the same as item [{first}].", name());
                (Rule::SameItem, node, message, "Remove one of them.".into())
            }
            Mistake::TooManyItems(most) => {
                let message = format!("{} is one item too many.", name());
                (Rule::WrongLength, node, message, format!("The list ends after {most}."))
            }
            Mistake::NothingContained(count) => {
                let message = format!("{} has the wrong number of items of the kind that it needs.", name());
                let fix = format!("Allowed: {}.", count.words());
                (Rule::WrongLength, self.start(node), message, fix)
            }
            Mistake::Several => {
                let message = format!("{} fits several forms of the schema, but only one is allowed.", name());
                (
                    Rule::Forbidden,
                    self.start(node),
                    message,
                    "Take keys out that belong to another form.".into(),
                )
            }
            Mistake::Forbidden => {
                let message = format!("{} is not allowed like this.", name());
                (
                    Rule::Forbidden,
                    self.start(node),
                    message,
                    "Remove it, or what does not go with it.".into(),
                )
            }
        };
        Some(Finding {
            cure,
            ..finding_at(self.tree, rule, place, message, fix)
        })
    }

    fn missing_keys(&self, map: NodeId, names: &[String]) -> Cure {
        let key = |name: &String| {
            let only = self.checker.only_value(map, name);
            let is_default = only.is_none();
            let (value, is_text) = only.or_else(|| self.checker.default_value(map, name)).unzip();
            MissingKey {
                name: name.clone(),
                is_default: is_default && value.is_some(),
                value,
                is_text: is_text.unwrap_or(false),
            }
        };
        Cure::Keys(names.iter().map(key).collect())
    }

    /// The path of a key in the map around, if only that one has such a key.
    fn right_place(&self, map: NodeId, key: &str) -> Option<Path> {
        if self.checker.all_names(map).contains(key) {
            return None;
        }
        let around = self.checker.belongs_around(map, key)?;
        Some(self.checker.places.path(around).join(Step::Key(key.into())))
    }

    /// True for an empty value that is probably empty because the lines below it have too few spaces.
    fn is_above_its_entries(&self, node: NodeId, wanted: &[Type]) -> bool {
        let is_collection = |one: &Type| matches!(one, Type::Map | Type::List);
        self.tree.node(node).style == Style::Empty
            && !self.checker.places.is_last(node)
            && wanted.iter().any(is_collection)
    }

    /// Such as `spec in a Deployment`.
    fn place_name(&self, node: NodeId) -> String {
        match &self.checker.object {
            Some((object, kind)) if *object == node => with_article(kind),
            Some((_, kind)) => format!("{} in {}", self.name(node), with_article(kind)),
            None => self.name(node),
        }
    }

    /// The path of a value, or words for the whole file.
    fn name(&self, node: NodeId) -> String {
        if let Some((_, kind)) = self.checker.object.as_ref().filter(|(object, _)| *object == node) {
            return format!("this {}", shown(kind));
        }
        let path = self.checker.places.path(node);
        match (path.is_empty(), self.tree.documents().len()) {
            (true, 0 | 1) => "this file".into(),
            (true, _) => "this document".into(),
            _ => path.to_string(),
        }
    }

    /// The key of a map or a list, because that is where people look for it.
    fn start(&self, node: NodeId) -> NodeId {
        self.checker.places.start(node)
    }

    /// Keys of the map that no schema of it knows.
    fn unknown_keys(&self, map: NodeId) -> Vec<String> {
        let known = self.checker.all_names(map);
        let entries = self.tree.entries(map).map(|(key, _)| self.tree.value(key).into_owned());
        entries.filter(|key| !known.contains(key)).collect()
    }

    /// The keys that may be newer than the schema, each with its map.
    fn new_keys(&self) -> HashMap<NodeId, NodeId> {
        let new = self.found.iter().filter_map(|found| match &found.mistake {
            Mistake::UnknownKey(key, schemas) if self.checker.book.is_new(key) => {
                let map = self.tree.parent(found.node)?;
                self.meant(map, key, schemas).is_none().then_some((found.node, map))
            }
            _ => None,
        });
        new.collect()
    }

    /// Every other unknown key says which one was meant, so only the rest is named.
    fn missing(&self, map: NodeId, missing: &[String]) -> Option<Finding<Rule>> {
        // a new key can stand for the missing one
        if self.has_new_key.contains(&map) || self.checker.role != Role::Whole {
            return None;
        }
        let is_unknown = |key: &String| self.unknown.get(&map).is_some_and(|keys| keys.contains(key.as_str()));
        let unknown = self.unknown_keys(map);
        let similar = |wanted: &String| {
            unknown
                .iter()
                .find(|key| closest(key, missing.iter().map(String::as_str)) == Some(wanted))
        };
        let rest: Vec<String> = missing
            .iter()
            .filter(|key| !similar(key).is_some_and(is_unknown))
            .cloned()
            .collect();
        if rest.is_empty() {
            return None;
        }
        let message = format!("{} needs {}.", self.name(map), keys(&rest));
        let fix = match rest.iter().find_map(similar) {
            Some(key) => format!("Is {} a typing mistake?", shown(key)),
            None if rest.len() == 1 => "Add it.".into(),
            None => "Add them.".into(),
        };
        let is_typing_mistake = rest.iter().find_map(similar).is_some();
        Some(Finding {
            cure: (!is_typing_mistake).then(|| self.missing_keys(map, &rest)),
            ..finding_at(self.tree, Rule::MissingKey, self.start(map), message, fix)
        })
    }

    /// The free key of the map that is closest to this one.
    fn meant(&self, map: NodeId, key: &str, schemas: &[At]) -> Option<String> {
        let known = self.checker.names(schemas);
        let keys = || self.tree.entries(map).map(|(key, _)| self.tree.value(key).into_owned());
        let there = Rc::clone(
            self.there
                .borrow_mut()
                .entry(map)
                .or_insert_with(|| Rc::new(keys().collect())),
        );
        // an if can have the same key as its else
        let is_template = self.tree.is_template();
        let free = known
            .iter()
            .filter(|name| is_template || !there.contains(name.as_str()));
        let free: Vec<&str> = free.map(String::as_str).collect();
        let meant = closest(key, free.iter().copied()).or_else(|| slip(key, &free));
        meant.map(String::from)
    }

    /// For a key that is no typing mistake.
    fn fix_of_unknown(&self, map: NodeId, key: &str, schemas: &[At]) -> String {
        const MOST_SHOWN: usize = 8;
        if self.checker.all_names(map).contains(key) {
            return "It belongs to another form of this map.".into();
        }
        if let Some(around) = self.checker.belongs_around(map, key) {
            return format!("It is a key of {}, so look at the indentation.", self.name(around));
        }
        let known = self.checker.names(schemas);
        let names: Vec<String> = known.iter().map(|name| shown(name)).collect();
        match names.len() {
            0 => "No key is allowed there.".into(),
            1 => format!("The only key there is {}.", names.concat()),
            2..=MOST_SHOWN => format!("The keys there are {}.", listed(&names, MOST_SHOWN)),
            _ => "Look for a typing mistake or a wrong indentation.".into(),
        }
    }

    fn type_of(&self, node: NodeId) -> &'static str {
        match self.tree.node(node).kind {
            Kind::Map => "a map",
            Kind::List => "a list",
            Kind::Alias => "an alias",
            Kind::Scalar if self.tree.node(node).style == Style::Empty => "empty",
            Kind::Scalar => match Single::of(self.tree, node, self.tree.reading(node).yaml12) {
                Single::Null => "null",
                Single::Boolean(_) => "true or false",
                Single::Number { .. } => "a number",
                Single::Text(_) => "a text",
            },
        }
    }

    fn fix_of_type(&self, node: NodeId, wanted: &[Type]) -> String {
        let wants = |one: Type| wanted.contains(&one);
        let own = self.tree.node(node);
        let text = self.tree.value(node);
        let is_quoted = matches!(own.style, Style::Single | Style::Double);
        let without_quotes = || Single::of(self.tree, node, read(&text).yaml12);
        match own.kind {
            _ if self.is_above_its_entries(node, wanted) => {
                "If the next line belongs to it, indent that line more. Otherwise add the value, or remove the key."
            }
            _ if self.tree.is_tagged(node, "null") => "Add the value, or remove the key.",
            Kind::Scalar if own.style == Style::Plain && wants(Type::Text) => "Write it in quotes.",
            Kind::Scalar if is_quoted && wanted.iter().any(|one| one.is(&without_quotes())) => "Remove the quotes.",
            Kind::Scalar if wants(Type::List) => "Write it as an item, with a dash in front.",
            Kind::Map if wants(Type::List) && wants(Type::Text) && self.is_line_with_colon(node) => {
                "If the colon belongs to the text, write the whole text in quotes."
            }
            Kind::Map if wants(Type::List) => "Put a dash in front of each item.",
            Kind::List if wants(Type::Map) => "Write keys with a colon, without the dashes.",
            _ => "Look for a wrong indentation or a typing mistake.",
        }
        .into()
    }

    /// True for an item such as `- echo Done: 3 files`.
    fn is_line_with_colon(&self, map: NodeId) -> bool {
        let mut entries = self.tree.entries(map);
        let is_single = entries
            .next()
            .is_some_and(|(_, value)| self.tree.node(value).kind == Kind::Scalar);
        let is_item = self
            .tree
            .parent(map)
            .is_some_and(|list| self.tree.node(list).kind == Kind::List);
        is_single && is_item && entries.next().is_none()
    }

    /// The allowed value that is closest to this one.
    fn meant_value(&self, node: NodeId, allowed: &[Option<String>]) -> Option<String> {
        let is_single = self.tree.node(node).kind == Kind::Scalar;
        let names = allowed.iter().flatten().map(String::as_str);
        let meant = is_single.then(|| closest(&self.tree.value(node), names))?;
        meant.map(String::from)
    }
}

/// For a value that is no typing mistake.
fn fix_of_value(allowed: &[Option<String>]) -> String {
    const MOST_SHOWN: usize = 10;
    let names: Vec<String> = allowed.iter().flatten().map(|name| in_words(name)).collect();
    match names.len() {
        0 => "The schema has a list of the allowed values.".into(),
        1 => format!("The only allowed value is {}.", names.concat()),
        _ => format!("Allowed: {}.", listed(&names, MOST_SHOWN)),
    }
}

/// A key as in a path.
fn shown(key: &str) -> String {
    Path::from_iter([Step::Key(key.into())]).to_string()
}

/// A value of the schema.
fn in_words(value: &str) -> String {
    let is_word = !value.is_empty() && !value.contains([' ', ',', '"']);
    if is_word { value.to_string() } else { excerpt(value) }
}

fn keys(names: &[String]) -> String {
    const MOST_SHOWN: usize = 10;
    let names: Vec<String> = names.iter().map(|name| shown(name)).collect();
    let what = if names.len() == 1 { "the key" } else { "the keys" };
    format!("{what} {}", listed(&names, MOST_SHOWN))
}

/// `a list, a map or a text`
fn one_of(words: impl Iterator<Item = &'static str>) -> String {
    let words: Vec<_> = words.collect();
    match words.split_last() {
        Some((last, [])) => (*last).to_string(),
        Some((last, others)) => format!("{} or {last}", others.join(", ")),
        None => String::new(),
    }
}

fn with_article(kind: &str) -> String {
    let article = if kind.starts_with(['A', 'E', 'I', 'O', 'U']) {
        "an"
    } else {
        "a"
    };
    format!("{article} {}", shown(kind))
}

fn capital(message: String) -> String {
    // a path stays as it is written
    match message.strip_prefix("this ") {
        Some(rest) => format!("This {rest}"),
        None => message,
    }
}

impl Type {
    pub(super) fn words(self) -> &'static str {
        match self {
            Type::Map => "a map",
            Type::List => "a list",
            Type::Text => "a text",
            Type::Integer => "a whole number",
            Type::Number => "a number",
            Type::Boolean => "true or false",
            Type::Null => "null",
        }
    }

    pub(super) fn is(self, single: &Single) -> bool {
        match single {
            Single::Null => self == Type::Null,
            Single::Boolean(_) => self == Type::Boolean,
            Single::Number { is_whole, .. } => self == Type::Number || *is_whole && self == Type::Integer,
            Single::Text(_) => self == Type::Text,
        }
    }
}

impl Counted {
    fn words(self) -> &'static str {
        match self {
            Counted::Letters => "letters",
            Counted::Items => "items",
            Counted::Keys => "keys",
        }
    }
}

impl Count {
    fn words(self) -> String {
        match (self.least, self.most) {
            (Some(least), Some(most)) if least == most => format!("exactly {least}"),
            (Some(least), Some(most)) => format!("{least} to {most}"),
            (Some(least), None) => format!("at least {least}"),
            (None, Some(most)) => format!("at most {most}"),
            (None, None) => "any".into(),
        }
    }
}
