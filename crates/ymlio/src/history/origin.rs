//! Where a value was before, if it is new at its place. Every answer is a guess with a rule and its numbers.

use super::names::{DocumentName, Names, PathId, Step, WHOLE_FILE};
use super::numbering::{Numbering, count_shared};
use super::repository::FileId;
use super::snapshot::{Content, Entry, Shape, Snapshot};
use std::collections::{HashMap, HashSet};
use std::hash::RandomState;
use std::rc::Rc;

/// The rule behind a guess.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule {
    /// At least half of the values are the same at both places.
    HalfOfTheValues,
    /// Only one value like this went away and only one like this is new.
    OnlyValue,
    /// A file that stayed has every one of the values.
    AllValues,
}

/// How many values are the same.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Match {
    /// The values that are the same.
    pub same: usize,
    /// All values that were compared.
    pub of: usize,
    /// The rule that was used.
    pub rule: Rule,
}

const ONLY_VALUE: Match = Match {
    same: 1,
    of: 1,
    rule: Rule::OnlyValue,
};

/// The old place of something that is new at `path`.
#[derive(Clone, Debug)]
pub(super) struct Origin {
    pub(super) path: PathId,
    pub(super) old_file: FileId,
    pub(super) old_path: PathId,
    /// With the numbers of the new place.
    pub(super) old: Rc<Snapshot>,
    /// The old file after the commit.
    pub(super) after: Option<Rc<Snapshot>>,
    pub(super) numbering: Rc<Numbering>,
    pub(super) matching: Match,
    pub(super) is_copy: bool,
}

impl Origin {
    /// The value is still at its old place too.
    pub(super) fn stays(&self, old_place: PathId, names: &mut Names) -> bool {
        let place = self.numbering.older(old_place, names);
        self.after.as_ref().is_some_and(|after| after.has(place))
    }

    /// The same for a smaller part of it.
    pub(super) fn inner(&self, part: PathId, new: &Snapshot, hasher: &RandomState, names: &mut Names) -> Origin {
        let old_path = names.transfer(part, self.path, self.old_path);
        let overlap = overlap((new, part), (&self.old, old_path), hasher, names);
        Origin {
            path: part,
            old_path,
            matching: if part == self.path {
                self.matching
            } else {
                Match {
                    same: overlap.same,
                    of: overlap.new.max(overlap.old),
                    rule: Rule::HalfOfTheValues,
                }
            },
            ..self.clone()
        }
    }
}

/// A file that a commit changed, on the side where something went away.
#[derive(Clone, Debug)]
pub(super) struct Source {
    pub(super) file: FileId,
    pub(super) before: Rc<Snapshot>,
    pub(super) after: Option<Rc<Snapshot>>,
    /// The file stayed as it is, so only a copy can come from it.
    pub(super) is_unchanged: bool,
}

impl Source {
    fn has_lost(&self, path: PathId) -> bool {
        let is_written = |version: &Snapshot| version.get(path).is_some_and(|entry| entry.origin.is_none());
        let is_gone = |after: &Rc<Snapshot>| {
            // what comes through an alias now is written somewhere else
            !after.has(path) || is_written(&self.before) && !is_written(after)
        };
        self.is_unchanged || self.after.as_ref().is_none_or(is_gone)
    }

    /// Something else is at the place now, and at least half of what was there is among the `gone` values.
    fn is_refilled(&self, path: PathId, gone: usize, names: &Names) -> bool {
        gone >= FEWEST_INSIDE_NEW && gone * 2 >= self.before.values(path, names).count()
    }
}

type Clue = (Option<Step>, Content);

/// The number of equal values for each source and place.
type Votes = HashMap<(usize, PathId), usize>;

#[derive(Debug)]
struct Places {
    places: HashMap<Clue, Vec<PathId>>,
}

impl Places {
    fn new(snapshot: &Snapshot, is_wanted: impl Fn(PathId) -> bool, names: &Names) -> Places {
        let mut places: HashMap<Clue, Vec<_>> = HashMap::new();
        let values = snapshot.entries().iter().filter(|entry| entry.is_value);
        for entry in values.filter(|entry| is_wanted(entry.path)) {
            let places = places.entry((names.last_step(entry.path), entry.content)).or_default();
            // one more than allowed shows that there are too many
            if places.len() <= MOST_PLACES {
                places.push(entry.path);
            }
        }
        Places { places }
    }

    /// The places that share values with `path`, and how many. `None` if a value is in too many places.
    fn like(&self, snapshot: &Snapshot, path: PathId, names: &Names) -> Option<HashMap<PathId, usize>> {
        let mut found: HashMap<_, usize> = HashMap::new();
        for value in snapshot.values(path, names) {
            let steps = names.steps_between(path, value.path);
            let places = self.places.get(&(steps.last().copied(), value.content));
            if places.is_some_and(|places| places.len() > MOST_PLACES) {
                return None;
            }
            for around in places
                .into_iter()
                .flatten()
                .filter_map(|place| climb(*place, &steps, names))
            {
                *found.entry(around).or_default() += 1;
            }
        }
        Some(found)
    }
}

/// A new part that is like one that went away in the same file.
#[derive(Clone, Copy, Debug)]
struct Pair {
    path: PathId,
    old_path: PathId,
    /// The steps between the parts around both.
    distance: usize,
    matching: Match,
}

/// Inside another new part, fewer equal values say nothing.
pub(super) const FEWEST_INSIDE_NEW: usize = 5;

impl Pair {
    /// The less the two places have to do with each other, the more values must be the same.
    fn new(
        new: (&Snapshot, PathId),
        old: (&Snapshot, PathId),
        hasher: &RandomState,
        names: &mut Names,
    ) -> Option<Pair> {
        const FEWEST: usize = 3;
        const OTHER_KEY: usize = 10;
        let ((new, path), (old, old_path)) = (new, old);
        let parent = names.parent(path)?;
        let distance = distance(parent, names.parent(old_path)?, names);
        let fewest = match names.last_step(path) == names.last_step(old_path) {
            true if distance <= 1 || names.is_document(parent) || old.has(parent) => FEWEST,
            true => FEWEST_INSIDE_NEW,
            false => OTHER_KEY,
        };
        let overlap = overlap((new, path), (old, old_path), hasher, names);
        let of = overlap.new.max(overlap.old);
        let matching = overlap.as_half(of, false).filter(|_| overlap.same >= fewest)?;
        Some(Pair {
            path,
            old_path,
            distance,
            matching,
        })
    }
}

/// The nearest pair, and of those the one with the most equal values. `None` if two are just as good.
fn only_best(pairs: &[Pair]) -> Option<Pair> {
    let order = |pair: &Pair| (pair.distance, std::cmp::Reverse(pair.matching.same));
    let best = pairs.iter().min_by_key(|pair| order(pair))?;
    let count = pairs.iter().filter(|pair| order(pair) == order(best)).count();
    (count == 1).then_some(*best)
}

fn distance(one: PathId, two: PathId, names: &Names) -> usize {
    let above: Vec<_> = names.upwards(two).collect();
    let ways = names.upwards(one).enumerate();
    let mut ways = ways.filter_map(|(up, path)| Some(up + above.iter().position(|other| *other == path)?));
    ways.next().unwrap_or(usize::MAX)
}

#[derive(Debug)]
pub(super) struct Search<'run> {
    new: Rc<Snapshot>,
    hasher: &'run RandomState,
    /// The own file comes first, if it was there before.
    sources: Vec<Source>,
    own_file: FileId,
    /// The values that went away, each with its source and its place.
    clues: HashMap<Clue, Vec<(usize, PathId)>>,
    /// Values that are still somewhere, so they say nothing about where a new one came from.
    common: HashSet<Clue>,
    /// Only for parts with usual values: where the values of the own file stay, and where new ones are.
    usual: Option<[Places; 2]>,
    /// How often each value is new.
    fresh: Option<HashMap<Clue, usize>>,
    siblings: HashMap<PathId, HashMap<PathId, (PathId, Match)>>,
    answers: HashMap<PathId, Option<Origin>>,
}

const MOST_PLACES: usize = 200;

impl<'run> Search<'run> {
    pub(super) fn new(
        new: Rc<Snapshot>,
        own_file: FileId,
        sources: Vec<Source>,
        hasher: &'run RandomState,
        names: &Names,
    ) -> Search<'run> {
        let mut clues: HashMap<Clue, Vec<_>> = HashMap::new();
        let mut common = HashSet::new();
        for (number, source) in sources.iter().enumerate() {
            for entry in source.before.entries().iter().filter(|entry| entry.is_value) {
                let clue = (names.last_step(entry.path), entry.content);
                if !source.has_lost(entry.path) {
                    common.insert(clue);
                    continue;
                }
                let places = clues.entry(clue).or_default();
                if places.len() < MOST_PLACES {
                    places.push((number, entry.path));
                }
            }
        }
        Search {
            new,
            hasher,
            sources,
            own_file,
            clues,
            common,
            usual: None,
            fresh: None,
            siblings: HashMap::new(),
            answers: HashMap::new(),
        }
    }

    fn own(&self) -> Option<&Source> {
        self.sources.first().filter(|source| source.file == self.own_file)
    }

    /// `may_be_alone` allows a guess from one single value.
    pub(super) fn find(&mut self, path: PathId, may_be_alone: bool, names: &mut Names) -> Option<Origin> {
        if let Some(known) = self.answers.get(&path) {
            return known.clone();
        }
        let found = self
            .find_sibling(path, names)
            .or_else(|| self.find_elsewhere(path, may_be_alone, names));
        self.answers.insert(path, found.clone());
        found
    }

    /// Another key of the same map that went away in the same commit.
    fn find_sibling(&mut self, path: PathId, names: &mut Names) -> Option<Origin> {
        let parent = names.parent(path)?;
        if !self.siblings.contains_key(&parent) {
            let pairs = self.pair_siblings(parent, names);
            self.siblings.insert(parent, pairs);
        }
        let (old_path, matching) = *self.siblings.get(&parent)?.get(&path)?;
        self.own()?;
        self.origin(path, 0, old_path, matching, names)
    }

    fn pair_siblings(&self, parent: PathId, names: &mut Names) -> HashMap<PathId, (PathId, Match)> {
        const MOST_SIBLINGS: usize = 300;
        let mut pairs = HashMap::new();
        let Some(own) = self.own() else {
            return pairs;
        };
        let (old, new) = (&own.before, &self.new);
        let gone: Vec<Entry> = children_missing_in(old, new, parent, names);
        let added: Vec<Entry> = children_missing_in(new, old, parent, names);
        if gone.is_empty() || added.is_empty() || gone.len() > MOST_SIBLINGS || added.len() > MOST_SIBLINGS {
            return pairs;
        }
        let object = |snapshot: &Snapshot, path: PathId| {
            let mut objects = snapshot.objects.iter();
            objects.find(|(other, _)| *other == path).map(|(_, name)| *name)
        };
        let mut scores = Vec::new();
        let (added_values, gone_values) = (Values::new(new, &added, names), Values::new(old, &gone, names));
        for (number, new_entry) in added.iter().enumerate() {
            for old_entry in &gone {
                let is_same_object = || {
                    let name = object(new, new_entry.path);
                    name.is_some() && name == object(old, old_entry.path)
                };
                let is_document = names.is_document(new_entry.path);
                let matching = if new_entry.is_value || old_entry.is_value {
                    only_value(new_entry, old_entry, &added, &gone, names)
                } else {
                    let is_same = is_document && is_same_object();
                    if !is_same && !added_values.may_be_half(new_entry.path, &gone_values, old_entry.path) {
                        continue;
                    }
                    let places = ((&**new, new_entry.path), (&**old, old_entry.path));
                    let overlap = overlap(places.0, places.1, self.hasher, names);
                    overlap.as_half(overlap.new.max(overlap.old), is_same)
                };
                if let Some(matching) = matching {
                    scores.push((matching, number, new_entry.path, old_entry.path));
                }
            }
        }
        // the best pair first, then in the order of the file
        scores.sort_by(|one, two| {
            let ratio = |matching: &Match| matching.same as f64 / matching.of.max(1) as f64;
            ratio(&two.0).total_cmp(&ratio(&one.0)).then(one.1.cmp(&two.1))
        });
        let mut used = HashSet::new();
        for (matching, _, new_path, old_path) in scores {
            if !pairs.contains_key(&new_path) && used.insert(old_path) {
                pairs.insert(new_path, (old_path, matching));
            }
        }
        pairs
    }

    /// Any place that went away in this commit, in this file or in another one.
    fn find_elsewhere(&mut self, path: PathId, may_be_alone: bool, names: &mut Names) -> Option<Origin> {
        const MOST_COMPARED: usize = 8;
        let new = Rc::clone(&self.new);
        let entry = new.get(path)?;
        if entry.is_value {
            return may_be_alone.then(|| self.find_single(entry, names))?;
        }
        let mut votes = Votes::new();
        let mut is_rare = false;
        let mut count = 0;
        for value in new.values(path, names).collect::<Vec<_>>() {
            count += 1;
            let steps = names.steps_between(path, value.path);
            let clue = (steps.last().copied(), value.content);
            is_rare |= value.is_telling(names) && !self.common.contains(&clue) && self.clues.contains_key(&clue);
            for (source, place) in self.clues.get(&clue).into_iter().flatten() {
                if let Some(around) = climb(*place, &steps, names) {
                    *votes.entry((*source, around)).or_default() += 1;
                }
            }
        }
        if !is_rare {
            if let Some(found) = self.find_usual(path, &votes, names) {
                return Some(found);
            }
            // another file that lost most of this comes before a similar one that still has it
            let is_other = |number: usize| {
                let source = self.sources.get(number);
                source.is_some_and(|source| !source.is_unchanged && source.file != self.own_file)
            };
            votes.retain(|(number, _), same| *same >= FEWEST_INSIDE_NEW && *same * 4 >= count * 3 && is_other(*number));
        }
        let has_single_values = new.children(path, names).iter().any(|child| child.is_value);
        let mut votes: Vec<_> = votes.into_iter().collect();
        votes.sort_by(|one, two| two.1.cmp(&one.1).then(one.0.cmp(&two.0)));
        let is_copy = |number: usize| self.sources.get(number).is_some_and(|source| source.is_unchanged);
        let gone = votes.iter().filter(|((number, _), _)| !is_copy(*number));
        let most_gone = gone.map(|(_, same)| *same).max().unwrap_or(0);
        let mut best: Option<(usize, PathId, Match)> = None;
        for ((number, old_path), same) in votes.into_iter().take(MOST_COMPARED) {
            // of a whole file with something new in it, the parts say more
            let is_whole = has_single_values && (same == count || !names.is_document(old_path));
            let was_there =
                |source: &&Source| source.has_lost(old_path) || is_whole && source.is_refilled(old_path, same, names);
            let Some(source) = self.sources.get(number).filter(was_there) else {
                continue;
            };
            // the values went away somewhere else, so the parts of this place say more
            if source.is_unchanged && most_gone >= count {
                continue;
            }
            let overlap = overlap((&new, path), (&source.before, old_path), self.hasher, names);
            let matching = if source.is_unchanged {
                overlap.as_copy()
            } else {
                // the rest of the old place may have gone to other files, so only the new place counts
                overlap.as_half(overlap.new, false).filter(|_| overlap.is_enough())
            };
            let is_enough = |matching: &Match| {
                (matching.same > 1 || self.may_be_alone(source, path, names))
                    && (matching.same >= FEWEST_INSIDE_NEW || self.fits_in(source, path, old_path, names))
            };
            let Some(matching) = matching.filter(is_enough) else {
                continue;
            };
            if best.is_none_or(|(_, _, best)| matching.same > best.same) {
                best = Some((number, old_path, matching));
            }
        }
        let (number, old_path, matching) = best?;
        self.origin(path, number, old_path, matching, names)
    }

    /// Values such as `false` are everywhere, so the part must be the only one that went and the only new one.
    fn find_usual(&mut self, path: PathId, votes: &Votes, names: &mut Names) -> Option<Origin> {
        let own = self.own()?.clone();
        if !matches!(names.last_step(path), Some(Step::Key(_) | Step::Entry(..))) {
            return None;
        }
        let new = Rc::clone(&self.new);
        // half of the values have to be the same, so most places need no closer look
        let count = new.values(path, names).count();
        let gone = votes
            .iter()
            .filter(|((number, _), same)| *number == 0 && **same * 2 >= count);
        let gone: Vec<_> = gone
            .map(|((_, old_path), _)| *old_path)
            .filter(|old_path| own.has_lost(*old_path))
            .collect();
        let mut pairs = Vec::new();
        for old_path in gone {
            pairs.extend(Pair::new((&new, path), (&own.before, old_path), self.hasher, names));
        }
        let best = only_best(&pairs)?;
        let [stays, added] = self.usual.get_or_insert_with(|| {
            let stays = Places::new(&own.before, |path| !own.has_lost(path), names);
            let added = Places::new(&new, |path| !own.before.has(path), names);
            [stays, added]
        });
        // inside the same part other places do not matter
        if best.distance > 1 {
            let others = stays.like(&new, path, names)?;
            if others.values().any(|same| *same >= best.matching.same) {
                return None;
            }
        }
        let count = own.before.values(best.old_path, names).count();
        let others = added.like(&own.before, best.old_path, names)?;
        let mut rivals = Vec::new();
        for (other, _) in others.into_iter().filter(|(_, same)| *same * 2 >= count) {
            let old = (&*own.before, best.old_path);
            rivals.extend(Pair::new((&new, other), old, self.hasher, names));
        }
        let is_mutual = only_best(&rivals).is_some_and(|rival| rival.path == path);
        is_mutual.then(|| self.origin(path, 0, best.old_path, best.matching, names))?
    }

    /// A small part such as `permissions` looks the same in many places, so inside a new part its surroundings count.
    fn fits_in(&self, source: &Source, path: PathId, old_path: PathId, names: &Names) -> bool {
        let was_there = |above: PathId| self.own().is_some_and(|own| own.before.has(above));
        let fresh = names.upwards(path).skip(1);
        let fresh = fresh.take_while(|above| names.parent(*above).is_some_and(|_| !names.is_document(*above)));
        let Some(outermost) = fresh.take_while(|above| !was_there(*above)).last() else {
            return true;
        };
        let (Some(parent), Some(old_parent)) = (names.parent(path), names.parent(old_path)) else {
            return true;
        };
        let is_own = self.own().is_some_and(|own| own.file == source.file);
        if names.is_document(old_path) || is_own && names.parent(outermost) == Some(old_parent) {
            return true;
        }
        let old_outermost = climb(old_parent, &names.steps_between(outermost, parent), names);
        old_outermost.is_some_and(|old| names.last_step(old) == names.last_step(outermost))
    }

    /// For another file one equal value is enough only if one of the two files has nothing else.
    fn may_be_alone(&self, source: &Source, path: PathId, names: &Names) -> bool {
        let is_own = || self.own().is_some_and(|own| own.file == source.file);
        let is_whole_file = || self.own().is_none() && names.is_document(path);
        let has_nothing_else =
            || source.after.is_none() && source.before.values(WHOLE_FILE, names).take(2).count() == 1;
        is_own() || is_whole_file() || has_nothing_else()
    }

    fn is_new_once(&mut self, clue: &Clue, names: &Names) -> bool {
        let before = self.own().map(|own| Rc::clone(&own.before));
        let fresh = self.fresh.get_or_insert_with(|| {
            let mut fresh = HashMap::new();
            let is_new = |entry: &&Entry| before.as_ref().is_none_or(|before| !before.has(entry.path));
            for entry in self.new.entries().iter().filter(|entry| entry.is_value).filter(is_new) {
                *fresh.entry((names.last_step(entry.path), entry.content)).or_default() += 1;
            }
            fresh
        });
        fresh.get(clue) == Some(&1)
    }

    /// The value must have gone from one place only and be new at one place only.
    fn find_single(&mut self, entry: &Entry, names: &mut Names) -> Option<Origin> {
        let clue = (names.last_step(entry.path), entry.content);
        let [(number, old_path)] = *self.clues.get(&clue)?.as_slice() else {
            return None;
        };
        let is_numbered = names.is_numbered(entry.path);
        let source = self.sources.get(number)?;
        if !entry.is_telling(names)
            || is_numbered
            || self.common.contains(&clue)
            || source.is_unchanged
            || !self.may_be_alone(source, entry.path, names)
            || !self.is_new_once(&clue, names)
        {
            return None;
        }
        self.origin(entry.path, number, old_path, ONLY_VALUE, names)
    }

    /// Every place that went away with the same value below the same key.
    pub(super) fn places_with(&self, path: PathId, names: &mut Names) -> Vec<Origin> {
        const MOST_LOOKED_AT: usize = 10;
        let entry = self.new.get(path);
        let is_telling = |entry: &&Entry| entry.is_value && entry.is_telling(names) && !names.is_numbered(path);
        let Some(entry) = entry.filter(is_telling) else {
            return Vec::new();
        };
        let clue = (names.last_step(path), entry.content);
        let places = self.clues.get(&clue).filter(|places| places.len() <= MOST_LOOKED_AT);
        let matching = Match {
            same: 1,
            of: 1,
            rule: Rule::OnlyValue,
        };
        let places = places.into_iter().flatten();
        places
            .filter_map(|(source, old_path)| self.origin(path, *source, *old_path, matching, names))
            .filter(|origin| !origin.is_copy)
            .collect()
    }

    fn origin(
        &self,
        path: PathId,
        source: usize,
        old_path: PathId,
        matching: Match,
        names: &mut Names,
    ) -> Option<Origin> {
        let source = self.sources.get(source)?;
        let old = Rc::clone(&source.before);
        let numbering = Numbering::of_parts((&self.new, path), (&old, old_path), self.hasher, names);
        Some(Origin {
            path,
            old_file: source.file,
            old_path,
            old: if numbering.is_empty() {
                old
            } else {
                Rc::new(old.with_numbers(&numbering, names))
            },
            after: source.after.clone(),
            numbering: Rc::new(numbering),
            matching,
            is_copy: source.is_unchanged,
        })
    }
}

/// Goes up from a place as many steps as given, if they are the same.
fn climb(place: PathId, steps: &[Step], names: &Names) -> Option<PathId> {
    let mut place = place;
    for step in steps.iter().rev() {
        if names.last_step(place)? != *step {
            return None;
        }
        place = names.parent(place)?;
    }
    (place != WHOLE_FILE).then_some(place)
}

fn children_missing_in(has: &Snapshot, lacks: &Snapshot, parent: PathId, names: &Names) -> Vec<Entry> {
    let children = has.children(parent, names).into_iter();
    children.filter(|entry| !lacks.has(entry.path)).copied().collect()
}

/// The value must tell something and be there once on both sides.
fn only_value(new: &Entry, old: &Entry, added: &[Entry], gone: &[Entry], names: &Names) -> Option<Match> {
    let count = |entries: &[Entry]| entries.iter().filter(|entry| entry.is_same(new)).count();
    let is_numbered = |entry: &Entry| names.is_numbered(entry.path);
    let is_only = new.is_same(old)
        && new.is_value
        && old.is_value
        && new.is_telling(names)
        && !is_numbered(new)
        && !is_numbered(old)
        && count(added) == 1
        && count(gone) == 1;
    is_only.then_some(ONLY_VALUE)
}

#[derive(Clone, Copy, Debug)]
struct Overlap {
    same: usize,
    /// The equal values that are hardly equal by chance.
    telling: usize,
    old: usize,
    new: usize,
}

impl Overlap {
    fn as_half(self, of: usize, is_certain: bool) -> Option<Match> {
        let is_half = self.same > 0 && self.same * 2 >= of && (of > 1 || self.telling > 0);
        (is_half || is_certain).then_some(Match {
            same: self.same,
            of,
            rule: Rule::HalfOfTheValues,
        })
    }

    /// Two or three small values can be the same by chance in a file that has nothing to do with it.
    fn is_enough(self) -> bool {
        self.telling > 0 && (self.same >= 3 || self.same == self.new)
    }

    fn as_copy(self) -> Option<Match> {
        const FEWEST: usize = 3;
        (self.same == self.new && self.same >= FEWEST && self.telling > 0).then_some(Match {
            same: self.same,
            of: self.new,
            rule: Rule::AllValues,
        })
    }
}

struct Values {
    /// All aliases count as the same value, because two names can mean the same.
    counts: HashMap<PathId, HashMap<Option<Content>, usize>>,
}

impl Values {
    fn new(snapshot: &Snapshot, parts: &[Entry], names: &Names) -> Values {
        let mut counts = HashMap::new();
        for part in parts.iter().filter(|part| !part.is_value) {
            let counts: &mut HashMap<_, _> = counts.entry(part.path).or_default();
            for value in snapshot.values(part.path, names) {
                let content = (value.content.shape != Shape::Alias).then_some(value.content);
                *counts.entry(content).or_default() += 1;
            }
        }
        Values { counts }
    }

    /// A quick check that rules out most pairs.
    fn may_be_half(&self, part: PathId, others: &Values, other: PathId) -> bool {
        let (Some(one), Some(two)) = (self.counts.get(&part), others.counts.get(&other)) else {
            return true;
        };
        let (shared, most) = count_shared(one, two);
        shared * 2 >= most
    }
}

/// Unnamed list entries are the same ones if they have the same contents.
fn overlap(
    (new, new_path): (&Snapshot, PathId),
    (old, old_path): (&Snapshot, PathId),
    hasher: &RandomState,
    names: &mut Names,
) -> Overlap {
    let numbering = Numbering::of_parts((new, new_path), (old, old_path), hasher, names);
    let mut found = Overlap {
        same: 0,
        telling: 0,
        old: old.values(old_path, names).count(),
        new: 0,
    };
    for value in new.values(new_path, names).copied().collect::<Vec<_>>() {
        found.new += 1;
        let place = names.transfer(value.path, new_path, old_path);
        let place = numbering.older(place, names);
        if old.get(place).is_some_and(|old| old.is_same(&value)) {
            found.same += 1;
            found.telling += usize::from(value.is_telling(names));
        }
    }
    found
}

pub(super) fn compare_files(new: &Snapshot, old: &Snapshot, hasher: &RandomState, names: &mut Names) -> Option<Match> {
    let found = overlap((new, WHOLE_FILE), (old, WHOLE_FILE), hasher, names);
    found.as_half(found.old.max(found.new), false)
}

/// A document that only got another number, or a first neighbour, is not renamed.
pub(super) fn is_silent(new: PathId, old: PathId, names: &Names) -> bool {
    let is_technical = |path| {
        matches!(
            names.last_step(path),
            Some(Step::Document(DocumentName::Only | DocumentName::Number(_)))
        )
    };
    names.is_document(new) && names.is_document(old) && (is_technical(new) || is_technical(old))
}

/// `like` is the file that is followed. Files with the same ending count too.
pub(super) fn may_be_yaml(name: &str, like: &str) -> bool {
    let file_name = |path: &str| path.rsplit('/').next().unwrap_or_default().to_ascii_lowercase();
    let (name, like) = (file_name(name), file_name(like));
    let ending = |name: &str| name.rsplit_once('.').map(|(_, ending)| ending.to_string());
    let mut parts = name.split('.').skip(1);
    parts.any(|part| part == "yml" || part == "yaml") || name == like || ending(&name) == ending(&like)
}

/// A single value became a map or a list, a map became a list, or the other way round.
pub(super) fn changes_shape(old: Option<&Entry>, new: Option<&Entry>) -> bool {
    let is_collection = |entry: &Entry| matches!(entry.content.shape, Shape::Map | Shape::List);
    old.zip(new).is_some_and(|(old, new)| {
        is_collection(old) != is_collection(new) || is_collection(old) && old.content.shape != new.content.shape
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_that_may_hold_yaml() {
        for (name, expected) in [
            ("a/b.yml", true),
            ("values.yaml.gotmpl", true),
            ("B.YAML", true),
            ("docs/readme.md", false),
            ("other.conf", true),
            ("yaml/app.py", false),
        ] {
            assert_eq!(may_be_yaml(name, "x/app.conf"), expected, "{name}");
        }
    }
}
