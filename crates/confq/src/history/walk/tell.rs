//! Turns what is different in a commit into events.

use super::event::{Before, Event, Piece, event};
use super::places::{Trace, real_place};
use super::strand::Strand;
use super::{Aim, ChangeKind, Scene, Side, Walk};
use crate::history::names::{Names, PathId};
use crate::history::origin::{Origin, changes_shape, is_silent};
use crate::history::repository::{CommitId, FileId};
use crate::history::snapshot::{Compared, Difference, Entry, Shape, Snapshot, type_name};
use confq_core::Result;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

impl Walk<'_> {
    pub(super) fn tell_changes(
        &mut self,
        scene: &Scene,
        strand: &Strand,
        side: &Side,
        concerning: &[Difference],
        trace: &Trace,
        parents: &[CommitId],
    ) -> Result<()> {
        let Trace { origins, lost } = trace;
        if !concerning.is_empty() {
            self.note_broken(side);
        }
        let empty = Rc::default();
        let new = scene.new.clone().unwrap_or_else(|| Rc::clone(&empty));
        let old = side.version.clone().unwrap_or(empty);
        let mut used: HashSet<usize> = HashSet::new();
        let mut changed: Vec<(PathId, Entry, Rc<Snapshot>, Entry)> = Vec::new();
        let mut added = HashMap::new();
        let mut removed: BTreeMap<FileId, (Rc<Snapshot>, HashMap<PathId, Entry>)> = BTreeMap::new();
        let mut shapes = HashSet::new();
        let numbers = origins.iter().enumerate();
        let places: HashMap<_, _> = numbers
            .map(|(number, origin)| (origin.path, (number, origin)))
            .collect();
        let mut old_places: HashMap<PathId, Vec<&Origin>> = HashMap::new();
        for origin in origins
            .iter()
            .filter(|origin| origin.old_file == side.file && !origin.is_copy)
        {
            old_places.entry(origin.old_path).or_default().push(origin);
        }
        for difference in concerning {
            let path = difference.path;
            let origin = self.names.upwards(path).find_map(|above| places.get(&above).copied());
            match (difference.old, difference.new, origin) {
                (None, Some(entry), Some((number, origin))) => {
                    let old_path = self.names.transfer(path, origin.path, origin.old_path);
                    match origin.old.get(old_path) {
                        Some(before) => {
                            used.insert(number);
                            if !self.is_unchanged(strand, (&origin.old, before), (&new, entry)) {
                                changed.push((path, *before, Rc::clone(&origin.old), *entry));
                            }
                        }
                        None => {
                            added.insert(path, *entry);
                        }
                    }
                }
                (None, Some(entry), None) => {
                    added.insert(path, *entry);
                }
                (Some(before), Some(entry), _) => changed.push((path, *before, Rc::clone(&old), *entry)),
                (Some(before), None, _) => {
                    let went = self.names.upwards(path).filter_map(|above| old_places.get(&above));
                    let went: Vec<_> = went.flatten().copied().collect();
                    let is_moved = went.into_iter().any(|origin| {
                        let path = origin.numbering.newer(path, self.names);
                        let place = self.names.transfer(path, origin.old_path, origin.path);
                        new.has(place)
                    });
                    if !is_moved {
                        let files = removed
                            .entry(side.file)
                            .or_insert_with(|| (Rc::clone(&old), HashMap::new()));
                        files.1.insert(path, *before);
                    }
                }
                (None, None, _) => {}
            }
        }
        // a map around something that only moved is not new or gone as a whole
        for origin in used.iter().filter_map(|number| origins.get(*number)) {
            for above in self.names.upwards(origin.path).skip(1) {
                added.remove(&above);
            }
            if let Some((_, entries)) = removed.get_mut(&side.file).filter(|_| origin.old_file == side.file) {
                for above in self.names.upwards(origin.old_path).skip(1) {
                    entries.remove(&above);
                }
            }
        }
        for (path, before, _, entry) in &changed {
            if changes_shape(Some(before), Some(entry)) {
                shapes.insert(*path);
            }
        }
        let mut todays: HashMap<_, Vec<_>> = HashMap::new();
        let mut shown = HashMap::new();
        for one in lost {
            shown.insert((one.file, one.entry.path), one.shown);
            let files = removed
                .entry(one.file)
                .or_insert_with(|| (Rc::clone(&one.old), HashMap::new()));
            files.1.insert(one.entry.path, one.entry);
            let todays = todays.entry((one.file, one.entry.path)).or_default();
            todays.extend(strand.todays(one.place));
        }
        let is_overview = self.aim == Aim::LastChange;
        for (number, origin) in origins.iter().enumerate().filter(|_| !is_overview) {
            let Some(event) = self.event_of(scene, side, origin) else {
                continue;
            };
            let was_there = used.contains(&number);
            if was_there || !origin.is_copy {
                self.tell_if(was_there, event);
            }
        }
        if strand.is_name_only {
            return Ok(());
        }
        changed.sort_by_key(|(_, _, _, entry)| entry.span.start);
        for (path, before, snapshot, entry) in changed {
            if entry.content.shape == Shape::Comment {
                self.tell_comment(scene, path, path, Some((&before, &snapshot)), Some((&entry, &new)));
                continue;
            }
            let changed = Event {
                old: Some(self.piece(&snapshot, &before)),
                new: Some(self.piece(&new, &entry)),
                list: side.numbering.list_by_place(path, self.names),
                ..event(scene, ChangeKind::Changed, path)
            };
            self.tell_each(strand.todays(path), changed);
        }
        for (path, entry) in tops(&added, &shapes, self.names) {
            if entry.content.shape == Shape::Comment {
                self.tell_comment(scene, path, path, None, Some((&entry, &new)));
                continue;
            }
            let added = Event {
                new: Some(self.piece(&new, &entry)),
                list: side.numbering.list_by_place(path, self.names),
                ..event(scene, ChangeKind::Added, path)
            };
            self.tell_each(strand.todays(path), added);
        }
        for (file, (snapshot, entries)) in removed {
            for (path, entry) in tops(&entries, &shapes, self.names) {
                let real = match shown.get(&(file, path)) {
                    Some(shown) => *shown,
                    None => side.real_place(path, self.names),
                };
                if entry.content.shape == Shape::Comment {
                    self.tell_comment(scene, path, real, Some((&entry, &snapshot)), None);
                    continue;
                }
                let is_own = !is_overview && file == side.file;
                let after = if is_own {
                    self.find_new_place(scene, side, &snapshot, path, parents)?
                } else {
                    None
                };
                let removed = Event {
                    file,
                    old: Some(self.piece(&snapshot, &entry)),
                    after,
                    shown: real,
                    list: side.numbering.list_by_place(path, self.names),
                    ..event(scene, ChangeKind::Removed, path)
                };
                let todays = todays.get(&(file, path)).map_or(strand.todays(path), Vec::as_slice);
                self.tell_each(todays, removed);
            }
        }
        Ok(())
    }

    /// Of an alias everything behind it counts.
    pub(super) fn is_unchanged(&mut self, strand: &Strand, old: (&Snapshot, &Entry), new: (&Snapshot, &Entry)) -> bool {
        let ((old_version, old), (new_version, new)) = (old, new);
        if !strand.is_whole(new.path) {
            return old.is_same(new);
        }
        let is_counted = |entry: &&Entry| entry.content.shape != Shape::Comment;
        let there: Vec<_> = new_version
            .below(new.path, self.names)
            .filter(is_counted)
            .copied()
            .collect();
        let before = old_version.below(old.path, self.names).filter(is_counted).count();
        before == there.len()
            && there.iter().all(|entry| {
                let place = self.names.transfer(entry.path, new.path, old.path);
                old_version.get(place).is_some_and(|old| old.is_same(entry))
            })
    }

    pub(super) fn event_of(&mut self, scene: &Scene, side: &Side, origin: &Origin) -> Option<Event> {
        let is_same_file = origin.old_file == side.file;
        let is_sibling = self.names.parent(origin.path) == self.names.parent(origin.old_path);
        if is_same_file && is_silent(origin.path, origin.old_path, self.names) {
            return None;
        }
        let is_gone = !scene.new.as_ref().is_some_and(|new| new.has(origin.old_path));
        let kind = if origin.is_copy {
            ChangeKind::Copied
        } else if is_same_file && is_sibling && is_gone {
            ChangeKind::Renamed
        } else {
            ChangeKind::Moved
        };
        let new = scene.new.as_ref().and_then(|new| Some((new, new.get(origin.path)?)));
        let old = origin.old.get(origin.old_path);
        Some(Event {
            old: old.map(|old| self.piece(&origin.old, old)),
            new: new.map(|(new, entry)| self.piece(new, entry)),
            before: Some(Before {
                file: origin.old_file,
                path: origin.old_path,
                shown: real_place(origin, side, origin.old_path, self.names),
                numbering: Rc::clone(&origin.numbering),
                matching: origin.matching,
            }),
            ..event(scene, kind, origin.path)
        })
    }

    fn tell_comment(
        &mut self,
        scene: &Scene,
        path: PathId,
        shown: PathId,
        old: Option<(&Entry, &Snapshot)>,
        new: Option<(&Entry, &Snapshot)>,
    ) {
        let [owner, shown] = [path, shown].map(|path| self.names.parent(path).unwrap_or(path));
        self.tell(Event {
            old: old.map(|(entry, snapshot)| self.piece(snapshot, entry)),
            new: new.map(|(entry, snapshot)| self.piece(snapshot, entry)),
            shown,
            ..event(scene, ChangeKind::Comment, owner)
        });
    }

    /// The oldest commit of a shallow copy does not say who set its values.
    pub(super) fn tell_present(&mut self, scene: &Scene, strand: &Strand) {
        let Some(new) = scene.new.clone() else {
            return;
        };
        let compared = strand.concerning(&Compared::new(None, Some(&new)), self.names);
        let there: HashMap<_, _> = compared
            .iter()
            .filter_map(|difference| Some((difference.path, *difference.new?)))
            .filter(|(_, entry)| entry.content.shape != Shape::Comment)
            .collect();
        for (path, entry) in tops(&there, &HashSet::new(), self.names) {
            let present = Event {
                new: Some(self.piece(&new, &entry)),
                ..event(scene, ChangeKind::Present, path)
            };
            self.tell_each(strand.todays(path), present);
        }
    }

    /// In the overview each value of today has an event of its own.
    pub(super) fn tell_each(&mut self, todays: &[PathId], event: Event) {
        if todays.is_empty() {
            self.tell(event);
            return;
        }
        for today in todays {
            self.tell(Event {
                today: Some(*today),
                ..event.clone()
            });
        }
    }

    /// If not, the event stays hidden, in case the value came back later.
    pub(super) fn tell_if(&mut self, was_there: bool, event: Event) {
        if was_there {
            self.tell(event);
        } else {
            let is_hidden = true;
            self.events.push(Event { is_hidden, ..event });
        }
    }

    fn tell(&mut self, event: Event) {
        if self.told.insert(event.key()) {
            self.events.push(event);
        }
    }

    pub(crate) fn piece(&self, snapshot: &Snapshot, entry: &Entry) -> Piece {
        // the list of all values shows an alias as it is written, what is behind it has its own line
        let alias = snapshot.alias_at(entry.path).filter(|_| self.aim == Aim::LastChange);
        let entry = alias.unwrap_or(entry);
        let (line, lines) = snapshot.lines(entry);
        let is_single = matches!(entry.content.shape, Shape::Single | Shape::Comment);
        // no value of a .env file is shown, because it is often a password
        let is_shown = !self.hides_values && !snapshot.hides_values();
        let is_hidden = !is_shown && entry.is_value;
        Piece {
            is_hidden,
            value: (is_single && is_shown).then(|| self.names.text(entry.written).to_string()),
            raw: if is_shown {
                snapshot.raw_value(entry).to_string()
            } else {
                String::new()
            },
            type_name: type_name(snapshot, entry, self.names).to_string(),
            values: if entry.is_value {
                1
            } else {
                snapshot.values(entry.path, self.names).count()
            },
            line,
            lines: if self.has_lines && is_shown {
                lines.to_string()
            } else {
                String::new()
            },
        }
    }
}

/// The outermost places of a set, in the order of the file. What is below belongs to them.
fn tops(entries: &HashMap<PathId, Entry>, shapes: &HashSet<PathId>, names: &Names) -> Vec<(PathId, Entry)> {
    let is_told = |path: PathId| {
        let mut above = names.upwards(path).skip(1);
        // a comment is listed only if the value that it belongs to is not
        above.any(|above| entries.contains_key(&above) || shapes.contains(&above))
    };
    let mut tops: Vec<_> = entries
        .iter()
        .filter(|(path, _)| !is_told(**path))
        .map(|(path, entry)| (*path, *entry))
        .collect();
    tops.sort_by_key(|(path, entry)| (entry.span.start, *path));
    tops
}
