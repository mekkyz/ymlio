//! Compares a value with the rules of a schema.

use super::branches::nearest;
use super::kinds::Role;
use super::places::Places;
use super::rules::{Allowed, Count, Limit, Rules, Type};
use super::sources::At;
use super::values::Single;
use super::{Book, DEEPEST, INSTANCE};
use crate::parser::template::{branch_around, branches, definitions, version_checks};
use crate::reader::Meaning;
use crate::suggest::{closest, slip, typing_mistake};
use crate::text::Span;
use crate::tree::{Kind, NodeId, Tree};
use std::borrow::Cow;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// What does not fit.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum Mistake {
    /// The key, and the schemas that know other ones.
    UnknownKey(String, Vec<At>),
    WrongName(String),
    MissingKeys(Vec<String>),
    /// The key that asks for the other ones.
    MissingWith(String, Vec<String>),
    WrongType(Vec<Type>),
    /// The values that are allowed.
    WrongValue(Vec<Option<String>>),
    TooSmall(String, bool),
    TooLarge(String, bool),
    NoMultiple(String),
    /// What is counted, and how much of it there may be.
    WrongCount(Counted, Count),
    WrongForm,
    SameItem(usize),
    TooManyItems(usize),
    NothingContained(Count),
    /// Fits several schemas of which only one may fit.
    Several,
    Forbidden,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Counted {
    Letters,
    Items,
    Keys,
}

/// A mistake with its place in the file.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) struct Found {
    pub(super) node: NodeId,
    pub(super) mistake: Mistake,
}

/// The parts of a value that a schema says something about.
#[derive(Clone, Debug, Default)]
pub(super) struct Seen {
    all: bool,
    pub(super) keys: HashSet<NodeId>,
    /// The schemas with these keys.
    schemas: BTreeSet<At>,
    items: HashSet<NodeId>,
}

impl Seen {
    fn add(&mut self, other: &Seen) {
        self.all |= other.all;
        self.keys.extend(&other.keys);
        self.schemas.extend(&other.schemas);
        self.items.extend(&other.items);
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Outcome {
    pub(super) found: Vec<Found>,
    pub(super) seen: Seen,
    /// A part of the schema or of the value could not be read, so there can be more.
    is_guess: bool,
    /// The value has to be one of a few words, and a template writes it.
    is_open_word: bool,
    /// A map has such a value, so nobody knows which form of `anyOf` or `oneOf` it is.
    pub(super) has_open_word: bool,
}

impl Outcome {
    pub(super) fn fits(&self) -> bool {
        self.found.is_empty()
    }

    fn surely_fits(&self) -> bool {
        self.fits() && !self.is_guess
    }

    /// Nobody can say anything about the value.
    pub(super) fn unknown() -> Outcome {
        Outcome {
            seen: Seen {
                all: true,
                ..Seen::default()
            },
            is_guess: true,
            ..Outcome::default()
        }
    }

    /// A mistake in place of all that the parts of a schema say.
    pub(super) fn only(node: NodeId, mistake: Mistake) -> Outcome {
        Outcome {
            found: vec![Found { node, mistake }],
            ..Outcome::unknown()
        }
    }

    /// Of the same value.
    fn add(&mut self, other: Outcome) {
        self.seen.add(&other.seen);
        self.is_open_word |= other.is_open_word;
        self.has_open_word |= other.has_open_word;
        self.add_inner(other);
    }

    /// In a template, more can be there after it has run.
    fn add_if_complete(&mut self, is_complete: bool, found: Found) {
        if is_complete {
            self.found.push(found);
        } else {
            self.is_guess = true;
        }
    }

    fn add_unknown_key(&mut self, entry: &Entry, schemas: Vec<At>) {
        let mistake = Mistake::UnknownKey(entry.name.to_string(), schemas);
        self.found.push(Found {
            node: entry.key,
            mistake,
        });
    }

    /// Of a value in it.
    fn add_inner(&mut self, inner: Outcome) {
        self.is_guess |= inner.is_guess;
        self.found.extend(inner.found);
    }
}

/// How the words of a value are read.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Reading {
    Yaml12,
    Yaml11,
    /// The key of a map.
    Text,
}

struct Entry<'t> {
    name: Cow<'t, str>,
    key: NodeId,
    value: NodeId,
}

pub(super) struct Checker<'s, 't> {
    pub(super) book: &'s Book<'s>,
    pub(super) tree: &'t Tree<'t>,
    pub(super) places: Rc<Places<'t>>,
    /// The object of Kubernetes that is compared, and its kind.
    pub(super) object: Option<(NodeId, String)>,
    /// For each map the schemas that it was compared with.
    maps: HashMap<NodeId, HashSet<At>>,
    /// The keys that some schemas know together.
    known_names: RefCell<HashMap<Vec<At>, Rc<BTreeSet<String>>>>,
    /// Values that a `$ref` or an alias leads to are looked at only once. `None` while this is going on.
    done: HashMap<(At, NodeId, Option<Reading>), Option<Outcome>>,
    reading: Option<Reading>,
    /// Another program writes more into the file, so nobody knows what is missing.
    pub(super) is_open: bool,
    /// What a template writes in another place.
    definitions: Vec<Span>,
    branches: Vec<(usize, Option<Span>)>,
    /// What is only for some versions of Kubernetes.
    version_checks: Vec<Span>,
    pub(super) role: Role,
    depth: usize,
    pub(super) is_too_deep: bool,
}

impl<'s, 't> Checker<'s, 't> {
    pub(super) fn new(book: &'s Book<'s>, tree: &'t Tree<'t>) -> Checker<'s, 't> {
        let template = if tree.is_template() { tree.text() } else { "" };
        Checker {
            book,
            tree,
            places: Rc::new(Places::new(tree)),
            object: None,
            maps: HashMap::new(),
            known_names: RefCell::default(),
            done: HashMap::new(),
            reading: None,
            is_open: tree.is_template(),
            definitions: definitions(template),
            branches: branches(template),
            version_checks: version_checks(template),
            role: Role::Whole,
            depth: 0,
            is_too_deep: false,
        }
    }

    pub(super) fn check(&mut self, at: At, value: NodeId) -> Outcome {
        let Ok(node) = self.tree.resolve(value) else {
            return Outcome::unknown();
        };
        // only what has an anchor can contain itself or be there many times
        let has_anchor = |tree: &Tree, node| tree.node(node).anchor.is_some();
        if has_anchor(self.tree, node) || has_anchor(self.book.sources.tree(at), at.node) {
            return self.once(at, node);
        }
        self.at_depth(at, node)
    }

    fn at_depth(&mut self, at: At, node: NodeId) -> Outcome {
        if self.depth >= DEEPEST {
            self.is_too_deep = true;
            return Outcome::unknown();
        }
        self.depth += 1;
        let outcome = self.with_reading(at, node);
        self.depth -= 1;
        outcome
    }

    fn once(&mut self, at: At, node: NodeId) -> Outcome {
        let key = (at, node, self.reading);
        if self.done.contains_key(&key) {
            return self.known(&key);
        }
        self.done.insert(key, None);
        let outcome = self.at_depth(at, node);
        self.keep(key, outcome)
    }

    /// While a value is compared, nobody can say more about it.
    fn known(&self, key: &(At, NodeId, Option<Reading>)) -> Outcome {
        let known = self.done.get(key).cloned().flatten();
        known.unwrap_or_else(Outcome::unknown)
    }

    fn keep(&mut self, key: (At, NodeId, Option<Reading>), mut outcome: Outcome) -> Outcome {
        // ten aliases of a value with a mistake find it ten times
        let mut known = HashSet::new();
        outcome.found.retain(|found| known.insert(found.clone()));
        self.done.insert(key, Some(outcome.clone()));
        outcome
    }

    /// Older programs read words such as `yes` in another way, so it is enough if one of the two readings fits.
    fn with_reading(&mut self, at: At, node: NodeId) -> Outcome {
        if self.reading.is_none() && self.tree.node(node).kind == Kind::Scalar {
            self.with_both_readings(at, node)
        } else {
            self.compare(at, node)
        }
    }

    fn with_both_readings(&mut self, at: At, node: NodeId) -> Outcome {
        self.reading = Some(Reading::Yaml12);
        let mut outcome = self.compare(at, node);
        let is_more_than_text = !matches!(self.tree.reading(node).yaml11, Meaning::Text);
        if !outcome.fits() && is_more_than_text && self.tree.reading(node).is_ambiguous() {
            self.reading = Some(Reading::Yaml11);
            let other = self.compare(at, node);
            if other.fits() {
                outcome = other;
            }
        }
        self.reading = None;
        outcome
    }

    fn single(&self, node: NodeId) -> Single<'t> {
        let reading = self.tree.reading(node);
        let meaning = match self.reading {
            Some(Reading::Text) => Meaning::Text,
            Some(Reading::Yaml11) => reading.yaml11,
            _ => reading.yaml12,
        };
        Single::of(self.tree, node, meaning)
    }

    fn compare(&mut self, at: At, node: NodeId) -> Outcome {
        let rules = self.book.rules(at);
        let mut outcome = Outcome::default();
        if let Some(Ok(target)) = rules.reference.as_ref().filter(|_| rules.always.is_none()) {
            let target = self.once(*target, node);
            outcome.add(target);
        }
        if self.compare_itself(&rules, node, &mut outcome) {
            return outcome;
        }
        match self.tree.node(node).kind {
            Kind::Map => self.compare_map(&rules, at, node, &mut outcome),
            Kind::List => self.compare_list(&rules, node, &mut outcome),
            Kind::Scalar | Kind::Alias => {
                self.compare_single(&rules, node, &mut outcome);
            }
        }
        self.compare_parts(&rules, node, &mut outcome);
        self.compare_unseen(&rules, node, &mut outcome);
        outcome
    }

    /// Without the values in it. True if there is nothing more to compare. What comes back before the next level starts
    /// is in functions of its own, because the stack has to hold all levels.
    fn compare_itself(&self, rules: &Rules, node: NodeId, outcome: &mut Outcome) -> bool {
        let found = |mistake| Found { node, mistake };
        if let Some(is_fine) = rules.always {
            if !is_fine {
                outcome.found.push(found(Mistake::Forbidden));
            }
            return true;
        }
        if matches!(rules.reference, Some(Err(_))) {
            outcome.add(Outcome::unknown());
        }
        if self.stands_for_something(node) {
            outcome.add(Outcome::unknown());
            outcome.is_open_word |= !rules.allowed.is_empty();
            return true;
        }
        if !rules.types.is_empty() && !rules.types.iter().any(|one| self.is_a(node, *one)) {
            if self.is_behind_action(node) || self.is_placeholder(node) {
                outcome.add(Outcome::unknown());
            } else {
                outcome.found.push(found(Mistake::WrongType(rules.types.clone())));
            }
            return true;
        }
        for allowed in &rules.allowed {
            if !self.is_allowed(node, allowed) {
                outcome.found.push(found(Mistake::WrongValue(allowed.shown.clone())));
            }
        }
        false
    }

    /// What no other keyword has looked at.
    fn compare_unseen(&mut self, rules: &Rules, node: NodeId, outcome: &mut Outcome) {
        if let Some(schema) = rules.unseen_properties {
            for entry in self.entries(node) {
                if !outcome.seen.all && outcome.seen.keys.insert(entry.key) {
                    let schemas = outcome.seen.schemas.iter().copied().collect();
                    self.other_entry(schema, &entry, schemas, outcome);
                }
            }
        }
        if let Some(schema) = rules.unseen_items {
            for item in self.items(node) {
                if !outcome.seen.all && outcome.seen.items.insert(item) {
                    self.check_inner(schema, item, outcome);
                }
            }
        }
    }

    /// Another schema for the same value.
    fn check_too(&mut self, at: At, node: NodeId, outcome: &mut Outcome) {
        let part = self.check(at, node);
        outcome.add(part);
    }

    /// A value in the one that is compared.
    fn check_inner(&mut self, at: At, value: NodeId, outcome: &mut Outcome) {
        let inner = self.check(at, value);
        outcome.add_inner(inner);
    }

    /// True for a tag such as `!include`, a template action, a variable and the code of ytt. Only another program knows the value.
    fn stands_for_something(&self, node: NodeId) -> bool {
        let own = self.tree.node(node);
        let is_replaced = || {
            let rest = self.tree.text().get(own.span.end as usize..).unwrap_or_default();
            let line = rest.lines().next().unwrap_or_default();
            self.is_open && own.kind == Kind::Scalar && line.contains(" #@")
        };
        let has_marks = || own.kind == Kind::Scalar && self.tree.raw(own.span).contains("{{");
        let has_variable = || own.kind == Kind::Scalar && has_variable(&self.tree.value(node));
        self.tree.has_own_tag(node)
            || own.has_action
            || self.tree.bare_action(node).is_some()
            || has_marks()
            || has_variable()
            || is_replaced()
    }

    /// True for `YOUR_KEY`, `[YOUR_KEY]` and `{YOUR_KEY: ""}`, which a script or a person replaces.
    fn is_placeholder(&self, node: NodeId) -> bool {
        let is_word = |node: NodeId| {
            let own = self.tree.node(node);
            own.kind == Kind::Scalar && (is_placeholder(&self.tree.value(node)) || self.stands_for_something(node))
        };
        match self.tree.node(node).kind {
            Kind::Scalar => is_word(node),
            Kind::List => {
                let mut items = self.tree.children(node);
                items.next().is_some_and(is_word) && items.next().is_none()
            }
            Kind::Map => {
                let mut entries = self.tree.entries(node);
                let first = entries.next();
                first.is_some_and(|(key, value)| is_word(key) && self.is_nothing(value)) && entries.next().is_none()
            }
            Kind::Alias => false,
        }
    }

    /// True for an empty text and for null.
    fn is_nothing(&self, value: NodeId) -> bool {
        self.tree.node(value).kind == Kind::Scalar && (self.tree.value(value).is_empty() || self.is_null(value))
    }

    /// Unlike a value, a key such as `$ref` can really have this name.
    fn is_open_key(&self, entry: &Entry) -> bool {
        let is_name = entry.name.strip_prefix('$').is_some_and(is_name);
        self.stands_for_something(entry.key) && !is_name || is_placeholder(&entry.name) && self.is_nothing(entry.value)
    }

    fn is_null(&self, value: NodeId) -> bool {
        !self.stands_for_something(value) && self.tree.is_tagged(value, "null")
    }

    /// True if a template writes something between the key and its value, such as the first items of a list.
    fn is_behind_action(&self, node: NodeId) -> bool {
        let around = self.tree.parent(node).filter(|_| self.tree.is_template());
        let mut entries = around.into_iter().flat_map(|around| self.tree.entries(around));
        let key = entries.find(|(_, value)| *value == node).map(|(key, _)| key);
        key.is_some_and(|key| {
            let between = Span {
                start: self.tree.node(key).span.end,
                end: self.tree.node(node).outer_start,
            };
            self.tree.raw(between).contains("{{")
        })
    }

    /// True for a part of `collection` that the template writes in another place.
    fn is_elsewhere(&self, collection: NodeId, part: NodeId) -> bool {
        let span = self.tree.node(part).outer();
        self.definitions.iter().any(|definition| definition.contains(span))
            || self.branch_end(collection).is_some_and(|end| span.start >= end)
            || self.version_checks.iter().any(|check| {
                let is_in = |place| check.start <= place && place < check.end;
                is_in(span.start) && !is_in(self.start(collection))
            })
    }

    /// The start of a map or a list, or of the key in front of it.
    fn start(&self, collection: NodeId) -> u32 {
        self.tree.node(self.places.start(collection)).outer_start
    }

    /// Where the branch ends in which the key of a map or a list stands. What follows at the same indentation, such as in the
    /// `else`, belongs to something else.
    fn branch_end(&self, collection: NodeId) -> Option<u32> {
        if self.branches.len() < 2 {
            return None;
        }
        self.tree.parent(collection)?;
        let start = self.start(collection) as usize;
        branch_around(&self.branches, start).map(|branch| branch.end)
    }

    fn is_a(&self, node: NodeId, wanted: Type) -> bool {
        match self.tree.node(node).kind {
            Kind::Map => wanted == Type::Map,
            Kind::List => wanted == Type::List,
            Kind::Alias => true,
            Kind::Scalar => wanted.is(&self.single(node)),
        }
    }

    fn is_allowed(&self, node: NodeId, allowed: &Allowed) -> bool {
        let mut values = self.book.values.borrow_mut();
        let number = if self.tree.node(node).kind == Kind::Scalar {
            values.of_single(self.single(node))
        } else {
            values.number(self.tree, INSTANCE, node)
        };
        allowed.numbers.contains(&number)
    }

    fn compare_single(&self, rules: &Rules, node: NodeId, outcome: &mut Outcome) {
        let mut add = |mistake| outcome.found.push(Found { node, mistake });
        match self.single(node) {
            Single::Number { value: Some(value), .. } => {
                let is_right = |limit: &Limit, order: Ordering| order.is_gt() || order.is_eq() && !limit.is_exclusive;
                for least in rules
                    .least
                    .iter()
                    .filter(|least| !is_right(least, value.cmp(&least.value)))
                {
                    add(Mistake::TooSmall(least.value.to_string(), least.is_exclusive));
                }
                for most in rules.most.iter().filter(|most| !is_right(most, most.value.cmp(&value))) {
                    add(Mistake::TooLarge(most.value.to_string(), most.is_exclusive));
                }
                if let Some(step) = rules.step.as_ref().filter(|step| !value.is_multiple_of(step)) {
                    add(Mistake::NoMultiple(step.to_string()));
                }
            }
            Single::Text(text) => {
                if !rules.letters.allows(text.chars().count()) {
                    add(Mistake::WrongCount(Counted::Letters, rules.letters));
                }
                let usual = || rules.usual_words.iter().map(String::as_str);
                if typing_mistake(&text, usual()).is_some() && !usual().any(|word| word == text) {
                    add(Mistake::WrongValue(
                        rules.usual_words.iter().cloned().map(Some).collect(),
                    ));
                }
                match rules.pattern.as_ref().map(|pattern| pattern.fits(&text)) {
                    Some(Some(false)) => add(Mistake::WrongForm),
                    Some(None) => outcome.is_guess = true,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// True for `$patch` and the like in a patch for Kustomize, for what SOPS adds to an encrypted object, and for an expression of
    /// Chainsaw such as `(length(spec.containers))`.
    fn is_for_tools(&self, map: NodeId, entry: &Entry, rules: &Rules) -> bool {
        let is_object = || self.object.as_ref().is_some_and(|(object, _)| *object == map);
        let is_other = self.book.is_kubernetes && !rules.properties.contains_key(&*entry.name);
        is_other && (entry.name.starts_with(['$', '(', '~']) || entry.name == "sops" && is_object())
    }

    /// In a map that takes every key, a key is only wrong if it is a typing mistake or belongs one level further out.
    fn misplaced(&self, rules: &Rules, map: NodeId, entries: &[Entry]) -> HashSet<NodeId> {
        let Some(others) = &rules.other_names else {
            return HashSet::new();
        };
        let is_there = |known: &str| entries.iter().any(|entry| entry.name == known);
        let known: Vec<&str> = rules.properties.keys().chain(others).map(String::as_str).collect();
        let free: Vec<&str> = known.iter().copied().filter(|known| !is_there(known)).collect();
        let around = self.map_around(map).map(|around| self.all_names(around));
        let is_wrong = |entry: &&Entry| {
            let name = &*entry.name;
            let is_similar = || closest(name, free.iter().copied()).is_some() || slip(name, &free).is_some();
            !known.contains(&name) && (is_similar() || around.as_ref().is_some_and(|names| names.contains(name)))
        };
        entries.iter().filter(is_wrong).map(|entry| entry.key).collect()
    }

    fn map_around(&self, map: NodeId) -> Option<NodeId> {
        let mut around = self.tree.parent(map)?;
        while self.tree.node(around).kind == Kind::List {
            around = self.tree.parent(around)?;
        }
        Some(around)
    }

    /// The map around this one if only that one has such a key.
    pub(super) fn belongs_around(&self, map: NodeId, name: &str) -> Option<NodeId> {
        self.map_around(map)
            .filter(|around| self.all_names(*around).contains(name))
    }

    /// The only value that a key of a map can have, and whether it is a text.
    pub(super) fn only_value(&self, map: NodeId, key: &str) -> Option<(String, bool)> {
        self.agreed(map, key, |rules| {
            rules
                .allowed
                .iter()
                .filter_map(|allowed| allowed.only.as_ref())
                .collect()
        })
    }

    /// The default of a key of a map, and whether it is a text.
    pub(super) fn default_value(&self, map: NodeId, key: &str) -> Option<(String, bool)> {
        self.agreed(map, key, |rules| rules.default.iter().collect())
    }

    /// What the schemas of a key say, if all of them say the same.
    fn agreed(&self, map: NodeId, key: &str, said: impl Fn(&Rules) -> Vec<&(String, bool)>) -> Option<(String, bool)> {
        let schemas = self.maps.get(&map)?.iter();
        let rules = schemas.map(|at| self.book.rules(*at));
        let mut open: Vec<At> = rules.filter_map(|rules| rules.properties.get(key).copied()).collect();
        let (mut seen, mut found) = (HashSet::new(), None);
        while let Some(at) = open.pop().filter(|_| seen.len() < super::DEEPEST) {
            if !seen.insert(at) {
                continue;
            }
            let rules = self.book.rules(at);
            open.extend(rules.reference.iter().filter_map(|target| target.as_ref().ok()));
            open.extend(&rules.all);
            for value in said(&rules) {
                if found.as_ref().is_some_and(|known| known != value) {
                    return None;
                }
                found = Some(value.clone());
            }
        }
        found
    }

    /// All keys that the schemas of a map know, whatever form is meant.
    pub(super) fn all_names(&self, map: NodeId) -> Rc<BTreeSet<String>> {
        self.names(self.maps.get(&map).into_iter().flatten())
    }

    pub(super) fn names<'a>(&self, schemas: impl IntoIterator<Item = &'a At>) -> Rc<BTreeSet<String>> {
        let mut schemas: Vec<At> = schemas.into_iter().copied().collect();
        schemas.sort();
        let mut known = self.known_names.borrow_mut();
        if let Some(names) = known.get(&schemas) {
            return Rc::clone(names);
        }
        let names = schemas.iter().flat_map(|at| self.book.rules(*at).names());
        let names: Rc<BTreeSet<String>> = Rc::new(names.collect());
        known.insert(schemas, Rc::clone(&names));
        names
    }

    fn compare_map(&mut self, rules: &Rules, at: At, map: NodeId, outcome: &mut Outcome) {
        if !rules.properties.is_empty() {
            self.maps.entry(map).or_default().insert(at);
            outcome.seen.schemas.insert(at);
        }
        let (mut entries, is_complete) = self.known_entries(rules, map, outcome);
        let misplaced = self.misplaced(rules, map, &entries);
        for entry in &entries {
            if self.is_as_if_missing(rules, entry) {
                outcome.seen.keys.insert(entry.key);
                continue;
            }
            self.compare_entry(rules, at, entry, misplaced.contains(&entry.key), outcome);
            if let Some(schema) = rules.names {
                self.compare_name(schema, entry, outcome);
            }
        }
        // null takes a key out of the values of Helm
        if self.book.is_for_values {
            entries.retain(|entry| !self.is_null(entry.value));
        }
        self.look_for_keys(rules, map, &entries, is_complete, outcome);
        for (key, schema) in &rules.schemas_with {
            if entries.iter().any(|entry| entry.name == *key) {
                self.check_too(*schema, map, outcome);
            }
        }
    }

    /// The entries that can be compared, and if there cannot be more.
    fn known_entries(&self, rules: &Rules, map: NodeId, outcome: &mut Outcome) -> (Vec<Entry<'t>>, bool) {
        let mut entries = self.entries(map);
        let all = entries.len();
        entries.retain(|entry| !self.is_open_key(entry) && !self.is_for_tools(map, entry, rules));
        for entry in entries.iter_mut().filter(|_| self.book.is_for_go) {
            let is_same = |known: &&String| known.eq_ignore_ascii_case(&entry.name);
            if !rules.properties.contains_key(&*entry.name)
                && let Some(known) = rules.properties.keys().find(is_same)
            {
                entry.name = known.clone().into();
            }
        }
        // --set or another file can bring more values
        let is_complete = !self.is_open && !self.book.is_for_values && entries.len() == all;
        if !rules.keys.allows(entries.len()) {
            let mistake = Mistake::WrongCount(Counted::Keys, rules.keys);
            outcome.add_if_complete(is_complete, Found { node: map, mistake });
        }
        (entries, is_complete)
    }

    /// Many programs take null for a key that is not there.
    fn is_as_if_missing(&self, rules: &Rules, entry: &Entry) -> bool {
        let is_optional = || self.book.is_null_nothing && !rules.required.iter().any(|key| *key == entry.name);
        let is_empty = || self.is_null(entry.value) || self.book.is_for_go && self.is_nothing(entry.value);
        if !(self.book.is_for_values || is_optional()) || !is_empty() {
            return false;
        }
        let others = rules.other_properties;
        let is_unknown = others.is_some_and(|at| self.book.rules(at).always == Some(false));
        !is_unknown || rules.properties.contains_key(&*entry.name)
    }

    fn compare_entry(&mut self, rules: &Rules, at: At, entry: &Entry, is_misplaced: bool, outcome: &mut Outcome) {
        let mut is_known = false;
        if let Some(schema) = rules.properties.get(&*entry.name) {
            is_known = true;
            self.check_property(*schema, entry.value, outcome);
        }
        for (pattern, schema) in &rules.patterns {
            let fits = pattern.fits(&entry.name);
            is_known |= fits != Some(false);
            outcome.is_guess |= fits.is_none();
            if fits == Some(true) {
                self.check_inner(*schema, entry.value, outcome);
            }
        }
        if !is_known && is_misplaced {
            is_known = true;
            outcome.add_unknown_key(entry, vec![at]);
        }
        if let Some(schema) = rules.other_properties.filter(|_| !is_known) {
            is_known = true;
            self.other_entry(schema, entry, vec![at], outcome);
        }
        if let Some(names) = rules.closed.as_ref().filter(|_| !is_known) {
            is_known = true;
            if !names.iter().any(|name| *name == entry.name) {
                outcome.add_unknown_key(entry, vec![at]);
            }
        }
        if is_known {
            outcome.seen.keys.insert(entry.key);
        }
    }

    fn check_property(&mut self, at: At, value: NodeId, outcome: &mut Outcome) {
        let value = self.check(at, value);
        outcome.has_open_word |= value.is_open_word;
        outcome.add_inner(value);
    }

    fn compare_name(&mut self, schema: At, entry: &Entry, outcome: &mut Outcome) {
        let around = self.reading.replace(Reading::Text);
        let name = self.check(schema, entry.key);
        self.reading = around;
        outcome.is_guess |= name.is_guess;
        if !name.fits() {
            outcome.found.push(Found {
                node: entry.key,
                mistake: Mistake::WrongName(entry.name.to_string()),
            });
        }
    }

    fn look_for_keys(&self, rules: &Rules, map: NodeId, entries: &[Entry], is_complete: bool, outcome: &mut Outcome) {
        let found = |mistake| Found { node: map, mistake };
        let has = |name: &String| entries.iter().any(|entry| entry.name == *name);
        let missing = |names: &[String]| names.iter().filter(|name| !has(name)).cloned().collect::<Vec<_>>();
        let lacking = missing(&rules.required);
        if !lacking.is_empty() {
            outcome.add_if_complete(is_complete, found(Mistake::MissingKeys(lacking)));
        }
        for (key, others) in rules.required_with.iter().filter(|(key, _)| has(key)) {
            let lacking = missing(others);
            if !lacking.is_empty() {
                outcome.add_if_complete(is_complete, found(Mistake::MissingWith(key.clone(), lacking)));
            }
        }
    }

    /// An entry that no other keyword knows.
    fn other_entry(&mut self, schema: At, entry: &Entry, around: Vec<At>, outcome: &mut Outcome) {
        if self.book.rules(schema).always == Some(false) {
            outcome.add_unknown_key(entry, around);
        } else {
            self.check_inner(schema, entry.value, outcome);
        }
    }

    fn compare_list(&mut self, rules: &Rules, list: NodeId, outcome: &mut Outcome) {
        let items = self.items(list);
        let is_complete = !self.is_open;
        let found = |mistake| Found { node: list, mistake };
        if !rules.items.allows(items.len()) {
            let mistake = Mistake::WrongCount(Counted::Items, rules.items);
            outcome.add_if_complete(is_complete, found(mistake));
        }
        let first = rules.first_items.len();
        if first > 0 && !is_complete {
            outcome.add(Outcome::unknown());
            return;
        }
        for (index, item) in items.iter().enumerate() {
            let Some(schema) = rules.first_items.get(index).copied().or(rules.other_items) else {
                continue;
            };
            outcome.seen.items.insert(*item);
            if index >= first && first > 0 && self.book.rules(schema).always == Some(false) {
                outcome.found.push(Found {
                    node: *item,
                    mistake: Mistake::TooManyItems(first),
                });
                continue;
            }
            self.check_inner(schema, *item, outcome);
        }
        if let Some(schema) = rules.contained {
            self.look_for(schema, rules, list, outcome);
        }
        if rules.is_unique {
            self.look_for_twins(&items, is_complete, outcome);
        }
    }

    fn look_for_twins(&self, items: &[NodeId], is_complete: bool, outcome: &mut Outcome) {
        let mut known: HashMap<usize, usize> = HashMap::new();
        for (index, item) in items.iter().enumerate() {
            let number = self.book.values.borrow_mut().number(self.tree, INSTANCE, *item);
            if let Some(first) = known.insert(number, index) {
                let mistake = Mistake::SameItem(first);
                outcome.add_if_complete(is_complete, Found { node: *item, mistake });
            }
        }
    }

    fn look_for(&mut self, schema: At, rules: &Rules, list: NodeId, outcome: &mut Outcome) {
        let (mut sure, mut possible) = (0, 0);
        for item in self.items(list) {
            let part = self.check(schema, item);
            sure += usize::from(part.surely_fits());
            possible += usize::from(part.fits());
            if part.fits() && rules.knows_contained {
                outcome.seen.items.insert(item);
            }
        }
        let (least, most) = (rules.contained_count.least.unwrap_or(1), rules.contained_count.most);
        if possible < least || most.is_some_and(|most| sure > most) {
            let mistake = Mistake::NothingContained(Count {
                least: Some(least),
                most,
            });
            outcome.add_if_complete(!self.is_open, Found { node: list, mistake });
        } else {
            outcome.is_guess |= sure < least || most.is_some_and(|most| possible > most);
        }
    }

    /// True if these schemas ask for a key that is not there and that the API server adds.
    fn depends_on_added(&self, rules: &Rules, map: NodeId, schemas: &[At]) -> bool {
        let is_asked = |name: &String| {
            let mut schemas = schemas.iter().map(|at| self.book.rules(*at));
            schemas.any(|rules| rules.properties.contains_key(name) || rules.required.contains(name))
        };
        let mut added = rules.added.iter().filter(|name| is_asked(name)).peekable();
        added.peek().is_some() && {
            let entries = self.entries(map);
            added.any(|name| entries.iter().all(|entry| entry.name != *name))
        }
    }

    /// The keywords that put other schemas together.
    fn compare_parts(&mut self, rules: &Rules, node: NodeId, outcome: &mut Outcome) {
        for schema in &rules.all {
            self.check_too(*schema, node, outcome);
        }
        for (schemas, is_only_one) in [(&rules.any, false), (&rules.one, true)] {
            if self.depends_on_added(rules, node, schemas) {
                outcome.is_guess = true;
            } else if !schemas.is_empty() {
                let mut parts = Vec::with_capacity(schemas.len());
                for schema in schemas {
                    parts.push(self.check(*schema, node));
                }
                self.choose(parts, is_only_one, node, outcome);
            }
        }
        if let Some(schema) = rules.not {
            self.check_not(schema, rules, node, outcome);
        }
        if let Some(schema) = rules.condition {
            self.compare_condition(schema, rules, node, outcome);
        }
    }

    /// What the schemas of an `anyOf` or a `oneOf` say together.
    fn choose(&self, parts: Vec<Outcome>, is_only_one: bool, node: NodeId, outcome: &mut Outcome) {
        let (fitting, others): (Vec<_>, Vec<_>) = parts.into_iter().partition(Outcome::fits);
        if fitting.is_empty() {
            outcome.add(nearest(self, node, others));
            return;
        }
        let sure = fitting.iter().filter(|part| part.surely_fits()).count();
        if is_only_one && sure > 1 {
            let mistake = Mistake::Several;
            outcome.found.push(Found { node, mistake });
        }
        for mut part in fitting {
            // one form of anyOf is enough, whatever the other ones are
            part.is_guess &= is_only_one || sure == 0;
            outcome.add(part);
        }
    }

    fn check_not(&mut self, schema: At, rules: &Rules, node: NodeId, outcome: &mut Outcome) {
        let part = self.check(schema, node);
        if self.depends_on_added(rules, node, &[schema]) {
            outcome.is_guess = true;
        } else if part.surely_fits() {
            let mistake = Mistake::Forbidden;
            outcome.found.push(Found { node, mistake });
        } else {
            outcome.is_guess |= part.fits();
        }
    }

    fn compare_condition(&mut self, schema: At, rules: &Rules, node: NodeId, outcome: &mut Outcome) {
        let condition = self.check(schema, node);
        let next = if condition.surely_fits() {
            rules.then
        } else if condition.fits() {
            None
        } else {
            rules.otherwise
        };
        if condition.fits() {
            outcome.add(condition);
        }
        if let Some(schema) = next {
            self.check_too(schema, node, outcome);
        }
    }

    /// An object that is stored needs a name, or the start of one in `generateName`. The schemas of Kubernetes do not say so.
    pub(super) fn lacks_name(&self, object: NodeId) -> Option<Found> {
        // $patch makes a patch out of it
        let is_open_entry = |entry: &Entry| self.is_open_key(entry) || entry.name.starts_with('$');
        let is_open = |entries: &[Entry]| entries.iter().any(is_open_entry);
        let lacks = |node, key: &str| Found {
            node,
            mistake: Mistake::MissingKeys(vec![key.into()]),
        };
        let entries = self.entries(object);
        if self.role != Role::Whole || self.is_open || is_open(&entries) {
            return None;
        }
        let Some(metadata) = entries.iter().find(|entry| entry.name == "metadata") else {
            return Some(lacks(object, "metadata"));
        };
        let metadata = self.tree.resolve(metadata.value).ok()?;
        let is_known = self.tree.node(metadata).kind == Kind::Map || self.is_null(metadata);
        if !is_known || self.stands_for_something(metadata) || self.is_placeholder(metadata) {
            return None;
        }
        let entries = self.entries(metadata);
        let is_name = |entry: &Entry| matches!(&*entry.name, "name" | "generateName") && !self.is_nothing(entry.value);
        (!is_open(&entries) && !entries.iter().any(is_name)).then(|| lacks(metadata, "name"))
    }

    fn items(&self, list: NodeId) -> Vec<NodeId> {
        let is_list = self.tree.node(list).kind == Kind::List;
        let items = self.tree.children(list).filter(|_| is_list);
        items.filter(|item| !self.is_elsewhere(list, *item)).collect()
    }

    /// Also the entries that a merge key brings along. The keys of the map itself come first.
    fn entries(&self, map: NodeId) -> Vec<Entry<'t>> {
        let (mut found, mut names) = (Vec::new(), BTreeSet::new());
        let (mut open, mut visited) = (vec![map], HashSet::new());
        while let Some(map) = open.pop() {
            if !visited.insert(map) {
                continue;
            }
            let mut merged = Vec::new();
            let is_first = visited.len() == 1;
            for (key, value) in self.tree.entries(map) {
                if self.is_elsewhere(map, key) {
                    continue;
                }
                if self.tree.is_merge_key(key) {
                    merged.extend(self.tree.merged_maps(value));
                    continue;
                }
                let name = self.tree.value(key);
                if names.insert(name.clone()) || is_first {
                    found.push(Entry { name, key, value });
                }
            }
            open.extend(merged.into_iter().rev());
        }
        found
    }
}

/// True if ytt completes a document. It has its code in comments in it and above it, such as `name: #@ data.values.name`.
pub(super) fn has_code(tree: &Tree, document: usize) -> bool {
    let documents = tree.documents();
    let text = tree.text();
    let before = document.checked_sub(1).and_then(|before| documents.get(before));
    let start = before.map_or(0, |before| before.span.end as usize);
    let next = documents.get(document + 1);
    let end = next.map_or(text.len(), |next| next.span.start as usize);
    let mut lines = text.get(start..end).unwrap_or_default().lines();
    lines.any(|line| line.trim_start().starts_with("#@") || line.contains(" #@"))
}

/// Such as `${PORT:-80}`, `$PORT` and `$[[ inputs.port ]]`, which Compose, Flux, envsubst or GitLab fill in.
fn has_variable(text: &str) -> bool {
    text.contains("${") || text.contains("$[[") || text.strip_prefix('$').is_some_and(is_name)
}

/// Capital letters with `_` between them, such as `YOUR_KEY`, and words such as `<your key>`.
fn is_placeholder(text: &str) -> bool {
    if text.len() > 2 && text.starts_with('<') && text.ends_with('>') {
        return true;
    }
    let is_right = |sign: char| sign.is_ascii_uppercase() || sign.is_ascii_digit() || sign == '_';
    text.contains('_') && text.starts_with(|first: char| first.is_ascii_uppercase()) && text.chars().all(is_right)
}

fn is_name(text: &str) -> bool {
    text.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')
        && text.chars().all(|sign| sign.is_ascii_alphanumeric() || sign == '_')
}

impl Count {
    fn allows(&self, count: usize) -> bool {
        self.least.is_none_or(|least| count >= least) && self.most.is_none_or(|most| count <= most)
    }
}
