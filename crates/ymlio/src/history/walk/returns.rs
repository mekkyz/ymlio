//! Values that were removed and came back.

use super::{Aim, ChangeKind, Walk};
use crate::history::names::{Names, PathId};
use crate::history::numbering::Numbering;
use crate::history::repository::FileId;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

impl Walk<'_> {
    /// An added value that an older commit removed came back, also if a part around it has a new name since then.
    pub(super) fn mark_returns(&mut self) {
        if self.aim == Aim::LastChange {
            let removed = self.events.iter().filter(|event| event.kind == ChangeKind::Removed);
            let removed: HashSet<_> = removed.filter_map(|event| event.today).collect();
            for event in &mut self.events {
                if event.kind == ChangeKind::Added && event.today.is_some_and(|today| removed.contains(&today)) {
                    event.kind = ChangeKind::CameBack;
                }
            }
            return;
        }
        let mut gone = GonePlaces::new();
        let mut shown: Vec<usize> = Vec::new();
        let numbers: Vec<_> = (0..self.events.len()).collect();
        let commit = |number: usize| self.events.get(number).map(|event| event.commit);
        let groups: Vec<_> = numbers.chunk_by(|one, two| commit(*one) == commit(*two)).collect();
        for group in groups.into_iter().rev() {
            let (mut numberings, mut movers) = (Vec::new(), Vec::new());
            for event in group.iter().filter_map(|number| self.events.get(*number)) {
                numberings.extend(
                    event
                        .numberings
                        .iter()
                        .map(|(_, numbering)| (event.file, Rc::clone(numbering))),
                );
                gone = with_newer_numbers(gone, &event.numberings, self.names);
                let moved = event.before.clone().filter(|before| !before.numbering.is_empty());
                movers.extend(moved.map(|before| (event.file, event.path, before)));
            }
            for number in group {
                let Some(event) = self.events.get(*number) else {
                    continue;
                };
                if event.kind == ChangeKind::Removed {
                    let place = (event.file, event.path);
                    let names = Vec::new();
                    gone.insert(place, Gone { place, names });
                }
            }
            for number in group {
                let renamed = self
                    .events
                    .get(*number)
                    .filter(|event| event.kind != ChangeKind::Copied);
                let Some((event, before)) = renamed.and_then(|event| Some((event, event.before.as_ref()?))) else {
                    continue;
                };
                let was_there =
                    |place: &(FileId, PathId)| place.0 == before.file && self.names.contains(before.path, place.1);
                let moved: Vec<_> = gone.iter().filter(|(place, _)| was_there(place)).collect();
                let moved: Vec<_> = moved
                    .into_iter()
                    .map(|((_, path), gone)| (*path, gone.clone()))
                    .collect();
                for (path, mut value) in moved {
                    let path = before.numbering.newer(path, self.names);
                    let path = self.names.transfer(path, before.path, event.path);
                    value.names.push(*number);
                    gone.entry((event.file, path)).or_insert(value);
                }
            }
            for number in group {
                let Some(event) = self
                    .events
                    .get_mut(*number)
                    .filter(|event| event.kind == ChangeKind::Added)
                else {
                    continue;
                };
                let (file, added) = (event.file, event.path);
                // an entry without a name is known by its contents while it is not there
                let mut places = vec![added];
                for (_, numbering) in numberings.iter().filter(|(other, _)| *other == file) {
                    let older = numbering.older(added, self.names);
                    places.push(numbering.newer(older, self.names));
                }
                for (_, path, before) in movers.iter().filter(|(other, _, _)| *other == file) {
                    if self.names.contains(*path, added) {
                        let older = self.names.transfer(added, *path, before.path);
                        let older = before.numbering.older(older, self.names);
                        let newer = before.numbering.newer(older, self.names);
                        places.push(self.names.transfer(newer, before.path, *path));
                    }
                }
                let above = places.iter().flat_map(|added| self.names.upwards(*added));
                let mut above = above.map(|path| (file, path));
                if let Some((place, value)) = above.find_map(|place| Some((place, gone.get(&place)?))) {
                    event.kind = ChangeKind::CameBack;
                    if value.place != place {
                        shown.extend(&value.names);
                    }
                }
                let is_back = |path| places.iter().any(|added| self.names.contains(*added, path));
                gone.retain(|(other, path), _| *other != file || !is_back(*path));
            }
        }
        for number in shown {
            self.show_hidden(number);
        }
        self.name_lists();
        self.events.retain(|event| !event.is_hidden);
    }

    /// The notes use the names that the lists have today.
    fn name_lists(&mut self) {
        let (mut named, mut movers) = (Vec::new(), Vec::<usize>::new());
        for (number, event) in self.events.iter().enumerate() {
            if let Some(mut list) = event.list {
                let mut file = event.file;
                'newer: for later in movers.iter().rev().filter_map(|number| self.events.get(*number)) {
                    if later.commit == event.commit {
                        continue;
                    }
                    for (_, numbering) in later.numberings.iter().filter(|(other, _)| *other == file) {
                        let newer = numbering.newer(list, self.names);
                        if self.names.is_missing(newer) {
                            break 'newer;
                        }
                        list = newer;
                    }
                    let before = later.before.as_ref().filter(|before| before.file == file);
                    if let Some(before) = before.filter(|before| self.names.contains(before.path, list)) {
                        (file, list) = (later.file, self.names.transfer(list, before.path, later.path));
                    }
                }
                named.push((number, list));
            }
            if event.before.is_some() || !event.numberings.is_empty() {
                movers.push(number);
            }
        }
        for (number, list) in named {
            if let Some(event) = self.events.get_mut(number) {
                event.list = Some(list);
            }
        }
    }
}

fn with_newer_numbers(gone: GonePlaces, numberings: &[(FileId, Rc<Numbering>)], names: &mut Names) -> GonePlaces {
    if numberings.is_empty() {
        return gone;
    }
    let mut found = HashMap::new();
    for ((file, path), value) in gone {
        let mut is_known = false;
        for (_, numbering) in numberings.iter().filter(|(other, _)| *other == file) {
            is_known = true;
            let mut value = value.clone();
            if value.place.0 == file {
                value.place.1 = numbering.newer(value.place.1, names);
            }
            found.entry((file, numbering.newer(path, names))).or_insert(value);
        }
        if !is_known {
            found.insert((file, path), value);
        }
    }
    found
}

type GonePlaces = HashMap<(FileId, PathId), Gone>;

#[derive(Clone, Debug)]
struct Gone {
    /// Where it was last.
    place: (FileId, PathId),
    /// The events since then that gave a part around it another name.
    names: Vec<usize>,
}
