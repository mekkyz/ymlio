//! Entries of lists without a name or an id. They have only a number, and it changes if another entry comes or goes.
//!
//! So the lists of two versions are put next to each other. An entry with the same contents stays the same entry, whatever
//! its number is. Then comes an entry that is mostly the same, and only if there is none its place in the list decides.

use super::names::{Names, PathId, Step, WHOLE_FILE};
use super::snapshot::{Shape, Snapshot, differences};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::{BuildHasher, RandomState};
use std::rc::Rc;

/// Which entries of an older and a newer version are the same. The older version is then read with the numbers of the newer
/// one, and an entry that is only in one of them is known by its contents.
#[derive(Debug, Default)]
pub(super) struct Numbering {
    /// The real place in the older version.
    older: HashMap<PathId, PathId>,
    /// The place that an entry of the older version has with the numbers of the newer one.
    newer: HashMap<PathId, PathId>,
    /// Entries for which only their place in the list says that they are the same.
    by_place: HashSet<PathId>,
}

impl Numbering {
    /// Puts two versions of a file next to each other.
    pub(super) fn of_versions(new: &Snapshot, old: &Snapshot, hasher: &RandomState, names: &mut Names) -> Numbering {
        let mut lists = BTreeSet::new();
        for difference in differences(Some(old), Some(new)) {
            let numbered = names
                .upwards(difference.path)
                .filter(|path| names.is_numbered(*path))
                .last();
            lists.extend(numbered.and_then(|path| names.parent(path)));
        }
        let lists = lists.into_iter().map(|list| (list, list)).collect();
        Comparison::new(new, old, hasher).run(lists, names)
    }

    /// Puts a part next to the place where it was before.
    pub(super) fn of_parts(
        (new, path): (&Snapshot, PathId),
        (old, old_path): (&Snapshot, PathId),
        hasher: &RandomState,
        names: &mut Names,
    ) -> Numbering {
        let has_numbers = |snapshot: &Snapshot, path| {
            let mut below = snapshot.below(path, names).skip(1);
            below.any(|entry| names.is_numbered(entry.path))
        };
        if !has_numbers(new, path) || !has_numbers(old, old_path) {
            return Numbering::default();
        }
        Comparison::new(new, old, hasher).run(vec![(path, old_path)], names)
    }

    /// True if every entry has the same number in both versions.
    pub(super) fn is_empty(&self) -> bool {
        self.older.is_empty() && self.newer.is_empty()
    }

    /// The real place in the older version.
    pub(super) fn older(&self, path: PathId, names: &mut Names) -> PathId {
        translate(&self.older, path, names)
    }

    /// The place of the older version with the numbers of the newer one.
    pub(super) fn newer(&self, path: PathId, names: &mut Names) -> PathId {
        translate(&self.newer, path, names)
    }

    /// The list around a value in which only the place says which entry it belonged to.
    pub(super) fn list_by_place(&self, path: PathId, names: &Names) -> Option<PathId> {
        let mut around = names.upwards(path).filter(|_| !self.by_place.is_empty());
        names.parent(around.find(|above| self.by_place.contains(above))?)
    }
}

/// The nearest entry around a place that has another name says where the place is.
fn translate(places: &HashMap<PathId, PathId>, path: PathId, names: &mut Names) -> PathId {
    if places.is_empty() {
        return path;
    }
    let found = names
        .upwards(path)
        .find_map(|above| Some((above, *places.get(&above)?)));
    found.map_or(path, |(above, place)| names.transfer(path, above, place))
}

/// The contents of an entry as one number.
type Contents = u64;

/// Two parts that belong together, and the names that the old one has with the numbers of the new one.
#[derive(Clone, Copy)]
struct Pair {
    new: PathId,
    old: PathId,
    named: PathId,
}

struct Comparison<'all> {
    new: &'all Snapshot,
    old: &'all Snapshot,
    hasher: &'all RandomState,
    new_contents: HashMap<PathId, Contents>,
    old_contents: HashMap<PathId, Contents>,
    new_values: RefCell<HashMap<PathId, Rc<Counts>>>,
    old_values: RefCell<HashMap<PathId, Rc<Counts>>>,
    found: Numbering,
}

impl<'all> Comparison<'all> {
    fn new(new: &'all Snapshot, old: &'all Snapshot, hasher: &'all RandomState) -> Comparison<'all> {
        Comparison {
            new,
            old,
            hasher,
            new_contents: HashMap::new(),
            old_contents: HashMap::new(),
            new_values: RefCell::default(),
            old_values: RefCell::default(),
            found: Numbering::default(),
        }
    }

    fn run(mut self, parts: Vec<(PathId, PathId)>, names: &mut Names) -> Numbering {
        for (new, old) in &parts {
            add_contents(self.new, *new, self.hasher, names, &mut self.new_contents);
            add_contents(self.old, *old, self.hasher, names, &mut self.old_contents);
        }
        let mut open: Vec<_> = parts
            .into_iter()
            .map(|(new, old)| Pair { new, old, named: old })
            .collect();
        while let Some(pair) = open.pop() {
            if pair.new == WHOLE_FILE && pair.old == WHOLE_FILE {
                for document in children(self.new, pair.new, names) {
                    open.extend(self.same_step(pair, document, names));
                }
                continue;
            }
            let (Some(new), Some(old)) = (self.new.get(pair.new), self.old.get(pair.old)) else {
                continue;
            };
            if self.new_contents.get(&pair.new) == self.old_contents.get(&pair.old) {
                continue;
            }
            match (new.content.shape, old.content.shape) {
                (Shape::List, Shape::List) => self.compare_lists(pair, &mut open, names),
                (Shape::Map, Shape::Map) => {
                    for child in children(self.new, pair.new, names) {
                        open.extend(self.same_step(pair, child, names));
                    }
                }
                _ => {}
            }
        }
        self.found
    }

    /// The entry of the old part with the same key or the same name.
    fn same_step(&self, pair: Pair, child: PathId, names: &mut Names) -> Option<Pair> {
        let step = names.last_step(child)?;
        let old = names.add(pair.old, step);
        self.old.has(old).then(|| Pair {
            new: child,
            old,
            named: names.add(pair.named, step),
        })
    }

    fn compare_lists(&mut self, list: Pair, open: &mut Vec<Pair>, names: &mut Names) {
        let new = children(self.new, list.new, names);
        let old = children(self.old, list.old, names);
        // a name that is there twice says as little as a number
        let is_free = |child: PathId, names: &mut Names| {
            let Some(step) = names.last_step(child).filter(|_| !names.is_numbered(child)) else {
                return true;
            };
            let [new, old] = [list.new, list.old].map(|list| names.add(list, step));
            self.new.doubles_of(new).is_some() || self.old.doubles_of(old).is_some()
        };
        let (new, named): (Vec<_>, Vec<_>) = new.into_iter().partition(|child| is_free(*child, names));
        let old: Vec<_> = old.into_iter().filter(|child| is_free(*child, names)).collect();
        for child in named {
            open.extend(self.same_step(list, child, names));
        }
        let contents = |known: &HashMap<_, _>, all: &[PathId]| -> Vec<Contents> {
            all.iter()
                .map(|path| known.get(path).copied().unwrap_or_default())
                .collect()
        };
        let (new_contents, old_contents) = (contents(&self.new_contents, &new), contents(&self.old_contents, &old));
        let pairs = pair_up(&new_contents, &old_contents, |one, two| {
            let (Some(one), Some(two)) = (new.get(one), old.get(two)) else {
                return 0;
            };
            self.likeness(*one, *two, names)
        });
        // one change of one entry is clear, with more of them somebody can have meant it in another way
        let left = pairs.iter().filter(|pair| !matches!(pair, Some((_, Reason::Contents))));
        let left = left.count() + old.len() - pairs.iter().flatten().count();
        let is_clear = left <= 1;
        let mut is_there = HashSet::new();
        let mut copies: HashMap<Contents, u32> = HashMap::new();
        for ((child, contents), pair) in new.iter().zip(&new_contents).zip(&pairs) {
            let Some(step) = names.last_step(*child) else {
                continue;
            };
            let named = names.add(list.named, step);
            let before = pair.and_then(|(number, reason)| Some((*old.get(number)?, reason)));
            let Some((before, reason)) = before else {
                let copy = copies.entry(*contents).or_default();
                let missing = names.add(list.old, Step::Missing(*contents, *copy));
                *copy += 1;
                self.found.older.insert(named, missing);
                continue;
            };
            is_there.insert(before);
            if names.last_step(before) != Some(step) {
                self.found.older.insert(named, before);
                self.found.newer.insert(before, named);
            }
            if reason == Reason::Place && !is_clear {
                self.found.by_place.insert(named);
            }
            open.push(Pair {
                new: *child,
                old: before,
                named,
            });
        }
        let mut copies: HashMap<Contents, u32> = HashMap::new();
        for (child, contents) in old.iter().zip(&old_contents) {
            if !is_there.contains(child) {
                let copy = copies.entry(*contents).or_default();
                let missing = names.add(list.named, Step::Missing(*contents, *copy));
                *copy += 1;
                self.found.older.insert(missing, *child);
                self.found.newer.insert(*child, missing);
            }
        }
    }

    /// The values of an entry, counted once for all comparisons.
    fn count_values(
        &self,
        snapshot: &Snapshot,
        entry: PathId,
        known: &mut HashMap<PathId, Rc<Counts>>,
        names: &Names,
    ) -> Rc<Counts> {
        let counts = known.entry(entry).or_insert_with(|| {
            let mut counts = Counts::new();
            for value in snapshot.values(entry, names) {
                let mut steps = names.steps_between(entry, value.path);
                for step in &mut steps {
                    if matches!(step, Step::Number(_)) {
                        *step = Step::Number(0);
                    }
                }
                let value = self.hasher.hash_one((steps, value.content));
                *counts.entry(value).or_default() += 1;
            }
            Rc::new(counts)
        });
        Rc::clone(counts)
    }

    /// How much two entries have in common, from 0 to 100.
    fn likeness(&self, new: PathId, old: PathId, names: &Names) -> usize {
        let (Some(one), Some(two)) = (self.new.get(new), self.old.get(old)) else {
            return 0;
        };
        match (one.content.shape, two.content.shape) {
            (Shape::Single, Shape::Single) => {
                let [one, two] = [one, two].map(|entry| names.text(entry.content.text));
                let longest = one.chars().count().max(two.chars().count());
                let same = one.chars().zip(two.chars()).take_while(|(one, two)| one == two).count();
                let ends = one.chars().rev().zip(two.chars().rev());
                let same_end = ends.take_while(|(one, two)| one == two).count();
                (same + same_end).min(longest) * 100 / longest.max(1)
            }
            (Shape::Map, Shape::Map) | (Shape::List, Shape::List) => {
                let one = self.count_values(self.new, new, &mut self.new_values.borrow_mut(), names);
                let two = self.count_values(self.old, old, &mut self.old_values.borrow_mut(), names);
                let shared = one
                    .iter()
                    .map(|(value, count)| two.get(value).map_or(0, |other| *other.min(count)));
                let most = one.values().sum::<usize>().max(two.values().sum());
                shared.sum::<usize>() * 100 / most.max(1)
            }
            _ => 0,
        }
    }
}

/// How often each value is in an entry, wherever it stands in an inner list.
type Counts = HashMap<u64, usize>;

fn children(snapshot: &Snapshot, around: PathId, names: &Names) -> Vec<PathId> {
    let children = snapshot.children(around, names).into_iter();
    children.map(|entry| entry.path).collect()
}

/// Works out the contents of a part and of everything below it. The order of the keys in a map does not count.
fn add_contents(
    snapshot: &Snapshot,
    part: PathId,
    hasher: &RandomState,
    names: &Names,
    contents: &mut HashMap<PathId, Contents>,
) {
    let entries: Vec<_> = snapshot
        .below(part, names)
        .filter(|entry| entry.content.shape != Shape::Comment)
        .collect();
    let mut inner: HashMap<PathId, u64> = HashMap::new();
    // what is inside always comes behind what is around it
    for entry in entries.into_iter().rev() {
        let inside = inner.get(&entry.path).copied().unwrap_or_default();
        let own = hasher.hash_one((entry.meaning(), inside));
        contents.insert(entry.path, own);
        if let Some(around) = names.parent(entry.path) {
            let sum = inner.entry(around).or_default();
            *sum = sum.wrapping_add(hasher.hash_one((names.last_step(entry.path), own)));
        }
    }
}

/// Why two entries are the same one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Reason {
    Contents,
    Likeness,
    Place,
}

/// The number that each new entry had before, if it was there. `likeness` goes from 0 to 100.
fn pair_up(
    new: &[Contents],
    old: &[Contents],
    likeness: impl Fn(usize, usize) -> usize,
) -> Vec<Option<(usize, Reason)>> {
    const MOST_COMPARED: usize = 40_000;
    const LIKE: usize = 50;
    let mut pairs = Pairs::new(new.len(), old.len());
    let count_same =
        |pairs: &mut dyn Iterator<Item = (&Contents, &Contents)>| pairs.take_while(|(new, old)| new == old).count();
    // of several equal entries the ones at the start and at the end stay where they are
    let first = count_same(&mut new.iter().zip(old));
    let most_last = new.len().min(old.len()) - first;
    let last = count_same(&mut new.iter().rev().zip(old.iter().rev())).min(most_last);
    for number in 0..first {
        pairs.add(number, number, Reason::Contents);
    }
    for number in 1..=last {
        pairs.add(new.len() - number, old.len() - number, Reason::Contents);
    }
    let mut same: HashMap<Contents, VecDeque<usize>> = HashMap::new();
    for (number, contents) in old.iter().enumerate().filter(|(number, _)| pairs.is_old_free(*number)) {
        same.entry(*contents).or_default().push_back(number);
    }
    for (number, contents) in new.iter().enumerate() {
        if pairs.is_new_free(number)
            && let Some(before) = same.get_mut(contents).and_then(VecDeque::pop_front)
        {
            pairs.add(number, before, Reason::Contents);
        }
    }
    let (new_left, old_left) = pairs.left();
    if new_left.len().saturating_mul(old_left.len()) <= MOST_COMPARED {
        let mut scores = Vec::new();
        for number in &new_left {
            for before in &old_left {
                let score = likeness(*number, *before);
                if score >= LIKE {
                    scores.push((std::cmp::Reverse(score), number.abs_diff(*before), *number, *before));
                }
            }
        }
        scores.sort_unstable();
        for (_, _, number, before) in scores {
            pairs.add(number, before, Reason::Likeness);
        }
    }
    pairs.add_neighbours(false);
    pairs.add_neighbours(true);
    for number in pairs.left().0 {
        pairs.add(number, number, Reason::Place);
    }
    pairs.new
}

/// Pairs of entries, each one is used once.
struct Pairs {
    new: Vec<Option<(usize, Reason)>>,
    is_used: Vec<bool>,
}

impl Pairs {
    fn new(new: usize, old: usize) -> Pairs {
        Pairs {
            new: vec![None; new],
            is_used: vec![false; old],
        }
    }

    fn is_new_free(&self, number: usize) -> bool {
        matches!(self.new.get(number), Some(None))
    }

    fn is_old_free(&self, number: usize) -> bool {
        self.is_used.get(number) == Some(&false)
    }

    fn add(&mut self, number: usize, before: usize, reason: Reason) {
        if !self.is_new_free(number) || !self.is_old_free(before) {
            return;
        }
        if let (Some(pair), Some(is_used)) = (self.new.get_mut(number), self.is_used.get_mut(before)) {
            (*pair, *is_used) = (Some((before, reason)), true);
        }
    }

    /// What has no partner yet, new and old.
    fn left(&self) -> (Vec<usize>, Vec<usize>) {
        let new = (0..self.new.len()).filter(|number| self.is_new_free(*number));
        let old = (0..self.is_used.len()).filter(|number| self.is_old_free(*number));
        (new.collect(), old.collect())
    }

    /// Puts together what stands behind the same entry, or before the same one.
    fn add_neighbours(&mut self, is_before: bool) {
        let in_order = |count: usize| -> Vec<usize> {
            if is_before {
                (0..count).rev().collect()
            } else {
                (0..count).collect()
            }
        };
        let mut runs: BTreeMap<Option<usize>, [Vec<usize>; 2]> = BTreeMap::new();
        let mut neighbour = None;
        for number in in_order(self.new.len()) {
            match self.new.get(number).copied().flatten() {
                Some((before, _)) => neighbour = Some(before),
                None => runs.entry(neighbour).or_default()[0].push(number),
            }
        }
        neighbour = None;
        for number in in_order(self.is_used.len()) {
            if self.is_old_free(number) {
                runs.entry(neighbour).or_default()[1].push(number);
            } else {
                neighbour = Some(number);
            }
        }
        for [new, old] in runs.into_values() {
            for (number, before) in new.into_iter().zip(old) {
                self.add(number, before, Reason::Place);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Entries with the same first letter are alike.
    fn pairs(old: &[&str], new: &[&str]) -> Vec<Option<usize>> {
        let mut known: Vec<&str> = Vec::new();
        let mut contents = |all: &[&'static str]| -> Vec<Contents> {
            all.iter()
                .map(|text| {
                    let number = known.iter().position(|other| other == text);
                    number.unwrap_or_else(|| {
                        known.push(text);
                        known.len() - 1
                    }) as u64
                })
                .collect()
        };
        let leak = |all: &[&str]| -> Vec<&'static str> {
            all.iter()
                .map(|text| &*Box::leak(text.to_string().into_boxed_str()))
                .collect()
        };
        let (old_numbers, new_numbers) = (contents(&leak(old)), contents(&leak(new)));
        let likeness = |one: usize, two: usize| {
            let first = |text: &str| text.chars().next().unwrap();
            if new[one].len() > 1 && first(new[one]) == first(old[two]) {
                60
            } else {
                0
            }
        };
        pair_up(&new_numbers, &old_numbers, likeness)
            .into_iter()
            .map(|pair| pair.map(|(number, _)| number))
            .collect()
    }

    #[test]
    fn equal_entries_come_first_and_then_like_ones_and_then_the_place() {
        for (old, new, expected) in [
            // one more at the start, in the middle and at the end
            (&["a", "b"][..], &["x", "a", "b"][..], vec![None, Some(0), Some(1)]),
            (&["a", "b"], &["a", "x", "b"], vec![Some(0), None, Some(1)]),
            (&["a", "b"], &["a", "b", "x"], vec![Some(0), Some(1), None]),
            // one less, and another order
            (&["a", "b", "c"], &["a", "c"], vec![Some(0), Some(2)]),
            (&["a", "b", "c"], &["c", "a", "b"], vec![Some(2), Some(0), Some(1)]),
            // one is changed, also while another one comes
            (&["a", "b", "c"], &["a", "x", "c"], vec![Some(0), Some(1), Some(2)]),
            (
                &["a", "b", "c"],
                &["y", "a", "x", "c"],
                vec![None, Some(0), Some(1), Some(2)],
            ),
            (&["a", "b"], &["c", "d", "e"], vec![Some(0), Some(1), None]),
            // a like one wins over the place
            (&["a", "b1"], &["a", "x", "b2"], vec![Some(0), None, Some(1)]),
            (&["b1", "a", "c"], &["c", "x", "b2"], vec![Some(2), Some(1), Some(0)]),
            // the same contents several times
            (
                &["a", "b", "a"],
                &["a", "a", "b", "a"],
                vec![Some(0), None, Some(1), Some(2)],
            ),
            (&["a", "a", "a"], &["a"], vec![Some(0)]),
            (&[], &["a"], vec![None]),
            (&["a"], &[], vec![]),
        ] {
            assert_eq!(pairs(old, new), expected, "{old:?} {new:?}");
        }
    }
}
