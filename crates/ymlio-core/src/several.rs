//! Addresses that lead to several places: `[*]` is every entry of a map or a list, `[**]` is any depth.

use crate::address::Address;
use crate::find::Found;
use crate::path::{Path, Step, Typed};
use crate::problem::{Problem, Result};
use crate::suggest::keys;
use crate::tree::{Kind, NodeId, Tree};
use std::collections::{HashMap, HashSet};

/// The entry that a star stands for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct StarEntry {
    /// Of the way there.
    length: usize,
    value: NodeId,
    is_shared: bool,
}

/// A place that an address leads to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Match {
    /// The path of the value. If nothing is there, of the entry that does not have it.
    pub path: Path,
    /// `None` if nothing is there.
    pub found: Option<Found>,
    entries: Vec<StarEntry>,
}

impl Match {
    /// The entry of a `[*]`, or the map in which `[**]` found the key. Stars count from 1.
    pub fn entry(&self, star: usize) -> Option<NodeId> {
        self.star(star).map(|entry| entry.value)
    }

    /// True if the way to the entry leads through an alias or a merge key.
    pub fn is_shared_entry(&self, star: usize) -> bool {
        self.star(star).is_some_and(|entry| entry.is_shared)
    }

    fn star(&self, star: usize) -> Option<&StarEntry> {
        self.entries.get(star.checked_sub(1)?)
    }

    /// The path of the same entry.
    pub fn entry_path(&self, star: usize) -> Option<Path> {
        let length = self.star(star)?.length;
        Some(self.path.steps().iter().take(length).cloned().collect())
    }
}

/// The way of one match so far.
#[derive(Clone)]
struct Way {
    steps: Vec<Step>,
    found: Option<Found>,
    entries: Vec<StarEntry>,
}

impl Way {
    fn with(&self, steps: impl IntoIterator<Item = Step>, found: Found) -> Way {
        Way {
            steps: self.steps.iter().cloned().chain(steps).collect(),
            found: Some(found),
            entries: self.entries.clone(),
        }
    }

    fn path(&self) -> Path {
        self.steps.iter().cloned().collect()
    }

    /// Nothing is there, so the path ends at the last entry.
    fn without_value(mut self) -> Way {
        self.steps.truncate(self.entries.last().map_or(0, |entry| entry.length));
        self.found = None;
        self
    }
}

fn is_star(typed: &Typed) -> bool {
    matches!(typed, Typed::Every | Typed::Anywhere)
}

impl Address {
    /// The number of `[*]` and `[**]`.
    pub fn count_stars(&self) -> usize {
        self.0.iter().filter(|typed| is_star(typed)).count()
    }

    /// The number of stars that both addresses start with.
    pub fn count_shared_stars(&self, other: &Address) -> usize {
        let same = self.0.iter().zip(&other.0).take_while(|(one, two)| one == two);
        same.filter(|(typed, _)| is_star(typed)).count()
    }

    /// The steps up to this star, which count from 1, and the ones behind it.
    pub fn split_at_star(&self, star: usize) -> (Address, Address) {
        let mut stars = self.0.iter().enumerate().filter(|(_, typed)| is_star(typed));
        let end = star.checked_sub(1).and_then(|before| stars.nth(before));
        let (start, rest) = self.0.split_at(end.map_or(0, |(place, _)| place + 1));
        (Address(start.to_vec()), Address(rest.to_vec()))
    }

    /// `[key=value]` is an item of a list. This is the path with `[*]` and the condition that ask the same in a map.
    pub fn for_entries_of_map(&self) -> Option<(Address, String)> {
        let is_item = |typed: &Typed| matches!(typed, Typed::Item { .. });
        let place = self.0.iter().position(is_item)?;
        let (before, rest) = self.0.split_at(place);
        let Some((Typed::Item { key, value }, rest)) = rest.split_first() else {
            return None;
        };
        if value.is_empty() || rest.iter().any(is_item) {
            return None;
        }
        let entries = || before.iter().cloned().chain([Typed::Every]);
        let path = entries().chain(rest.iter().cloned()).collect();
        let asked = entries().chain([Typed::Step(Step::Key(key.clone()))]).collect();
        Some((Address(path), format!("{}={value}", Address(asked))))
    }

    /// The steps in front of the first star, and the ones from there on.
    pub fn split_before_stars(&self) -> (Address, Address) {
        let end = self.0.iter().position(is_star).unwrap_or(self.0.len());
        let (start, rest) = self.0.split_at(end);
        (Address(start.to_vec()), Address(rest.to_vec()))
    }

    /// The same address without its last star and all behind it.
    pub fn before_last_star(&self) -> Address {
        let end = self.0.iter().rposition(is_star).unwrap_or(self.0.len());
        Address(self.0.iter().take(end).cloned().collect())
    }

    /// The same address with `[**]` in place of its last star, so that it leads only to what is there.
    pub fn only_existing(&self) -> Address {
        let mut steps = self.0.clone();
        if let Some(star) = steps.iter_mut().rfind(|typed| is_star(typed)) {
            *star = Typed::Anywhere;
        }
        Address(steps)
    }

    /// The address without its last step, as long as a step behind the last star is left.
    pub fn parent_behind_stars(&self) -> Option<Address> {
        let (last, before) = self.0.split_last()?;
        let is_behind = !is_star(last) && !is_star(before.last()?);
        is_behind.then(|| Address(before.to_vec()))
    }

    /// Other steps behind these ones.
    pub fn join(&self, rest: &Address) -> Address {
        Address(self.0.iter().chain(&rest.0).cloned().collect())
    }

    /// True if the last star is `[**]`, which leads only to what is there.
    pub fn is_only_for_existing(&self) -> bool {
        self.0.iter().rfind(|typed| is_star(typed)) == Some(&Typed::Anywhere)
    }
}

impl Tree<'_> {
    /// All places that an address leads to, from top to bottom, also the entries of `[*]` that lack the steps behind it.
    pub fn matches(&self, document: usize, address: &Address) -> Result<Vec<Match>> {
        if self.is_template() && address.count_stars() > 0 {
            let message = format!("{address} needs all entries, and only the running template knows them");
            let hint = "name one path, or take the text that the template produces";
            return Err(Problem::new("wrong-path", message, hint));
        }
        let (start, rest) = address.split_before_stars();
        let path = self.locate(document, &start)?;
        let found = self.find(document, &path)?;
        if rest.0.first() == Some(&Typed::Every) {
            let value = self.resolve(found.value)?;
            if self.node(value).kind == Kind::Scalar && !self.is_tagged(value, "null") {
                let message = format!("{} is {}, so it has no entries", path.name(), self.describe(value));
                return Err(Problem::new("not-a-map", message, "leave out the [*] behind it").at(self.place_of(value)));
            }
        }
        let way = Way {
            steps: path.steps().to_vec(),
            found: Some(found),
            entries: Vec::new(),
        };
        let found = self.follow(way, &rest.0)?;
        Ok(found.into_iter().map(Match::from).collect())
    }

    /// The values that an address leads to from a node on.
    pub fn values_below(&self, node: NodeId, address: &Address) -> Result<Vec<NodeId>> {
        let found = Found {
            key: None,
            value: node,
            alias: None,
        };
        let way = Way {
            steps: Vec::new(),
            found: Some(found),
            entries: Vec::new(),
        };
        let ways = self.follow(way, &address.0)?;
        Ok(ways.iter().filter_map(|way| Some(way.found?.value)).collect())
    }

    fn follow(&self, start: Way, steps: &[Typed]) -> Result<Vec<Way>> {
        let last_star = steps.iter().rposition(is_star);
        let adds = last_star.and_then(|last| steps.get(last)) != Some(&Typed::Anywhere);
        let mut ways = vec![start];
        let mut is_behind_depth = false;
        for (number, typed) in steps.iter().enumerate() {
            let is_last_part = last_star.is_none_or(|last| number > last);
            let mut next = Vec::new();
            for way in ways {
                let Some(found) = way.found else {
                    next.push(way);
                    continue;
                };
                match typed {
                    Typed::Every => next.extend(self.every(&way, found)?),
                    Typed::Anywhere => {
                        if let Some(Typed::Step(Step::Key(key))) = steps.get(number + 1) {
                            next.extend(self.anywhere(&way, found, key)?);
                        }
                    }
                    // this key was already found together with [**]
                    _ if number > 0 && steps.get(number - 1) == Some(&Typed::Anywhere) => next.push(way),
                    _ => match self.one_step(&way, found, typed) {
                        Ok(way) => next.push(way),
                        Err(problem) if !problem.is_missing() => return Err(problem),
                        Err(_) if is_last_part && (adds || *typed == Typed::Step(Step::NewItem)) => {
                            next.push(way.without_value());
                        }
                        Err(_) => {}
                    },
                }
            }
            if *typed == Typed::Anywhere {
                // a second [**] finds the same places from different starts
                if is_behind_depth {
                    let mut known = HashSet::new();
                    next.retain(|way| known.insert(way.steps.clone()));
                }
                is_behind_depth = true;
            }
            ways = next;
        }
        Ok(ways)
    }

    fn one_step(&self, way: &Way, found: Found, typed: &Typed) -> Result<Way> {
        let step = self.exact_step(self.resolve(found.value)?, typed, || way.path())?;
        match self.next(found, &step) {
            Ok(found) => Ok(way.with([step], found)),
            // the same problem with its whole path
            Err(problem) if !problem.is_missing() => {
                let document = self.node(found.value).document as usize;
                Err(self.find(document, &way.path().join(step)).err().unwrap_or(problem))
            }
            Err(problem) => Err(problem),
        }
    }

    /// Nothing for a single value.
    fn every(&self, way: &Way, found: Found) -> Result<Vec<Way>> {
        let collection = self.resolve(found.value)?;
        let alias = (collection != found.value).then_some(found.value).or(found.alias);
        let entries = match self.node(collection).kind {
            _ if self.is_single_block(collection) && self.is_only_block(collection, &way.path()) => {
                let (key, value) = (None, collection);
                vec![(Step::Index(0), Found { key, value, alias })]
            }
            Kind::Map => self.named_entries(collection, alias)?,
            Kind::List => {
                let item = |(index, value)| {
                    let key = None;
                    (Step::Index(index), Found { key, value, alias })
                };
                self.children(collection).enumerate().map(item).collect()
            }
            _ => Vec::new(),
        };
        let entry = |(step, found): (Step, Found)| {
            let mut next = way.with([step], found);
            next.entries.push(StarEntry {
                length: next.steps.len(),
                value: found.value,
                is_shared: found.alias.is_some() || self.node(found.value).kind == Kind::Alias,
            });
            next
        };
        Ok(entries.into_iter().map(entry).collect())
    }

    /// Also the entries from merge keys. A key that appears twice is an error, because programs disagree on which one counts.
    fn named_entries(&self, map: NodeId, alias: Option<NodeId>) -> Result<Vec<(Step, Found)>> {
        let mut found = Vec::new();
        let mut known: HashMap<String, NodeId> = HashMap::new();
        let mut has_merge_key = false;
        for (key, value) in self.entries(map) {
            if self.is_merge_key(key) {
                has_merge_key = true;
            } else if let Some(name) = self.key_name(key).filter(|name| self.counts(map, key, name)) {
                let name = name.into_owned();
                if let Some(first) = known.insert(name.clone(), key) {
                    return Err(self.double_key_problem(&format!("the key {name}"), first, key));
                }
                let key = Some(key);
                found.push((Step::Key(name), Found { key, value, alias }));
            }
        }
        if has_merge_key {
            for name in keys(self, map) {
                if known.insert(name.clone(), map).is_none() {
                    let step = Step::Key(name);
                    let merged = self.child(map, &step)?;
                    found.push((step, merged));
                }
            }
        }
        Ok(found)
    }

    /// Every value with this key from here on. Aliases are not followed, so each one comes once.
    fn anywhere(&self, way: &Way, found: Found, wanted: &str) -> Result<Vec<Way>> {
        enum Task {
            Down(Step, Found),
            Up,
        }
        let top = self.resolve(found.value)?;
        let alias = (top != found.value).then_some(found.value).or(found.alias);
        let below = |id: NodeId| -> Result<Vec<Task>> {
            let mut tasks = Vec::new();
            let mut first = None;
            for (key, value) in self.entries(id) {
                let Some(name) = self.key_name(key).filter(|name| self.counts(id, key, name)) else {
                    continue;
                };
                if name == wanted
                    && let Some(first) = first.replace(key)
                {
                    return Err(self.double_key_problem(&format!("the key {name}"), first, key));
                }
                let key = Some(key);
                tasks.push(Task::Down(Step::Key(name.into_owned()), Found { key, value, alias }));
            }
            if self.node(id).kind == Kind::List {
                let items = self.children(id).enumerate();
                let key = None;
                tasks.extend(items.map(|(index, value)| Task::Down(Step::Index(index), Found { key, value, alias })));
            }
            tasks.reverse();
            Ok(tasks)
        };
        let (mut ways, mut steps, mut maps) = (Vec::new(), Vec::new(), vec![top]);
        let mut tasks = below(top)?;
        while let Some(task) = tasks.pop() {
            let Task::Down(step, found) = task else {
                steps.pop();
                maps.pop();
                continue;
            };
            let is_wanted = step == Step::Key(wanted.into());
            steps.push(step);
            if is_wanted {
                let mut next = way.with(steps.iter().cloned(), found);
                let map = maps.last().copied().unwrap_or(top);
                next.entries.push(StarEntry {
                    length: next.steps.len() - 1,
                    value: map,
                    is_shared: alias.is_some(),
                });
                ways.push(next);
            }
            maps.push(found.value);
            tasks.push(Task::Up);
            tasks.extend(below(found.value)?);
        }
        Ok(ways)
    }
}

impl From<Way> for Match {
    fn from(way: Way) -> Match {
        Match {
            path: way.path(),
            found: way.found,
            entries: way.entries,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Options, Templates, parse, parse_with};

    fn address(text: &str) -> Address {
        text.parse().unwrap()
    }

    /// A `?` stands behind an entry that lacks the steps after it.
    fn found(text: &str, wanted: &str) -> Result<Vec<String>, String> {
        let tree = parse(text);
        let found = tree
            .matches(0, &address(wanted))
            .map_err(|problem| problem.to_string())?;
        let show = |place: &Match| format!("{}{}", place.path, if place.found.is_some() { "" } else { "?" });
        Ok(found.iter().map(show).collect())
    }

    const COMPOSE: &str = "x-base: &base {restart: always}\nservices:\n  web: {image: nginx, build: .}\n  \
                           db: {<<: *base, image: postgres, build: {context: db}}\n  old: *base\n  none:\n";

    #[test]
    fn an_entry_behind_an_alias_or_a_merge_key_is_shared() {
        let text = format!("{COMPOSE}list: &list [{{a: 1}}, *base]\nagain: *list\n");
        let tree = parse(&text);
        for (wanted, expected) in [
            ("services[*].new", "false false true false"),
            ("services.db[*].new", "false false true"),
            ("list[*].new", "false true"),
            ("again[*].new", "true true"),
            ("[*][*].new", "false false false true false false true true true"),
            ("services[**].build", "false false"),
        ] {
            let address = address(wanted);
            let star = address.count_stars();
            let places = tree.matches(0, &address).unwrap();
            let shared = places.iter().map(|place| {
                let is_shared = place.is_shared_entry(star);
                let entry = tree.resolve(place.entry(star).unwrap()).unwrap();
                assert_eq!(
                    is_shared,
                    tree.locate_value(entry) != (0, place.entry_path(star).unwrap())
                );
                is_shared.to_string()
            });
            assert_eq!(shared.collect::<Vec<_>>().join(" "), expected, "{wanted}");
        }
    }

    #[test]
    fn every_entry_is_found_and_the_ones_without_the_rest() {
        for (wanted, expected) in [
            (
                "services[*]",
                vec!["services.web", "services.db", "services.old", "services.none"],
            ),
            (
                "services[*].image",
                vec![
                    "services.web.image",
                    "services.db.image",
                    "services.old?",
                    "services.none?",
                ],
            ),
            (
                "services[*].restart",
                vec![
                    "services.web?",
                    "services.db.restart",
                    "services.old.restart",
                    "services.none?",
                ],
            ),
            (
                "services[*].build.context",
                vec![
                    "services.web?",
                    "services.db.build.context",
                    "services.old?",
                    "services.none?",
                ],
            ),
            (
                "[*][*].build",
                vec![
                    "x-base.restart?",
                    "services.web.build",
                    "services.db.build",
                    "services.old?",
                    "services.none?",
                ],
            ),
            (
                "services.db[*].context",
                vec![
                    "services.db.image?",
                    "services.db.build.context",
                    "services.db.restart?",
                ],
            ),
            ("services.none[*]", vec![]),
            ("services.web.image", vec!["services.web.image"]),
        ] {
            assert_eq!(found(COMPOSE, wanted).unwrap(), expected, "{wanted}");
        }
        for (wanted, expected) in [
            ("servces[*]", "there is nothing at servces"),
            (
                "services.web.image[*]",
                "services.web.image is a single value, so it has no entries",
            ),
        ] {
            let problem = found(COMPOSE, wanted).unwrap_err();
            assert!(problem.contains(expected), "{wanted}: {problem}");
        }
    }

    #[test]
    fn any_depth_finds_each_value_once() {
        for (wanted, expected) in [
            ("[**].image", vec!["services.web.image", "services.db.image"]),
            ("[**].restart", vec!["x-base.restart"]),
            ("[**].build.context", vec!["services.db.build.context"]),
            ("services[**].build", vec!["services.web.build", "services.db.build"]),
            (
                "[**].services[*].image",
                vec![
                    "services.web.image",
                    "services.db.image",
                    "services.old?",
                    "services.none?",
                ],
            ),
            ("[**].nothing", vec![]),
        ] {
            assert_eq!(found(COMPOSE, wanted).unwrap(), expected, "{wanted}");
        }
        let text = "a: {b: {a: {b: 1}}}\nl: [{a: {b: 2}}, [{b: 3}]]\n";
        for (wanted, expected) in [
            ("[**].b", vec!["a.b", "a.b.a.b", "l[0].a.b", "l[1][0].b"]),
            ("[**].a[**].b", vec!["a.b", "a.b.a.b", "l[0].a.b"]),
        ] {
            assert_eq!(found(text, wanted).unwrap(), expected, "{wanted}");
        }
    }

    #[test]
    fn a_double_key_and_two_items_with_one_name_are_no_guess() {
        for (text, wanted, expected) in [
            ("a: {b: 1, b: 2}\n", "a[*]", "the key b appears twice"),
            ("x: {a: {b: 1, b: 2}}\n", "x[*].b", "the key x.a.b appears twice"),
            ("a: {b: 1, b: 2}\n", "[**].b", "the key b appears twice"),
            (
                "a: {l: [{name: x}, {name: x}]}\n",
                "[*].l[name=x]",
                "2 items have this name",
            ),
            ("a: *b\n", "[*].c", "has no anchor"),
        ] {
            let problem = found(text, wanted).unwrap_err();
            assert!(problem.contains(expected), "{wanted}: {problem}");
        }
        assert_eq!(found("a: {b: 1, b: 2}\nc: {d: 3}\n", "[**].d").unwrap(), ["c.d"]);
    }

    #[test]
    fn a_template_has_no_list_of_entries() {
        let templates = Templates::Always;
        let options = Options {
            templates,
            ..Options::default()
        };
        let tree = parse_with("a:\n  b: <%= x %>\n", options);
        let problem = tree.matches(0, &address("a[*]")).unwrap_err();
        assert!(
            problem.message.contains("only the running template knows them"),
            "{problem}"
        );
        assert_eq!(tree.matches(0, &address("a.b")).unwrap().len(), 1);
    }

    #[test]
    fn a_match_knows_its_entries() {
        let tree = parse("jobs: {a: {steps: [{uses: x, name: one}, {run: y}]}, b: {steps: [{uses: x}]}}\n");
        let steps = address("jobs[*].steps[*].uses");
        let names = |star: usize, below: &str| {
            let places = tree.matches(0, &steps).unwrap();
            let values = places.iter().map(|place| {
                let entry = place.entry(star).unwrap();
                tree.values_below(entry, &address(below)).unwrap().len()
            });
            values.collect::<Vec<_>>()
        };
        assert_eq!(names(2, "name"), [1, 0, 0]);
        let last = tree.matches(0, &steps).unwrap().pop().unwrap();
        let path = |star| last.entry_path(star).map(|path| path.to_string());
        assert_eq!(
            (path(1).as_deref(), path(2).as_deref()),
            (Some("jobs.b"), Some("jobs.b.steps[0]"))
        );
        assert_eq!((path(0), path(3)), (None, None));
        assert_eq!(steps.only_existing().to_string(), "jobs[*].steps[**].uses");
        assert_eq!(address("a.b").only_existing(), address("a.b"));
        assert_eq!(names(1, "steps[*].uses"), [1, 1, 1]);
        assert_eq!(names(1, "[**].uses"), [1, 1, 1]);
        assert_eq!(names(1, "steps[1].run"), [1, 1, 0]);
    }

    #[test]
    fn addresses_are_taken_apart() {
        let path = address("spec[**].containers[*].image");
        assert_eq!(path.count_stars(), 2);
        assert_eq!(
            path.split_before_stars(),
            (address("spec"), address("[**].containers[*].image"))
        );
        assert_eq!(
            address("a.b").split_before_stars(),
            (address("a.b"), Address::default())
        );
        let (start, rest) = path.split_at_star(2);
        assert_eq!(
            (start.to_string(), rest.to_string()),
            ("spec[**].containers[*]".into(), "image".into())
        );
        assert_eq!(start.join(&rest), path);
        assert_eq!(path.split_at_star(3).0, Address::default());
        for (other, shared) in [
            ("spec[**].containers[*].name", 2),
            ("spec[**].containers[0].name", 1),
            ("spec.containers[*].name", 0),
            ("[**].containers[*].name", 0),
            ("spec", 0),
        ] {
            assert_eq!(path.count_shared_stars(&address(other)), shared, "{other}");
        }
        for (path, is_only_for_existing) in [
            ("a[*].b", false),
            ("a[**].b", true),
            ("[**].b[*].c", false),
            ("a.b", false),
        ] {
            assert_eq!(address(path).is_only_for_existing(), is_only_for_existing, "{path}");
        }
        assert_eq!(address("[**].b[*].c").before_last_star(), address("[**].b"));
    }
}
