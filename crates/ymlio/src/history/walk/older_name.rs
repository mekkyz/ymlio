//! The names that a file had before, and the one that it got.

use super::event::{Before, Event, event};
use super::strand::{Choice, Strand};
use super::{Aim, ChangeKind, Scene, Side, Walk};
use crate::history::names::{PathId, WHOLE_FILE};
use crate::history::numbering::Numbering;
use crate::history::origin::{Match, compare_files, may_be_yaml};
use crate::history::repository::{CommitId, FileId, NOT_COMMITTED, Version};
use crate::history::snapshot::Snapshot;
use std::collections::HashSet;
use std::rc::Rc;
use ymlio_core::Result;

/// The file had another name on this side.
#[derive(Clone, Copy, Debug)]
pub(super) struct OlderName {
    pub(super) matching: Match,
    /// The commit that gave the file its new name, perhaps with a content that cannot be read.
    pub(super) commit: CommitId,
    pub(super) before: CommitId,
}

pub(crate) struct OlderFile {
    pub(crate) file: FileId,
    /// The last version that can be read, and its commit.
    pub(crate) version: Rc<Snapshot>,
    pub(crate) commit: CommitId,
    /// The last commit in which the file has this name.
    pub(crate) before: CommitId,
}

impl Walk<'_> {
    pub(crate) fn older_file(&mut self, scene: &Scene, parent: CommitId) -> Result<Option<OlderFile>> {
        let Some(side) = self.older_name(scene, parent)? else {
            return Ok(None);
        };
        let (version, commit, name) = (side.version, side.commit, side.older_name);
        let older = version.zip(commit).zip(name);
        Ok(older.map(|((version, commit), name)| OlderFile {
            file: side.file,
            version,
            commit,
            before: name.before,
        }))
    }

    /// `None` if the entry is still there and only has another number.
    pub(crate) fn name_after(&mut self, file: FileId, commit: CommitId, path: PathId) -> Result<Option<PathId>> {
        let Version::Readable(new) = self.version(file, commit)? else {
            return Ok(Some(path));
        };
        if new.has(path) {
            return Ok(Some(path));
        }
        let parents = self.repository.raw_commit(commit)?.parents;
        let mut before = self.repository.parents(file, commit).to_vec();
        for parent in &parents {
            before.extend(self.repository.newest(file, *parent)?);
        }
        let mut sides = Vec::new();
        for (commit, version) in self.read_back(file, before)?.found {
            let old = version.readable();
            sides.extend(old.map(|old| Side::new(file, Some(commit), Some(old))));
        }
        let scene = Scene {
            commit,
            file,
            new: Some(Rc::clone(&new)),
        };
        let has_path = |side: &Side| side.version.as_ref().is_some_and(|old| old.has(path));
        for parent in parents {
            if !sides.iter().any(has_path) {
                sides.extend(self.older_name(&scene, parent)?);
            }
        }
        let Some(side) = sides.into_iter().find(has_path) else {
            return Ok(Some(path));
        };
        let name = self.with_numbers(&scene, side).numbering.newer(path, self.names);
        Ok((!new.has(name)).then_some(name))
    }

    /// The file under an older name in a commit before, if this commit renamed it, or a broken version before it.
    pub(super) fn older_name(&mut self, scene: &Scene, parent: CommitId) -> Result<Option<Side>> {
        let Some(new) = scene.new.clone() else {
            return Ok(None);
        };
        let mut open = match self.version(scene.file, parent)? {
            Version::Absent => return self.older_name_before(scene, &new, scene.commit, parent),
            Version::Unreadable(_) => self.repository.newest(scene.file, parent)?.into_iter().collect(),
            Version::Readable(_) | Version::Missing => Vec::new(),
        };
        let mut seen = HashSet::new();
        while let Some(commit) = open.pop() {
            if !seen.insert(commit) || !matches!(self.version(scene.file, commit)?, Version::Unreadable(_)) {
                continue;
            }
            for parent in self.repository.raw_commit(commit)?.parents {
                if matches!(self.version(scene.file, parent)?, Version::Absent)
                    && let Some(side) = self.older_name_before(scene, &new, commit, parent)?
                {
                    return Ok(Some(side));
                }
            }
            open.extend(self.repository.parents(scene.file, commit));
        }
        Ok(None)
    }

    /// Compares a version with the files that went away in the commit that gave the file its name.
    pub(super) fn older_name_before(
        &mut self,
        scene: &Scene,
        new: &Rc<Snapshot>,
        commit: CommitId,
        parent: CommitId,
    ) -> Result<Option<Side>> {
        let name = self.repository.name(scene.file).to_string();
        let changed = self.repository.changed_files(parent, commit)?;
        let mut best: Option<(FileId, Rc<Snapshot>, Match, usize)> = None;
        let mut missing = Vec::new();
        for file in changed.iter() {
            let (Some(id), None, true) = (&file.old, &file.new, may_be_yaml(&file.name, &name)) else {
                continue;
            };
            let number = self.repository.add_file(&file.name);
            let old = match self.repository.version_of((&file.name, id), self.names, self.reading)? {
                Version::Readable(old) => old,
                Version::Missing | Version::Absent => {
                    missing.push((number, parent));
                    continue;
                }
                Version::Unreadable(_) => {
                    let start = self.before(number, commit, parent)?;
                    let versions = self.read_back(number, start.into_iter().collect())?.found;
                    let Some(old) = versions.into_iter().find_map(|(_, version)| version.readable()) else {
                        continue;
                    };
                    old
                }
            };
            let Some(matching) = compare_files(new, &old, self.reading.hasher, self.names) else {
                continue;
            };
            // the file that brings the most values along, also if a smaller one is more alike
            let score = |matching: &Match, alike: usize| (matching.same, std::cmp::Reverse(matching.of), alike);
            let alike = same_ending(&file.name, &name);
            if best
                .as_ref()
                .is_none_or(|(_, _, best, other)| score(&matching, alike) > score(best, *other))
            {
                best = Some((number, old, matching, alike));
            }
        }
        let Some((number, old, matching, _)) = best else {
            // one of them can be the older name, so the history may go on there
            missing.retain(|place| !self.missing.contains(place));
            self.missing.extend(missing);
            return Ok(None);
        };
        // only now, because a commit can move hundreds of files
        let start = self.before(number, commit, parent)?;
        let back = self.read_back(number, start.into_iter().collect())?;
        let broken = back.broken.into_iter();
        self.skipped
            .extend(broken.map(|(commit, reason)| ((number, commit), reason)));
        let Some((start, _)) = back
            .found
            .into_iter()
            .find(|(_, version)| matches!(version, Version::Readable(_)))
        else {
            return Ok(None);
        };
        Ok(Some(Side {
            older_name: Some(OlderName {
                matching,
                commit,
                before: parent,
            }),
            ..Side::new(number, Some(start), Some(old))
        }))
    }

    /// The newest change of a file before a commit, seen from one of its parents.
    pub(super) fn before(&mut self, file: FileId, commit: CommitId, parent: CommitId) -> Result<Option<CommitId>> {
        if commit != NOT_COMMITTED && self.repository.raw_commit(commit)?.parents.len() == 1 {
            let newest = self.repository.newest(file, commit)?;
            return Ok(if newest == Some(commit) {
                self.repository.parents(file, commit).first().copied()
            } else {
                newest
            });
        }
        self.repository.newest(file, parent)
    }

    /// The new name of the file, and whether the value was there.
    pub(super) fn new_file_name(&self, scene: &Scene, strand: &Strand, side: &Side) -> Option<(bool, Event)> {
        let old = side.version.as_ref().filter(|_| self.aim == Aim::Everything)?;
        let was_there = match &strand.choice {
            Choice::AllBut(_) => old.below(strand.prefix, self.names).next().is_some(),
            Choice::Only(paths) => paths.keys().any(|path| old.has(*path)),
        };
        Some((was_there, renamed_file(scene, side)?))
    }

    /// The same place in a new file that has most of the values of a deleted one.
    pub(super) fn newer_name(
        &mut self,
        scene: &Scene,
        side: &Side,
        old: &Snapshot,
        path: PathId,
        parent: CommitId,
    ) -> Result<Option<Before>> {
        let name = self.repository.name(side.file).to_string();
        let changed = self.repository.changed_files(parent, scene.commit)?;
        let mut best: Option<(Before, bool)> = None;
        let mut most = 0;
        for file in changed.iter() {
            let (None, Some(id), true) = (&file.old, &file.new, may_be_yaml(&file.name, &name)) else {
                continue;
            };
            let Version::Readable(new) = self.repository.version_of((&file.name, id), self.names, self.reading)? else {
                continue;
            };
            let Some(matching) = compare_files(&new, old, self.reading.hasher, self.names) else {
                continue;
            };
            if best.is_none() || matching.same > most {
                most = matching.same;
                let file = self.repository.add_file(&file.name);
                let numbering = Numbering::of_versions(&new, old, self.reading.hasher, self.names);
                let path = numbering.newer(path, self.names);
                let place = Before {
                    file,
                    path,
                    shown: path,
                    numbering: Rc::new(numbering),
                    matching,
                };
                best = Some((place, new.has(path)));
            }
        }
        Ok(best.filter(|(_, is_there)| *is_there).map(|(place, _)| place))
    }
}

/// How many parts at the end of two paths are the same.
fn same_ending(one: &str, two: &str) -> usize {
    let pairs = one.rsplit('/').zip(two.rsplit('/'));
    pairs.take_while(|(one, two)| one == two).count()
}

pub(super) fn renamed_file(scene: &Scene, side: &Side) -> Option<Event> {
    let OlderName { matching, commit, .. } = side.older_name?;
    let before = Before {
        file: side.file,
        path: WHOLE_FILE,
        shown: WHOLE_FILE,
        numbering: Rc::default(),
        matching,
    };
    Some(Event {
        commit,
        before: Some(before),
        ..event(scene, ChangeKind::Renamed, WHOLE_FILE)
    })
}
