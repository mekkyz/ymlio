//! A merge: each value is followed on the side that it came from.

use super::elsewhere::{Elsewhere, Lead};
use super::older_name::renamed_file;
use super::places::Trace;
use super::strand::{Choice, Strand};
use super::{Aim, ChangeKind, Scene, Side, Walk};
use crate::history::graph::only_first;
use crate::history::names::PathId;
use crate::history::repository::{CommitId, Version};
use crate::history::snapshot::Compared;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use ymlio_core::Result;

/// Which side of a merge each value is followed on.
pub(super) struct Shares {
    /// The side for everything that is the same on several ones.
    pub(super) main: usize,
    /// For each side what is different there.
    pub(super) different: Vec<HashSet<PathId>>,
    /// For each side but the main one what is followed there.
    pub(super) taken: Vec<HashSet<PathId>>,
    /// What is different from all sides.
    pub(super) own: HashSet<PathId>,
}

impl Shares {
    pub(super) fn owner(&self, path: PathId) -> Option<usize> {
        let taken = self.taken.iter().position(|taken| taken.contains(&path));
        taken.or((!self.own.contains(&path)).then_some(self.main))
    }
}

impl Walk<'_> {
    /// Adds the sides on which nothing happened to the file, or on which it had another name.
    pub(super) fn all_sides(&mut self, scene: &Scene, sides: Vec<Side>, parents: &[CommitId]) -> Result<Vec<Side>> {
        let known = self.parents_of(scene, &sides)?;
        let mut found = sides;
        for (side, parent) in found.iter_mut().zip(&known) {
            side.parent = *parent;
        }
        let mut is_renamed = false;
        for parent in parents {
            // without a version it may have had another name there
            let is_known = |side: &Side| side.parent == Some(*parent) && side.version.is_some();
            if found.iter().any(is_known) {
                continue;
            }
            let start = if parents.len() > 1 && self.repository.has_file(scene.file, *parent)? {
                self.repository.newest(scene.file, *parent)?
            } else {
                None
            };
            let versions = self.read_back(scene.file, start.into_iter().collect())?.found;
            let there = versions.into_iter().find_map(|(commit, version)| match version {
                Version::Readable(old) => Some(Side::new(scene.file, Some(commit), Some(old))),
                _ => None,
            });
            let side = match there {
                Some(side) if found.iter().any(|known| known.commit == side.commit) => continue,
                Some(side) => side,
                None => match self.older_name(scene, *parent)? {
                    Some(side) => {
                        is_renamed = true;
                        side
                    }
                    None => continue,
                },
            };
            let side = self.with_numbers(scene, side);
            self.note_numbers(scene, std::slice::from_ref(&side));
            found.push(Side {
                parent: Some(*parent),
                is_left_out: true,
                ..side
            });
        }
        if is_renamed {
            found.retain(|side| side.version.is_some());
        }
        Ok(found)
    }

    /// The real commit before a merge for each of its sides, if it can be told.
    pub(super) fn parents_of(&mut self, scene: &Scene, sides: &[Side]) -> Result<Vec<Option<CommitId>>> {
        let mut found: Vec<_> = sides.iter().map(|side| side.parent).collect();
        let parents = self.repository.raw_commit(scene.commit)?.parents;
        for (side, found) in sides.iter().zip(&mut found) {
            let commit = side.commit.filter(|_| side.file == scene.file && found.is_none());
            if let Some(commit) = commit {
                *found = self.repository.real_parent(scene.file, scene.commit, commit, &parents);
            }
        }
        for parent in parents {
            if found.contains(&Some(parent)) {
                continue;
            }
            let content = self.repository.content_id(scene.file, parent)?;
            for (side, found) in sides.iter().zip(&mut found) {
                let Some(commit) = side.commit.filter(|_| found.is_none() && side.file == scene.file) else {
                    continue;
                };
                if self.repository.content_id(scene.file, commit)? == content {
                    *found = Some(parent);
                    break;
                }
            }
        }
        Ok(found)
    }

    /// The side that is on the main line, or the older one if the file began twice.
    pub(super) fn main_side(&mut self, scene: &Scene, sides: &[Side]) -> Result<usize> {
        let key: Vec<_> = sides.iter().map(|side| side.commit).collect();
        if let Some((_, known)) = self.main_side.as_ref().filter(|(known, _)| *known == key) {
            return Ok(*known);
        }
        let may_lead = |side: &Side| side.older_name.is_none() && side.version.is_some() && !side.is_left_out;
        let able: Vec<_> = (0..sides.len())
            .filter(|side| sides.get(*side).is_some_and(may_lead))
            .collect();
        let mut main = able.first().copied().unwrap_or(0);
        if able.len() > 1 {
            let found = match self.older_side(scene, sides) {
                Some(older) => Some(older),
                None => self.side_on_main_line(scene, sides, &able)?,
            };
            main = found.unwrap_or(main);
        }
        self.main_side = Some((key, main));
        Ok(main)
    }

    /// The side from the main line, otherwise one with the same file as the merge.
    pub(super) fn side_on_main_line(&mut self, scene: &Scene, sides: &[Side], able: &[usize]) -> Result<Option<usize>> {
        let parents = self.parents_of(scene, sides)?;
        for side in able {
            if let Some(parent) = parents.get(*side).copied().flatten()
                && self.repository.is_on_main_line(parent)?
            {
                return Ok(Some(*side));
            }
        }
        let content = self.repository.content_id(scene.file, scene.commit)?;
        for side in able {
            if let Some(commit) = sides.get(*side).and_then(|side| side.commit)
                && self.repository.content_id(scene.file, commit)? == content
            {
                return Ok(Some(*side));
            }
        }
        Ok(None)
    }

    /// The side on which the file began first. Others can have got a copy of it.
    pub(super) fn older_side(&self, scene: &Scene, sides: &[Side]) -> Option<usize> {
        let commits = sides.iter().filter(|side| side.file == scene.file && !side.is_left_out);
        let began = commits.map(|side| self.repository.began(scene.file, side.commit?));
        only_first(&began.collect::<Option<Vec<_>>>()?)
    }

    /// Several versions before this one.
    pub(super) fn follow_merge(&mut self, scene: &Scene, strand: Strand, sides: &[Side], is_cut: bool) -> Result<()> {
        let main = self.main_side(scene, sides)?;
        let own = self.share(scene, &strand, sides, main).own;
        if own.is_empty() {
            return self.follow_sides(scene, strand, sides, &[]);
        }
        if !is_cut {
            return self.explain(scene, strand, sides.to_vec());
        }
        if !strand.is_name_only {
            self.tell_present(scene, &strand.only(own.iter().copied(), self.names));
        }
        self.follow_sides(scene, strand.without(&own), sides, &[])
    }

    /// Finds a side for each value that has the same one, the main one first.
    pub(super) fn share(&self, scene: &Scene, strand: &Strand, sides: &[Side], main: usize) -> Shares {
        let new = scene.new.as_deref();
        let compared: Vec<_> = sides
            .iter()
            .map(|side| Compared::new(side.version.as_deref(), new))
            .collect();
        let different: Vec<_> = compared
            .iter()
            .map(|compared| self.concerning(strand, compared))
            .collect();
        let parts: Vec<HashSet<PathId>> = compared
            .iter()
            .map(|compared| strand.parts_around_lost(new, &compared.differences, self.names))
            .map(|parts| parts.into_iter().collect())
            .collect();
        let mut main = main;
        let mut taken = vec![HashSet::new(); sides.len()];
        let mut own = HashSet::new();
        // a side without the parts around a value that is gone says nothing about it
        if parts.get(main).is_some_and(|parts| !parts.is_empty()) {
            let speaks = |side: usize, path: PathId| {
                let has_part = |parts: &HashSet<PathId>| self.names.upwards(path).any(|above| parts.contains(&above));
                !parts.get(side).is_some_and(has_part)
                    && !different.get(side).is_some_and(|paths| paths.contains(&path))
            };
            match &strand.choice {
                Choice::AllBut(_) => {
                    main = (0..sides.len())
                        .find(|side| speaks(*side, strand.prefix))
                        .unwrap_or(main);
                }
                Choice::Only(paths) => {
                    for path in paths.keys().filter(|path| !new.is_some_and(|new| new.has(**path))) {
                        let side = std::iter::once(main)
                            .chain(0..sides.len())
                            .find(|side| speaks(*side, *path));
                        if let Some(taken) = side.filter(|side| *side != main).and_then(|side| taken.get_mut(side)) {
                            taken.insert(*path);
                        }
                    }
                }
            }
        }
        for path in different.iter().flatten() {
            let is_same = |side: &usize| different.get(*side).is_some_and(|paths| !paths.contains(path));
            match std::iter::once(main).chain(0..sides.len()).find(is_same) {
                Some(side) if side == main => {}
                Some(side) => {
                    if let Some(taken) = taken.get_mut(side) {
                        taken.insert(*path);
                    }
                }
                None => {
                    own.insert(*path);
                }
            }
        }
        Shares {
            main,
            different,
            taken,
            own,
        }
    }

    /// Follows each value on its side, and tells what the merge itself did.
    pub(super) fn follow_sides(
        &mut self,
        scene: &Scene,
        strand: Strand,
        sides: &[Side],
        parents: &[CommitId],
    ) -> Result<()> {
        let main = self.main_side(scene, sides)?;
        let mut shares = self.share(scene, &strand, sides, main);
        let undone = self.find_undone(scene, &strand, sides, &mut shares)?;
        let main = shares.main;
        let there = sides.get(main).and_then(|side| side.version.clone());
        let places = places_before(scene, sides, parents);
        let found = self.find_elsewhere(scene, &strand, there.as_deref(), &places, Lead::Nobody, &mut shares.own)?;
        let Elsewhere { strands, mut assumed } = found;
        // a key may have been renamed on one side and the value below it changed on the other one
        let mut names_wanted: HashSet<PathId> = assumed.iter().map(|(path, _, _)| *path).collect();
        for (file, commit, strand) in strands {
            self.send(file, commit, strand);
        }
        for (side, taken) in sides.iter().zip(&shares.taken) {
            let Some(renamed) = renamed_file(scene, side).map(Rc::new) else {
                continue;
            };
            for path in taken
                .iter()
                .filter(|path| side.version.as_ref().is_some_and(|version| version.has(**path)))
            {
                let old = (side.file, side.real_place(*path, self.names));
                assumed.push((*path, old, Some(Rc::clone(&renamed))));
            }
            names_wanted.extend(taken);
        }
        self.assume(scene, sides, assumed);
        if self.aim == Aim::Everything && !strand.is_name_only && !names_wanted.is_empty() {
            for side in sides.iter().filter(|side| side.older_name.is_none()) {
                self.follow_names(side, &strand, &names_wanted);
            }
        }
        // what is different from all sides was changed in the merge itself, seen from its first side
        let first = sides
            .iter()
            .position(|side| side.parent.is_some() && side.parent.as_ref() == parents.first());
        let mut groups: BTreeMap<usize, HashSet<PathId>> = BTreeMap::new();
        for path in &shares.own {
            let has_path = |side: &usize| {
                let version = sides.get(*side).and_then(|side| side.version.as_ref());
                version.is_some_and(|version| version.has(*path))
            };
            let side = first.into_iter().chain([main]).chain(0..sides.len()).find(has_path);
            groups.entry(side.unwrap_or(main)).or_default().insert(*path);
        }
        for (number, paths) in groups.into_iter().chain(undone.clone().into_iter().enumerate()) {
            if let Some(side) = sides.get(number).filter(|_| !paths.is_empty()) {
                self.tell_in_merge(scene, &strand, side, &paths, parents)?;
            }
        }
        let mut elsewhere = names_wanted;
        let is_overview = self.aim == Aim::LastChange;
        for (number, ((side, taken), undone)) in sides.iter().zip(shares.taken).zip(undone).enumerate() {
            let mut followed = taken;
            if number != main {
                followed.extend(undone);
                elsewhere.extend(&followed);
            }
            if !is_overview {
                followed.extend(&shares.own);
            }
            if number != main {
                let followed = strand.only(followed.into_iter(), self.names);
                let followed = self.without_told(scene, followed);
                self.send_back(side, followed);
            }
        }
        if let Some(side) = sides.get(main) {
            let strand = self.without_told(scene, strand);
            self.send_back(side, strand.without(&elsewhere));
        }
        Ok(())
    }

    /// A merge of which only one side has the file, or none.
    pub(super) fn follow_merge_of_one(
        &mut self,
        scene: &Scene,
        strand: Strand,
        side: Option<&Side>,
        parents: &[CommitId],
    ) -> Result<()> {
        let old = side.and_then(|side| side.version.clone());
        let compared = Compared::new(old.as_deref(), scene.new.as_deref());
        let mut own = self.concerning(&strand, &compared);
        let sides: Vec<_> = side.into_iter().cloned().collect();
        let places = places_before(scene, &sides, parents);
        let lead = side.and_then(|side| side.parent).map_or(Lead::First, Lead::Side);
        let found = self.find_elsewhere(scene, &strand, old.as_deref(), &places, lead, &mut own)?;
        let taken: HashSet<PathId> = found.assumed.iter().map(|(path, _, _)| *path).collect();
        for (file, commit, strand) in found.strands {
            self.send(file, commit, strand);
        }
        self.assume(scene, &sides, found.assumed);
        if let Some(side) = side.filter(|_| self.aim == Aim::Everything && !strand.is_name_only && !taken.is_empty()) {
            self.follow_names(side, &strand, &taken);
        }
        let absent = Side::new(scene.file, None, None);
        self.follow_one_side(scene, strand.without(&taken), side.unwrap_or(&absent), parents)
    }

    /// Tells what a merge did to some values of one of its sides.
    pub(super) fn tell_in_merge(
        &mut self,
        scene: &Scene,
        strand: &Strand,
        side: &Side,
        paths: &HashSet<PathId>,
        parents: &[CommitId],
    ) -> Result<()> {
        let only = strand.only(paths.iter().copied(), self.names);
        let compared = Compared::new(side.version.as_deref(), scene.new.as_deref());
        let changed = strand.concerning(&compared, self.names).into_iter();
        let changed: Vec<_> = changed.filter(|difference| paths.contains(&difference.path)).collect();
        self.tell_changes(scene, &only, side, &changed, &Trace::default(), parents)
    }

    /// In the overview a value ends with its last change, but a new one may have been there before.
    pub(super) fn without_told(&self, scene: &Scene, strand: Strand) -> Strand {
        if self.aim != Aim::LastChange {
            return strand;
        }
        let told = self
            .events
            .iter()
            .filter(|event| event.commit == scene.commit && event.kind != ChangeKind::Added);
        strand.without(&told.map(|event| event.path).collect())
    }
}

/// Each side of a merge with the version that it has, or without one.
pub(super) fn places_before(scene: &Scene, sides: &[Side], parents: &[CommitId]) -> Vec<(CommitId, Side)> {
    let side_of = |parent: &CommitId| sides.iter().find(|side| side.parent == Some(*parent)).cloned();
    let places = parents.iter().map(|parent| {
        let side = side_of(parent).unwrap_or_else(|| Side::new(scene.file, None, None));
        (*parent, side)
    });
    places.collect()
}
