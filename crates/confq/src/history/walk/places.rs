//! Where the new things of a commit were before, and where the removed ones went.

use super::event::Before;
use super::strand::{Choice, Strand};
use super::{MOST_FILES, Scene, Side, Walk};
use crate::history::names::{Names, PathId, WHOLE_FILE};
use crate::history::origin::{FEWEST_INSIDE_NEW, Origin, Search, Source, may_be_yaml};
use crate::history::repository::{CommitId, FileId, NOT_COMMITTED, Texts, distance};
use crate::history::snapshot::{Entry, Snapshot, differences};
use confq_core::Result;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// A value that was at the old place of a part and is not at the new one.
pub(super) struct Lost {
    /// Where it would be now.
    pub(super) place: PathId,
    pub(super) file: FileId,
    pub(super) old: Rc<Snapshot>,
    pub(super) entry: Entry,
    /// Where it was.
    pub(super) shown: PathId,
}

#[derive(Default)]
pub(super) struct Trace {
    pub(super) origins: Vec<Origin>,
    pub(super) lost: Vec<Lost>,
}

impl<'run> Walk<'run> {
    pub(super) fn lost_on_the_way(
        &mut self,
        scene: &Scene,
        strand: &Strand,
        side: &Side,
        origins: &[Origin],
    ) -> Vec<Lost> {
        let Some(new) = scene.new.clone().filter(|_| !strand.is_name_only) else {
            return Vec::new();
        };
        let mut lost = Vec::new();
        for (origin, inner) in origins.iter().zip(paths_by_origin(strand, origins, self.names)) {
            if origin.is_copy {
                continue;
            }
            let places: Vec<(PathId, PathId)> = match &strand.choice {
                // what is gone from its own place is listed anyway
                Choice::AllBut(_)
                    if origin.old_file == side.file && self.names.contains(strand.prefix, origin.old_path) =>
                {
                    Vec::new()
                }
                Choice::AllBut(_) => {
                    let old: Vec<_> = origin.old.below(origin.old_path, self.names).copied().collect();
                    let old = old.into_iter().filter(|entry| !entry.is_merged);
                    let places = old.map(|entry| {
                        let place = self.names.transfer(entry.path, origin.old_path, origin.path);
                        (place, entry.path)
                    });
                    let places: Vec<_> = places.collect();
                    let is_wanted = |place: PathId| self.names.contains(strand.prefix, place);
                    places.into_iter().filter(|(place, _)| is_wanted(*place)).collect()
                }
                Choice::Only(_) if strand.around_lost.contains(&origin.path) => {
                    let old_place = |path| (path, self.names.transfer(path, origin.path, origin.old_path));
                    inner.into_iter().map(old_place).collect()
                }
                Choice::Only(_) => Vec::new(),
            };
            let gone = places.into_iter().filter(|(place, _)| !new.has(*place));
            for (place, old_place) in gone {
                let entry = origin.old.get(old_place);
                let Some(entry) = entry.filter(|_| !origin.stays(old_place, self.names)) else {
                    continue;
                };
                lost.push(Lost {
                    place,
                    file: origin.old_file,
                    old: Rc::clone(&origin.old),
                    entry: *entry,
                    shown: real_place(origin, side, old_place, self.names),
                });
            }
        }
        lost
    }

    pub(super) fn find_origins(
        &mut self,
        scene: &Scene,
        side: &Side,
        parent: CommitId,
        added: &[PathId],
        texts: &Texts,
    ) -> Result<Vec<Origin>> {
        let Some(new) = scene.new.clone().filter(|_| !added.is_empty()) else {
            return Ok(Vec::new());
        };
        let old = side.version.clone();
        let was_there = |path| path == WHOLE_FILE || old.as_ref().is_some_and(|old| old.has(path));
        let mut around: HashSet<PathId> = HashSet::new();
        let (mut open, mut seen) = (Vec::new(), HashSet::new());
        for path in added {
            let mut top = *path;
            for above in self.names.upwards(*path) {
                if was_there(above) {
                    break;
                }
                top = above;
                around.insert(above);
            }
            if seen.insert(top) {
                open.push(top);
            }
        }
        open.sort_by_key(|path| std::cmp::Reverse(new.get(*path).map(|entry| entry.span.start)));
        let key = (parent, side.commit, side.version.is_none());
        let mut search = match self.searches.remove(&key) {
            Some(search) => search,
            None => self.search(scene, side, parent, texts, side.version.is_none())?,
        };
        let mut found = Vec::new();
        while let Some(path) = open.pop() {
            // a single value counts below an old key, and at the top of a new file
            let is_at_top =
                |names: &Names, path| old.is_none() && names.parent(path).is_some_and(|above| names.is_document(above));
            let may_be_alone = is_at_top(self.names, path) || self.names.parent(path).is_some_and(was_there);
            if let Some(origin) = search.find(path, may_be_alone, self.names) {
                found.push(origin);
                continue;
            }
            for child in new.children(path, self.names).into_iter().rev() {
                if around.contains(&child.path) && (!child.is_value || is_at_top(self.names, child.path)) {
                    open.push(child.path);
                }
            }
        }
        self.searches.insert(key, search);
        Ok(found)
    }

    pub(super) fn telling<'all>(&self, entries: impl Iterator<Item = &'all Entry>) -> Texts {
        let telling = entries.filter(|entry| entry.is_value && entry.is_telling(self.names));
        Texts::new(telling.map(|entry| self.names.text(entry.written)))
    }

    pub(super) fn search(
        &mut self,
        scene: &Scene,
        side: &Side,
        parent: CommitId,
        texts: &Texts,
        has_copies: bool,
    ) -> Result<Search<'run>> {
        let new = scene.new.clone();
        let mut sources: Vec<Source> = Vec::new();
        if let Some(old) = &side.version {
            sources.push(Source {
                file: side.file,
                before: Rc::clone(old),
                after: new.clone(),
                is_unchanged: false,
            });
        }
        let own_name = self.repository.name(scene.file).to_string();
        let changed = self.repository.changed_files(parent, scene.commit)?;
        let mut names_changed = HashSet::new();
        let mut candidates: Vec<_> = changed
            .iter()
            .filter(|file| file.name != own_name && may_be_yaml(&file.name, &own_name))
            .collect();
        candidates.sort_by_key(|file| distance(&file.name, &own_name));
        for file in candidates.into_iter().take(MOST_FILES) {
            names_changed.insert(file.name.clone());
            if self.repository.name(side.file) != file.name {
                sources.extend(self.source(&file.name, file.old.as_deref(), file.new.as_deref(), texts)?);
            }
        }
        if has_copies && scene.commit != NOT_COMMITTED {
            let mut near = self.repository.files_near(parent, scene.file, MOST_FILES)?;
            near.retain(|(name, _)| may_be_yaml(name, &own_name) && !names_changed.contains(name));
            for (name, id) in near.into_iter().take(MOST_FILES) {
                let before = self
                    .repository
                    .version_with((&name, &id), texts, self.names, self.reading)?;
                if let Some(before) = before.readable() {
                    sources.push(Source {
                        file: self.repository.add_file(&name),
                        before,
                        after: None,
                        is_unchanged: true,
                    });
                }
            }
        }
        let new = new.unwrap_or_default();
        Ok(Search::new(new, side.file, sources, self.reading.hasher, self.names))
    }

    pub(super) fn find_new_place(
        &mut self,
        scene: &Scene,
        side: &Side,
        old: &Rc<Snapshot>,
        path: PathId,
        parents: &[CommitId],
    ) -> Result<Option<Before>> {
        let [parent] = parents else {
            return Ok(None);
        };
        // the whole file has another name, or most of it is in another file
        if scene.new.is_none()
            && let Some(place) = self.newer_name(scene, side, old, path, *parent)?
        {
            return Ok(Some(place));
        }
        let mut search = match self.places_after.take() {
            Some(search) => search,
            None => self.search_after(scene, side, old, *parent)?,
        };
        let is_left = |path| path == WHOLE_FILE || scene.new.as_ref().is_some_and(|new| new.has(path));
        let mut gone: Vec<_> = self.names.upwards(path).take_while(|above| !is_left(*above)).collect();
        let around = gone.last().and_then(|outermost| self.names.parent(*outermost));
        gone.extend(around.filter(|around| self.is_emptied(old, scene.new.as_deref(), *around)));
        let mut found = None;
        for above in gone.into_iter().rev() {
            let Some(origin) = search.find(above, above == path, self.names) else {
                continue;
            };
            let there = self.names.transfer(path, above, origin.old_path);
            // most of a part can be in one file and the rest of it in another one, or something else is there now
            let is_value = |version: &Snapshot, path| version.get(path).map(|entry| entry.is_value);
            if is_value(&origin.old, there) == is_value(old, path) {
                found = Some(Before {
                    file: origin.old_file,
                    path: there,
                    shown: origin.numbering.older(there, self.names),
                    numbering: Rc::clone(&origin.numbering),
                    matching: origin.matching,
                });
                break;
            }
        }
        self.places_after = Some(search);
        Ok(found)
    }

    fn is_emptied(&mut self, old: &Snapshot, new: Option<&Snapshot>, part: PathId) -> bool {
        if part == WHOLE_FILE || self.names.is_document(part) {
            return false;
        }
        let names = &self.names;
        *self.emptied.entry(part).or_insert_with(|| {
            let is_gone = |entry: &Entry| new.is_none_or(|new| !new.has(entry.path));
            let values: Vec<_> = old.values(part, names).map(is_gone).collect();
            let gone = values.iter().filter(|is_gone| **is_gone).count();
            gone >= FEWEST_INSIDE_NEW && gone * 2 >= values.len()
        })
    }

    /// Like `search`, with old and new exchanged.
    pub(super) fn search_after(
        &mut self,
        scene: &Scene,
        side: &Side,
        old: &Rc<Snapshot>,
        parent: CommitId,
    ) -> Result<Search<'run>> {
        let own_name = self.repository.name(side.file).to_string();
        let compared = differences(Some(old), scene.new.as_deref());
        let gone = compared.iter().filter(|one| one.new.is_none());
        let texts = &self.telling(gone.filter_map(|one| one.old));
        let mut sources = Vec::new();
        if let Some(new) = &scene.new {
            sources.push(Source {
                file: side.file,
                before: Rc::clone(new),
                after: Some(Rc::clone(old)),
                is_unchanged: false,
            });
        }
        let changed = self.repository.changed_files(parent, scene.commit)?;
        let wanted = changed
            .iter()
            .filter(|changed| changed.name != own_name && may_be_yaml(&changed.name, &own_name));
        for changed in wanted.take(MOST_FILES) {
            sources.extend(self.source(&changed.name, changed.new.as_deref(), changed.old.as_deref(), texts)?);
        }
        Ok(Search::new(
            Rc::clone(old),
            side.file,
            sources,
            self.reading.hasher,
            self.names,
        ))
    }

    /// `before` and `after` are the ids of the contents.
    pub(super) fn source(
        &mut self,
        name: &str,
        before: Option<&str>,
        after: Option<&str>,
        texts: &Texts,
    ) -> Result<Option<Source>> {
        let Some(before) = before else {
            return Ok(None);
        };
        let before = self
            .repository
            .version_with((name, before), texts, self.names, self.reading)?;
        let Some(before) = before.readable() else {
            return Ok(None);
        };
        let after = match after {
            Some(id) => match self
                .repository
                .version_of((name, id), self.names, self.reading)?
                .readable()
            {
                // what is left of a damaged file is not known, so nothing can be said to have gone away
                None => return Ok(None),
                after => after,
            },
            None => None,
        };
        Ok(Some(Source {
            file: self.repository.add_file(name),
            before,
            after,
            is_unchanged: false,
        }))
    }
}

pub(super) fn real_place(origin: &Origin, side: &Side, path: PathId, names: &mut Names) -> PathId {
    let path = origin.numbering.older(path, names);
    if origin.old_file == side.file {
        side.real_place(path, names)
    } else {
        path
    }
}

/// The paths of the strand for each origin. No origin is inside another one.
pub(super) fn paths_by_origin(strand: &Strand, origins: &[Origin], names: &Names) -> Vec<Vec<PathId>> {
    let mut found = vec![Vec::new(); origins.len()];
    let Choice::Only(paths) = &strand.choice else {
        return found;
    };
    let numbers: HashMap<_, _> = origins
        .iter()
        .enumerate()
        .map(|(number, origin)| (origin.path, number))
        .collect();
    for path in paths.keys().filter(|_| !numbers.is_empty()) {
        let number = names.upwards(*path).find_map(|above| numbers.get(&above));
        if let Some(inner) = number.and_then(|number| found.get_mut(*number)) {
            inner.push(*path);
        }
    }
    found
}
