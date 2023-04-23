//! A merge: each value is followed on the side that it came from.

use super::event::Event;
use super::older_name::renamed_file;
use super::places::{Trace, real_place};
use super::strand::{Choice, Strand, add_todays};
use super::{Aim, Scene, Side, Walk};
use crate::history::names::{PathId, WHOLE_FILE};
use crate::history::origin::{Search, Source};
use crate::history::repository::{CommitId, FileId};
use crate::history::snapshot::Compared;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use ymlio_core::Result;

/// A merge has the value of one side under the name of the other one, so it was probably renamed there.
#[derive(Clone, Debug)]
pub(super) struct Assumption {
    /// Where the event goes in the list, if no commit explains the name.
    position: usize,
    event: Event,
    /// The value in the merge, and on each side if it has another number there.
    new: Vec<(FileId, PathId)>,
    old: (FileId, PathId),
}

impl Walk<'_> {
    /// Each value is followed on a side that has the same one.
    pub(super) fn follow_merge(
        &mut self,
        scene: &Scene,
        strand: Strand,
        sides: &[Side],
        parents: &[CommitId],
    ) -> Result<()> {
        let compared: Vec<_> = sides
            .iter()
            .map(|side| Compared::new(side.version.as_deref(), scene.new.as_deref()))
            .collect();
        let concerning: Vec<HashSet<PathId>> = compared
            .iter()
            .map(|compared| self.concerning(&strand, compared))
            .collect();
        let is_main = |side: &Side| side.older_name.is_none() && side.version.is_some();
        let main = sides.iter().position(is_main).unwrap_or(0);
        let mut taken: Vec<HashSet<PathId>> = vec![HashSet::new(); sides.len()];
        let mut own = HashSet::new();
        for path in concerning.iter().flatten().copied().collect::<HashSet<_>>() {
            let differs = |side: usize| concerning.get(side).is_none_or(|paths| paths.contains(&path));
            let owner = std::iter::once(main).chain(0..sides.len()).find(|side| !differs(*side));
            match owner {
                Some(side) if side == main => {}
                Some(side) => {
                    if let Some(taken) = taken.get_mut(side) {
                        taken.insert(path);
                    }
                }
                None => {
                    own.insert(path);
                }
            }
        }
        // a key may have been renamed on one side and the value below it changed on the other one
        let mut names_wanted: HashSet<PathId> = HashSet::new();
        let mut assumed = Vec::new();
        for (side, compared) in sides.iter().zip(&compared) {
            let added: Vec<_> = compared
                .differences
                .iter()
                .filter(|difference| difference.old.is_none() && own.contains(&difference.path))
                .map(|difference| difference.path)
                .collect();
            let Some(new) = scene.new.clone().filter(|_| !added.is_empty()) else {
                continue;
            };
            let sources = side.version.clone().map(|old| Source {
                file: side.file,
                before: old,
                after: Some(Rc::clone(&new)),
                is_unchanged: false,
            });
            let sources = sources.into_iter().collect();
            let mut search = Search::new(Rc::clone(&new), side.file, sources, self.reading.hasher, self.names);
            let (mut moved, mut wholes) = (HashMap::new(), strand.wholes.clone());
            for path in added {
                let was_there = |path: &PathId| {
                    *path == WHOLE_FILE || side.version.as_ref().is_some_and(|version| version.has(*path))
                };
                let fresh = self.names.upwards(path).take_while(|above| !was_there(above));
                // the outermost new key first, it has the most values to compare
                for above in fresh.collect::<Vec<_>>().into_iter().rev() {
                    let Some(origin) = search.find(above, above == path, self.names) else {
                        continue;
                    };
                    let old_path = self.names.transfer(path, above, origin.old_path);
                    let pair = origin.old.get(old_path).zip(new.get(path));
                    if pair.is_some_and(|(old, now)| self.is_unchanged(&strand, (&origin.old, old), (&new, now))) {
                        if strand.wholes.contains(&path) {
                            wholes.insert(old_path);
                        }
                        add_todays(&mut moved, old_path, strand.todays(path).to_vec());
                        own.remove(&path);
                        names_wanted.insert(path);
                        let old = (side.file, real_place(&origin, side, old_path, self.names));
                        assumed.push((path, old, self.event_of(scene, side, &origin)));
                        break;
                    }
                }
            }
            let moved = Strand {
                choice: Choice::Only(moved),
                wholes,
                ..strand.clone_empty()
            };
            self.send_back(side, moved);
        }
        for (side, taken) in sides.iter().zip(&taken) {
            let Some(renamed) = renamed_file(scene, side) else {
                continue;
            };
            for path in taken
                .iter()
                .filter(|path| side.version.as_ref().is_some_and(|version| version.has(**path)))
            {
                let old = (side.file, side.real_place(*path, self.names));
                assumed.push((*path, old, Some(renamed.clone())));
            }
            names_wanted.extend(taken);
        }
        if self.aim == Aim::Everything {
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
        if self.aim == Aim::Everything && !strand.is_name_only && !names_wanted.is_empty() {
            for side in sides.iter().filter(|side| side.older_name.is_none()) {
                let there = names_wanted
                    .iter()
                    .copied()
                    .filter(|path| side.version.as_ref().is_some_and(|version| version.has(*path)));
                let mut named = strand.only(there, self.names);
                named.is_name_only = true;
                self.send_back(side, named);
            }
        }
        // what is different from all sides was changed in the merge itself
        if !own.is_empty() {
            let has_any = |path: &PathId| {
                let has = |side: &&Side| side.version.as_ref().is_some_and(|version| version.has(*path));
                sides.iter().find(has).or(sides.get(main))
            };
            let mut groups: HashMap<FileId, (Side, HashSet<PathId>)> = HashMap::new();
            for path in &own {
                let first = sides
                    .get(main)
                    .filter(|side| side.version.as_ref().is_some_and(|version| version.has(*path)));
                if let Some(side) = first.or(has_any(path)) {
                    let group = groups
                        .entry(side.file)
                        .or_insert_with(|| (side.clone(), HashSet::new()));
                    group.1.insert(*path);
                }
            }
            let only = strand.only(own.iter().copied(), self.names);
            for (side, paths) in groups.into_values() {
                let compared = Compared::new(side.version.as_deref(), scene.new.as_deref());
                let concerning = strand.concerning(&compared, self.names);
                let changed: Vec<_> = concerning
                    .into_iter()
                    .filter(|difference| paths.contains(&difference.path))
                    .collect();
                self.tell_changes(scene, &only, &side, &changed, &Trace::default(), parents)?;
            }
            if self.aim == Aim::Everything {
                for taken in &mut taken {
                    taken.extend(&own);
                }
            }
        }
        let mut elsewhere: HashSet<PathId> = names_wanted;
        for (number, (side, taken)) in sides.iter().zip(&taken).enumerate() {
            if number != main {
                elsewhere.extend(taken.iter().filter(|path| !own.contains(path)));
                self.send_back(side, strand.only(taken.iter().copied(), self.names));
            }
        }
        if self.aim == Aim::LastChange {
            elsewhere.extend(&own);
        }
        if let Some(side) = sides.get(main) {
            self.send_back(side, strand.without(&elsewhere));
        }
        Ok(())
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
            if let Some(way) = known.remove(&assumption.old) {
                way.into_iter().for_each(|number| self.show_hidden(number));
            } else if self.told.insert(assumption.event.key()) {
                self.events.insert(assumption.position, assumption.event);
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
