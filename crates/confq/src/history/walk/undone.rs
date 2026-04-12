//! What a merge did not take from one of its sides.

use super::merge::Shares;
use super::strand::Strand;
use super::{Aim, Scene, Side, Walk};
use crate::history::names::{PathId, WHOLE_FILE};
use crate::history::repository::{CommitId, FileId, Version};
use crate::history::snapshot::Snapshot;
use confq_core::Result;
use std::collections::HashSet;
use std::rc::Rc;

pub(crate) struct LeftOut {
    pub(crate) merge: CommitId,
    pub(crate) file: FileId,
    /// Only if a part around it was asked for.
    pub(crate) path: Option<PathId>,
    /// As it is written there.
    pub(crate) value: String,
    /// It was on the main line until then.
    pub(crate) was_live: bool,
}

impl Walk<'_> {
    /// Values that only one side changed, and that still have their old state in the merge.
    pub(super) fn find_undone(
        &mut self,
        scene: &Scene,
        strand: &Strand,
        sides: &[Side],
        shares: &mut Shares,
    ) -> Result<Vec<HashSet<PathId>>> {
        let mut undone = vec![HashSet::new(); sides.len()];
        if strand.is_name_only {
            return Ok(undone);
        }
        let new = scene.new.clone();
        let is_there = |path: PathId| path == WHOLE_FILE || new.as_ref().is_some_and(|new| new.has(path));
        for (number, side) in sides.iter().enumerate() {
            for (owner, other) in sides.iter().enumerate().filter(|(owner, _)| *owner != number) {
                let paths = shares.different.get(number).into_iter().flatten().copied();
                // a value that went away with the part around it can have another name
                let has_place = |path: &PathId| is_there(*path) || self.names.parent(*path).is_none_or(is_there);
                let paths: Vec<_> = paths
                    .filter(|path| shares.owner(*path) == Some(owner) && has_place(path))
                    .collect();
                if paths.is_empty() {
                    continue;
                }
                let Some(bases) = self.bases(scene, side, other)? else {
                    continue;
                };
                let (mut old, mut lost) = (HashSet::new(), Vec::new());
                for path in paths {
                    let mut states = bases
                        .iter()
                        .map(|base| base.version.clone())
                        .collect::<Vec<_>>()
                        .into_iter();
                    if states
                        .clone()
                        .all(|base| self.is_same_at(strand, base.as_deref(), new.as_deref(), path))
                    {
                        old.insert(path);
                    } else if !states
                        .any(|base| self.is_same_at(strand, base.as_deref(), side.version.as_deref(), path))
                    {
                        lost.push(path);
                    }
                }
                if old.is_empty() && lost.is_empty() {
                    continue;
                }
                let parent = self.parents_of(scene, sides)?.get(number).copied().flatten();
                let is_live = match parent {
                    Some(parent) => self.repository.is_on_main_line(parent)?,
                    None => false,
                };
                let was_live = is_live && self.repository.is_on_main_line(scene.commit)?;
                let left_out = lost.into_iter().filter(|_| was_live);
                let mut left_out: Vec<_> = left_out.chain(old.iter().copied().filter(|_| !is_live)).collect();
                // a value that is gone has its own explanation
                left_out.retain(|path| is_there(*path) && self.aim == Aim::Everything);
                left_out.sort_unstable();
                for path in left_out {
                    let version = side.version.as_ref();
                    let Some((version, entry)) = version.and_then(|version| Some((version, version.get(path)?))) else {
                        continue;
                    };
                    let is_asked = path == strand.prefix;
                    if is_asked || entry.is_value {
                        self.left_out.push(LeftOut {
                            merge: scene.commit,
                            file: scene.file,
                            path: (!is_asked).then_some(path),
                            value: version.raw_value(entry).to_string(),
                            was_live,
                        });
                    }
                }
                if is_live {
                    for taken in &mut shares.taken {
                        taken.retain(|path| !old.contains(path));
                    }
                    if let Some(undone) = undone.get_mut(number) {
                        undone.extend(old);
                    }
                }
            }
        }
        Ok(undone)
    }

    /// The versions where two sides split, `None` if that is not known.
    pub(super) fn bases(&mut self, scene: &Scene, one: &Side, two: &Side) -> Result<Option<Rc<[Side]>>> {
        let (Some(first), Some(second)) = (one.commit, two.commit) else {
            return Ok(None);
        };
        if one.file != two.file {
            return Ok(None);
        }
        let key = (first.min(second), first.max(second));
        if let Some(known) = self.bases.get(&key) {
            return Ok(known.clone());
        }
        let commits = self.repository.common_versions(one.file, first, second);
        let mut found = Vec::new();
        let mut is_known = !commits.is_empty() || !self.repository.has_ends();
        if commits.is_empty() {
            // the file is newer than that
            found.push(Side::new(one.file, None, None));
        }
        for commit in commits {
            let version = match self.version(one.file, commit)? {
                Version::Readable(snapshot) => Some(snapshot),
                Version::Absent => None,
                Version::Unreadable(_) | Version::Missing => {
                    is_known = false;
                    break;
                }
            };
            found.push(self.with_numbers(scene, Side::new(one.file, Some(commit), version)));
        }
        let found: Option<Rc<[Side]>> = is_known.then(|| found.into());
        self.bases.insert(key, found.clone());
        Ok(found)
    }

    pub(super) fn is_same_at(
        &mut self,
        strand: &Strand,
        old: Option<&Snapshot>,
        new: Option<&Snapshot>,
        path: PathId,
    ) -> bool {
        let at = |version: Option<&Snapshot>| version.and_then(|version| version.get(path)).copied();
        match (old.zip(at(old)), new.zip(at(new))) {
            (None, None) => true,
            (Some((old, before)), Some((new, now))) => self.is_unchanged(strand, (old, &before), (new, &now)),
            _ => false,
        }
    }
}
