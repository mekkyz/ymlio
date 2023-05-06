//! Values of a merge that had another place on one of its sides.

use super::event::Event;
use super::places::real_place;
use super::strand::{Choice, Strand, add_todays};
use super::{Aim, ChangeKind, Scene, Side, Walk};
use crate::history::names::{PathId, WHOLE_FILE};
use crate::history::origin::{Origin, Search};
use crate::history::repository::{CommitId, FileId, Version};
use crate::history::snapshot::{Snapshot, differences};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use ymlio_core::Result;

/// The side from which a merge itself moved something, so its history goes on there.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Lead {
    Nobody,
    /// The first side with an old place.
    First,
    Side(CommitId),
}

/// Values of a merge that had another place on one of its sides.
#[derive(Default)]
pub(super) struct Elsewhere {
    pub(super) strands: Vec<(FileId, Option<CommitId>, Strand)>,
    /// Each value with its old place, and the new name that explains it.
    pub(super) assumed: Vec<Assumed>,
}

type Assumed = (PathId, (FileId, PathId), Option<Rc<Event>>);

/// Values that were below another place of a side.
pub(super) struct Moved {
    pub(super) origin: Origin,
    pub(super) paths: HashMap<PathId, Vec<PathId>>,
    pub(super) wholes: HashSet<PathId>,
    /// The new name of each part that the main side does not have.
    pub(super) events: HashMap<PathId, Option<Rc<Event>>>,
}

impl Moved {
    pub(super) fn new(origin: Origin) -> Moved {
        Moved {
            origin,
            paths: HashMap::new(),
            wholes: HashSet::new(),
            events: HashMap::new(),
        }
    }
}

/// A merge has the value of one side under the name of the other one, so it was probably renamed there.
#[derive(Clone, Debug)]
pub(super) struct Assumption {
    /// Where the event goes in the list, if no commit explains the name.
    pub(super) position: usize,
    pub(super) event: Rc<Event>,
    /// The value in the merge, and on each side if it has another number there.
    pub(super) new: Vec<(FileId, PathId)>,
    pub(super) old: (FileId, PathId),
}

impl Walk<'_> {
    /// Looks for `own` values under another key or in another file of a side, and takes out what it finds.
    pub(super) fn find_elsewhere(
        &mut self,
        scene: &Scene,
        strand: &Strand,
        main: Option<&Snapshot>,
        places: &[(CommitId, Side)],
        lead: Lead,
        own: &mut HashSet<PathId>,
    ) -> Result<Elsewhere> {
        let mut found = Elsewhere::default();
        let Some(new) = scene.new.clone().filter(|_| !own.is_empty()) else {
            return Ok(found);
        };
        let mut lead = lead;
        for (parent, side) in places {
            let compared = differences(side.version.as_deref(), Some(&new));
            let fresh = compared.iter().filter(|one| one.old.is_none());
            let added: Vec<_> = fresh
                .clone()
                .map(|one| one.path)
                .filter(|path| own.contains(path))
                .collect();
            if added.is_empty() {
                continue;
            }
            let texts = self.telling(fresh.filter_map(|one| one.new));
            let mut search = match self.searches.remove(&(*parent, side.commit, false)) {
                Some(search) => search,
                None => self.search(scene, side, *parent, &texts, false)?,
            };
            let mut moved: BTreeMap<PathId, Moved> = BTreeMap::new();
            let mut open = Vec::new();
            for path in added {
                let was_there =
                    |path: PathId| path == WHOLE_FILE || side.version.as_ref().is_some_and(|version| version.has(path));
                let fresh = self.names.upwards(path).take_while(|above| !was_there(*above));
                // the outermost new key first, it has the most values to compare
                for above in fresh.collect::<Vec<_>>().into_iter().rev() {
                    let Some(origin) = search.find(above, above == path, self.names) else {
                        continue;
                    };
                    if lead == Lead::First {
                        lead = Lead::Side(*parent);
                    }
                    let old_path = self.names.transfer(path, above, origin.old_path);
                    let pair = origin.old.get(old_path).zip(new.get(path));
                    if !pair.is_some_and(|(old, now)| self.is_unchanged(strand, (&origin.old, old), (&new, now))) {
                        continue;
                    }
                    own.remove(&path);
                    if lead == Lead::Side(*parent) {
                        break;
                    }
                    let old = (origin.old_file, real_place(&origin, side, old_path, self.names));
                    let moved = moved.entry(above).or_insert_with(|| Moved::new(origin));
                    if strand.wholes.contains(&path) {
                        moved.wholes.insert(old_path);
                    }
                    add_todays(&mut moved.paths, old_path, strand.todays(path).to_vec());
                    // the part that the main side does not have came with the merge
                    let is_new =
                        |above: &PathId| *above != moved.origin.path && !main.is_some_and(|main| main.has(*above));
                    let outermost = self.names.upwards(path).take_while(is_new).last();
                    let part = outermost
                        .filter(|_| main.is_some_and(|main| main.has(moved.origin.path)))
                        .unwrap_or(moved.origin.path);
                    let event = match moved.events.get(&part) {
                        Some(event) => event.clone(),
                        None if self.aim == Aim::Everything => {
                            let origin = moved.origin.inner(part, &new, self.reading.hasher, self.names);
                            let event = self.event_of(scene, side, &origin).map(Rc::new);
                            moved.events.insert(part, event.clone());
                            event
                        }
                        None => None,
                    };
                    found.assumed.push((path, old, event));
                    break;
                }
                if own.contains(&path) && lead != Lead::Side(*parent) {
                    open.push(path);
                }
            }
            for (path, origin) in self.find_changed_there(scene, *parent, &open, &search)? {
                own.remove(&path);
                let old = (origin.old_file, real_place(&origin, side, origin.old_path, self.names));
                let event = match self.aim {
                    Aim::Everything => self.event_of(scene, side, &origin).map(Rc::new),
                    Aim::LastChange => None,
                };
                let old_path = origin.old_path;
                let moved = moved.entry(path).or_insert_with(|| Moved::new(origin));
                add_todays(&mut moved.paths, old_path, strand.todays(path).to_vec());
                found.assumed.push((path, old, event));
            }
            self.searches.insert((*parent, side.commit, false), search);
            for moved in moved.into_values() {
                let Moved {
                    origin, paths, wholes, ..
                } = moved;
                let is_own_file = origin.old_file == side.file;
                let strand = Strand {
                    prefix: if is_own_file { strand.prefix } else { WHOLE_FILE },
                    choice: Choice::Only(paths),
                    wholes,
                    ..strand.clone_empty()
                };
                let strand = strand.with_older_numbers(&origin.numbering, self.names);
                let (commit, strand) = if is_own_file {
                    (side.commit, strand.with_older_numbers(&side.numbering, self.names))
                } else {
                    (self.before(origin.old_file, scene.commit, *parent)?, strand)
                };
                found.strands.push((origin.old_file, commit, strand));
            }
        }
        Ok(found)
    }

    /// Values that this side changed since the sides began, and that went away at their place.
    pub(super) fn find_changed_there(
        &mut self,
        scene: &Scene,
        parent: CommitId,
        paths: &[PathId],
        search: &Search,
    ) -> Result<Vec<(PathId, Origin)>> {
        let mut found = Vec::new();
        let mut bases: Option<Vec<CommitId>> = None;
        for path in paths {
            let places = search.places_with(*path, self.names);
            let mut origins = Vec::new();
            for origin in places {
                let commits = match &bases {
                    Some(bases) => bases.clone(),
                    None => {
                        let parents = self.repository.raw_commit(scene.commit)?.parents;
                        let mut all = Vec::new();
                        for other in parents.into_iter().filter(|other| *other != parent) {
                            all.extend(self.repository.common_commits(other, parent)?);
                        }
                        bases.insert(all).clone()
                    }
                };
                let mut is_new = !commits.is_empty();
                for commit in commits {
                    let there = origin.old.get(origin.old_path);
                    is_new &= match self.version(origin.old_file, commit)? {
                        Version::Readable(base) => !base
                            .get(origin.old_path)
                            .zip(there)
                            .is_some_and(|(one, two)| one.is_same(two)),
                        Version::Absent => true,
                        Version::Unreadable(_) | Version::Missing => false,
                    };
                }
                origins.extend(is_new.then_some(origin));
            }
            if let [_] = origins.as_slice() {
                found.extend(origins.into_iter().map(|origin| (*path, origin)));
            }
        }
        Ok(found)
    }

    /// Follows only the names of values that came from another side.
    pub(super) fn follow_names(&mut self, side: &Side, strand: &Strand, paths: &HashSet<PathId>) {
        let there = paths
            .iter()
            .copied()
            .filter(|path| side.version.as_ref().is_some_and(|version| version.has(*path)));
        let mut named = strand.only(there, self.names);
        named.is_name_only = true;
        self.send_back(side, named);
    }

    /// Remembers the names that values of a merge must have got on the way.
    pub(super) fn assume(&mut self, scene: &Scene, sides: &[Side], assumed: Vec<Assumed>) {
        if self.aim != Aim::Everything {
            return;
        }
        let position = self.events.len();
        for (path, old, event) in assumed {
            let numberings = sides.iter().map(|side| &side.numbering);
            let mut new: Vec<_> = numberings
                .map(|numbering| (scene.file, numbering.older(path, self.names)))
                .collect();
            new.push((scene.file, path));
            self.assumptions.extend(event.map(|event| Assumption {
                position,
                event,
                new,
                old,
            }));
        }
    }

    /// Lists the assumed names that no other commit explains, and shows the events that do explain one.
    pub(super) fn check_assumptions(&mut self) {
        let mut assumptions = std::mem::take(&mut self.assumptions);
        assumptions.sort_by_key(|assumption| assumption.position);
        for assumption in assumptions.into_iter().rev() {
            // each place that the value had on the way, with the events that lead to it
            let mut known: HashMap<_, Vec<usize>> = assumption.new.iter().map(|place| (*place, Vec::new())).collect();
            for (number, event) in self.events.iter().enumerate().skip(assumption.position) {
                for (file, numbering) in &event.numberings {
                    for ((other, path), way) in known.clone() {
                        if other == *file {
                            let place = (other, numbering.older(path, self.names));
                            known.entry(place).or_insert(way);
                        }
                    }
                }
                let Some(before) = &event.before else {
                    continue;
                };
                for ((file, path), mut way) in known.clone() {
                    if file == event.file && self.names.contains(event.path, path) {
                        let place = (before.file, self.names.transfer(path, event.path, before.shown));
                        way.push(number);
                        known.entry(place).or_insert(way);
                    }
                }
            }
            let (file, old_path) = assumption.old;
            let is_start = |event: &Event| {
                let is_around = event.file == file && self.names.contains(event.path, old_path);
                is_around && event.kind == ChangeKind::Added
            };
            let start = self.events.iter().position(is_start).unwrap_or(usize::MAX);
            // a name that is older than the value does not explain how the value got it
            let way = known.remove(&assumption.old);
            if let Some(way) = way.filter(|way| way.iter().all(|number| *number < start)) {
                way.into_iter().for_each(|number| self.show_hidden(number));
            } else if self.told.insert(assumption.event.key()) {
                self.events
                    .insert(assumption.position, Rc::unwrap_or_clone(assumption.event));
            }
        }
    }

    pub(super) fn show_hidden(&mut self, number: usize) {
        if let Some(event) = self.events.get_mut(number)
            && event.is_hidden
        {
            event.is_hidden = !self.told.insert(event.key());
        }
    }
}
