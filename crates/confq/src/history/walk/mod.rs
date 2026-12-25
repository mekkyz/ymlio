//! Goes back through the commits and follows each value. In a merge it goes on with the side that has the same value.

mod elsewhere;
mod event;
mod merge;
mod older_name;
mod places;
mod returns;
mod strand;
mod tell;
mod undone;

pub(super) use event::{Before, Event};
pub use event::{ChangeKind, Piece};
pub(super) use older_name::OlderFile;
pub(super) use undone::LeftOut;

use super::names::{Names, PathId, Step, WHOLE_FILE};
use super::numbering::Numbering;
use super::origin::Search;
use super::repository::{CommitId, FileId, NOT_COMMITTED, Order, Repository, Version};
use super::snapshot::{Compared, Difference, Reading, Snapshot};
use confq_core::Result;
use elsewhere::Assumption;
use event::{EventKey, event};
use older_name::OlderName;
use places::{Trace, paths_by_origin};
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};
use std::rc::Rc;
use strand::{Choice, Strand, add_todays};

const MOST_FILES: usize = 300;

/// A version before the one that is looked at.
#[derive(Clone, Debug)]
struct Side {
    file: FileId,
    /// The newest commit that changed the file there.
    commit: Option<CommitId>,
    /// With the numbers that entries without a name have in the newer version.
    version: Option<Rc<Snapshot>>,
    numbering: Rc<Numbering>,
    older_name: Option<OlderName>,
    /// The real commit before a merge, if it was looked for.
    parent: Option<CommitId>,
    /// Nothing happened to the file on this side.
    is_left_out: bool,
    /// Versions in between that could not be read, with the reason.
    broken: Vec<(CommitId, String)>,
}

impl Side {
    fn new(file: FileId, commit: Option<CommitId>, version: Option<Rc<Snapshot>>) -> Side {
        Side {
            file,
            commit,
            version,
            numbering: Rc::default(),
            older_name: None,
            parent: None,
            is_left_out: false,
            broken: Vec::new(),
        }
    }

    fn real_place(&self, path: PathId, names: &mut Names) -> PathId {
        self.numbering.older(path, names)
    }
}

/// The versions before a commit that can be read, and what was left out on the way.
#[derive(Default)]
struct Back {
    found: Vec<(CommitId, Version)>,
    broken: Vec<(CommitId, String)>,
    missing: Vec<CommitId>,
}

/// The commit that is looked at.
pub(super) struct Scene {
    pub(super) commit: CommitId,
    pub(super) file: FileId,
    pub(super) new: Option<Rc<Snapshot>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Aim {
    Everything,
    LastChange,
}

/// When the walk may end before the oldest commit.
#[derive(Clone, Copy, Default, Debug)]
pub(super) struct End {
    /// Nothing that is older counts.
    pub(super) since: Option<i64>,
    /// A number of commits, in the overview a number of values.
    pub(super) most: Option<usize>,
    /// It does not matter if something new was there before.
    pub(super) only_changes: bool,
}

pub(super) struct Walk<'run> {
    pub(super) repository: &'run mut Repository,
    pub(super) names: &'run mut Names,
    pub(super) reading: Reading<'run>,
    pub(super) aim: Aim,
    pub(super) has_lines: bool,
    /// The file has passwords in it today, so older versions show no value either.
    pub(super) hides_values: bool,
    pub(super) end: End,
    waiting: HashMap<(FileId, CommitId), Vec<Strand>>,
    queue: BinaryHeap<(Order, FileId, CommitId)>,
    versions: HashMap<(FileId, CommitId), Version>,
    pub(super) events: Vec<Event>,
    told: HashSet<EventKey>,
    pub(super) skipped: BTreeMap<(FileId, CommitId), String>,
    pub(super) missing: Vec<(FileId, CommitId)>,
    pub(super) has_open_aliases: bool,
    /// The history is too tangled to be followed to its end.
    pub(super) is_stopped: bool,
    /// The key is the commit before, the version there, and whether files that stayed are read too.
    searches: HashMap<(CommitId, Option<CommitId>, bool), Search<'run>>,
    /// Where two sides of this merge split.
    bases: HashMap<(CommitId, CommitId), Option<Rc<[Side]>>>,
    /// The last answer, with the commits of its sides.
    main_side: Option<(Vec<Option<CommitId>>, usize)>,
    pub(super) left_out: Vec<LeftOut>,
    places_after: Option<Search<'run>>,
    /// Parts that are still there, and whether they lost most of their values in this commit.
    emptied: HashMap<PathId, bool>,
    assumptions: Vec<Assumption>,
    read: HashSet<(FileId, CommitId)>,
    /// The commits whose new numbers are known, each with the file after and before it.
    numbered: HashSet<(CommitId, FileId, FileId)>,
}

impl<'run> Walk<'run> {
    pub(super) fn new(
        repository: &'run mut Repository,
        names: &'run mut Names,
        reading: Reading<'run>,
        aim: Aim,
        has_lines: bool,
    ) -> Walk<'run> {
        Walk {
            repository,
            names,
            reading,
            aim,
            has_lines,
            hides_values: false,
            end: End::default(),
            waiting: HashMap::new(),
            queue: BinaryHeap::new(),
            versions: HashMap::new(),
            events: Vec::new(),
            told: HashSet::new(),
            skipped: BTreeMap::new(),
            missing: Vec::new(),
            has_open_aliases: false,
            is_stopped: false,
            searches: HashMap::new(),
            bases: HashMap::new(),
            main_side: None,
            left_out: Vec::new(),
            places_after: None,
            emptied: HashMap::new(),
            assumptions: Vec::new(),
            read: HashSet::new(),
            numbered: HashSet::new(),
        }
    }

    pub(super) fn version(&mut self, file: FileId, commit: CommitId) -> Result<Version> {
        if let Some(known) = self.versions.get(&(file, commit)) {
            return Ok(known.clone());
        }
        let version = self.repository.version(file, commit, self.names, self.reading)?;
        if let Version::Readable(snapshot) = &version {
            self.has_open_aliases |= snapshot.has_open_aliases;
            self.names.add_variable_keys(&snapshot.variable_keys);
        }
        self.versions.insert((file, commit), version.clone());
        self.read.insert((file, commit));
        Ok(version)
    }

    pub(super) fn forget(&mut self, file: FileId, commit: CommitId) {
        self.versions.remove(&(file, commit));
    }

    pub(super) fn follow(
        &mut self,
        file: FileId,
        commit: CommitId,
        prefix: PathId,
        only: Option<Vec<PathId>>,
        today: Option<&Snapshot>,
    ) {
        let is_alias = |path: &PathId| today.is_some_and(|today| today.alias_at(*path).is_some());
        let wholes = only.iter().flatten().copied().filter(is_alias).collect();
        let choice = match only {
            Some(paths) => Choice::Only(paths.into_iter().map(|path| (path, vec![path])).collect()),
            None => Choice::AllBut(HashSet::new()),
        };
        let strand = Strand {
            choice,
            wholes,
            ..Strand::all_below(prefix)
        };
        self.send(file, Some(commit), strand);
    }

    pub(super) fn run(&mut self) -> Result<()> {
        // only a history that was made for it comes back to the same commits so often
        const MOST_VISITS: usize = 200;
        let mut visits: HashMap<(FileId, CommitId), usize> = HashMap::new();
        while let Some((order, file, commit)) = self.queue.pop() {
            // everything is read again, so nothing of this counts
            if self.names.is_outdated {
                return Ok(());
            }
            if self.is_answered(commit, order) {
                break;
            }
            let Some(strands) = self.waiting.remove(&(file, commit)) else {
                continue;
            };
            let count = visits.entry((file, commit)).or_default();
            *count += 1;
            if *count > MOST_VISITS {
                self.is_stopped = true;
                continue;
            }
            self.visit(file, commit, strands)?;
        }
        self.check_assumptions();
        self.mark_returns();
        self.read_older_lists()
    }

    /// True if no older commit can change the answer.
    fn is_answered(&self, next: CommitId, order: Order) -> bool {
        let End {
            since,
            most,
            only_changes,
        } = self.end;
        let is_late = |event: &Event| {
            let time = || {
                self.repository
                    .commit(event.seen_in, event.commit)
                    .map(|commit| commit.time)
            };
            since.is_none_or(|since| event.commit == NOT_COMMITTED || time().is_none_or(|time| time >= since))
        };
        let is_too_old = since.is_some_and(|since| order.is_before(since) && !self.repository.has_wrong_clock(since));
        let shown = self.events.iter().filter(|event| !event.is_hidden && is_late(event));
        let is_enough = || {
            let last = self
                .events
                .iter()
                .rev()
                .find(|event| !event.is_hidden && event.commit != next);
            let last = last.and_then(|event| self.repository.commit(event.seen_in, event.commit));
            let Some(most) = most.filter(|_| last.is_some_and(|last| order.is_before(last.time))) else {
                return false;
            };
            if self.aim == Aim::LastChange {
                return shown.clone().filter(|event| event.kind != ChangeKind::Removed).count() >= most;
            }
            shown.clone().map(|event| event.commit).collect::<HashSet<_>>().len() >= most
        };
        // an older commit can say that something new was there before, or explain a name
        let is_open = || !self.assumptions.is_empty() || shown.clone().any(|event| event.kind == ChangeKind::Added);
        (is_too_old || is_enough()) && (only_changes || !is_open())
    }

    /// Versions that were not read yet can show that numbered entries have names.
    fn read_older_lists(&mut self) -> Result<()> {
        let changed = self.events.iter().filter(|event| event.kind == ChangeKind::Changed);
        let is_open = |path: PathId| {
            let is_number = matches!(self.names.last_step(path), Some(Step::Number(_)));
            is_number && self.names.has_numbered_key(path)
        };
        let files: HashSet<_> = changed
            .filter(|event| is_open(event.path))
            .map(|event| event.file)
            .collect();
        for file in files {
            for commit in self.repository.known_commits(file) {
                if !self.read.contains(&(file, commit)) && self.repository.has_equals_sign(file, commit)? {
                    self.version(file, commit)?;
                    self.forget(file, commit);
                }
            }
        }
        Ok(())
    }

    fn send(&mut self, file: FileId, commit: Option<CommitId>, strand: Strand) {
        let Some(commit) = commit.filter(|_| !strand.is_empty()) else {
            return;
        };
        let place = (file, commit);
        let Some(strands) = self.waiting.get_mut(&place) else {
            self.waiting.insert(place, vec![strand]);
            self.queue.push((self.repository.order(file, commit), file, commit));
            return;
        };
        let mut rest = Some(strand);
        for other in strands.iter_mut() {
            rest = match rest {
                Some(strand) => other.join(strand, self.names),
                None => break,
            };
        }
        strands.extend(rest);
    }

    fn send_back(&mut self, side: &Side, strand: Strand) {
        if !strand.is_empty() && !strand.is_name_only {
            self.note_broken(side);
        }
        let strand = strand.with_older_numbers(&side.numbering, self.names);
        self.send(side.file, side.commit, strand);
    }

    fn note_broken(&mut self, side: &Side) {
        let broken = side.broken.iter().cloned();
        self.skipped
            .extend(broken.map(|(commit, reason)| ((side.file, commit), reason)));
    }

    fn with_numbers(&mut self, scene: &Scene, side: Side) -> Side {
        let (Some(new), Some(old)) = (&scene.new, &side.version) else {
            return side;
        };
        let numbering = Numbering::of_versions(new, old, self.reading.hasher, self.names);
        let version = if numbering.is_empty() {
            Rc::clone(old)
        } else {
            Rc::new(old.with_numbers(&numbering, self.names))
        };
        Side {
            version: Some(version),
            numbering: Rc::new(numbering),
            ..side
        }
    }

    /// Once for all strands.
    fn note_numbers(&mut self, scene: &Scene, sides: &[Side]) {
        let is_new = |side: &&Side| !self.numbered.contains(&(scene.commit, scene.file, side.file));
        let sides: Vec<_> = sides.iter().filter(is_new).collect();
        self.numbered
            .extend(sides.iter().map(|side| (scene.commit, scene.file, side.file)));
        if self.aim == Aim::Everything && sides.iter().any(|side| !side.numbering.is_empty()) {
            let numberings = sides.iter().map(|side| (side.file, Rc::clone(&side.numbering)));
            self.events.push(Event {
                numberings: numberings.collect(),
                is_hidden: true,
                ..event(scene, ChangeKind::Renamed, WHOLE_FILE)
            });
        }
    }

    /// Versions that cannot be read are skipped, and the ones before them count.
    pub(super) fn readable(&mut self, file: FileId, start: Vec<CommitId>) -> Result<(Vec<(CommitId, Version)>, bool)> {
        let back = self.read_back(file, start)?;
        let is_cut = !back.missing.is_empty();
        let broken = back.broken.into_iter();
        self.skipped
            .extend(broken.map(|(commit, reason)| ((file, commit), reason)));
        self.missing
            .extend(back.missing.into_iter().map(|commit| (file, commit)));
        Ok((back.found, is_cut))
    }

    fn read_back(&mut self, file: FileId, start: Vec<CommitId>) -> Result<Back> {
        let mut back = Back::default();
        let mut seen = HashSet::new();
        let mut open = start;
        open.reverse();
        while let Some(commit) = open.pop() {
            if !seen.insert(commit) {
                continue;
            }
            match self.version(file, commit)? {
                Version::Unreadable(reason) => {
                    back.broken.push((commit, reason));
                    open.extend(self.repository.parents(file, commit).iter().rev());
                }
                Version::Missing => back.missing.push(commit),
                version => back.found.push((commit, version)),
            }
        }
        Ok(back)
    }

    /// Follows a value that a merge left out, although its first parent had it.
    pub(super) fn follow_left_out(&mut self, file: FileId, merge: CommitId, prefix: PathId) -> Result<()> {
        let scene = Scene {
            commit: merge,
            file,
            new: self.version(file, merge)?.readable(),
        };
        let Some(parent) = self.repository.raw_commit(merge)?.parents.first().copied() else {
            return Ok(());
        };
        let start = self.repository.newest(file, parent)?.into_iter().collect();
        let (versions, _) = self.readable(file, start)?;
        let mut sides = versions
            .into_iter()
            .filter_map(|(commit, version)| Some(Side::new(file, Some(commit), Some(version.readable()?))));
        let side = match sides.next() {
            Some(side) => side,
            None => match self.older_name(&scene, parent)? {
                Some(side) => side,
                None => return Ok(()),
            },
        };
        let side = self.with_numbers(&scene, side);
        self.note_numbers(&scene, std::slice::from_ref(&side));
        let prefix = side.numbering.newer(prefix, self.names);
        self.repository.add_commit_text(merge)?;
        self.follow_one_side(&scene, Strand::all_below(prefix), &side, &[parent])
    }

    fn visit(&mut self, file: FileId, commit: CommitId, strands: Vec<Strand>) -> Result<()> {
        const MOST_VERSIONS: usize = 64;
        let new = self.version(file, commit)?.readable();
        let parents = self.repository.parents(file, commit).to_vec();
        let mut sides: Vec<Side> = Vec::new();
        let mut is_cut = false;
        for parent in parents {
            let back = self.read_back(file, vec![parent])?;
            is_cut |= !back.missing.is_empty();
            self.missing
                .extend(back.missing.into_iter().map(|commit| (file, commit)));
            if back.found.is_empty() {
                let broken = back.broken.iter().cloned();
                self.skipped
                    .extend(broken.map(|(commit, reason)| ((file, commit), reason)));
            }
            for (commit, version) in back.found {
                let version = match version {
                    Version::Readable(snapshot) => Some(snapshot),
                    _ => None,
                };
                if sides.iter().all(|side| side.commit != Some(commit)) {
                    sides.push(Side {
                        broken: back.broken.clone(),
                        ..Side::new(file, Some(commit), version)
                    });
                }
            }
        }
        self.versions.remove(&(file, commit));
        if self.versions.len() > MOST_VERSIONS {
            let waiting = &self.waiting;
            let commits = sides.iter().filter_map(|side| side.commit);
            let near: HashSet<_> = commits.map(|commit| (file, commit)).collect();
            self.versions
                .retain(|place, _| waiting.contains_key(place) || near.contains(place));
        }
        let scene = Scene { commit, file, new };
        let sides: Vec<_> = sides.into_iter().map(|side| self.with_numbers(&scene, side)).collect();
        self.note_numbers(&scene, &sides);
        let compared: Vec<_> = sides
            .iter()
            .map(|side| Compared::new(side.version.as_deref(), scene.new.as_deref()))
            .collect();
        self.searches.clear();
        self.bases.clear();
        self.main_side = None;
        self.places_after = None;
        self.emptied.clear();
        for strand in strands {
            let (side, compared) = match (sides.as_slice(), compared.as_slice()) {
                ([side], [compared]) => (side, compared),
                ([], _) if !is_cut => {
                    self.explain(&scene, strand, Vec::new())?;
                    continue;
                }
                ([], _) if strand.is_name_only => continue,
                ([], _) => {
                    self.tell_present(&scene, &strand);
                    continue;
                }
                _ => {
                    self.follow_merge(&scene, strand, &sides, is_cut)?;
                    continue;
                }
            };
            let parts = strand.parts_around_lost(scene.new.as_deref(), &compared.differences, self.names);
            if self.concerning(&strand, compared).is_empty() && parts.is_empty() {
                self.send_back(side, strand);
            } else if is_cut && !strand.is_name_only {
                self.tell_present(&scene, &strand);
            } else {
                self.explain(&scene, strand, sides.clone())?;
            }
        }
        Ok(())
    }

    fn concerning(&self, strand: &Strand, compared: &Compared) -> HashSet<PathId> {
        let concerning = strand.concerning(compared, self.names).into_iter();
        concerning.map(|difference| difference.path).collect()
    }

    /// The strand is different from every version before.
    fn explain(&mut self, scene: &Scene, strand: Strand, sides: Vec<Side>) -> Result<()> {
        let parents = self.repository.raw_commit(scene.commit)?.parents;
        if parents.is_empty() && sides.is_empty() && self.repository.has_end_at(scene.commit) {
            self.tell_present(scene, &strand);
            return Ok(());
        }
        // the file may have had another name before
        let is_new = sides.iter().all(|side| side.version.is_none());
        let sides = if parents.len() > 1 || is_new {
            self.all_sides(scene, sides, &parents)?
        } else {
            sides
        };
        match sides.as_slice() {
            [] | [_] if parents.len() > 1 => self.follow_merge_of_one(scene, strand, sides.first(), &parents),
            [] => {
                let side = Side::new(scene.file, None, None);
                self.follow_to(scene, strand, &side, &parents)
            }
            [side] => self.follow_one_side(scene, strand, side, &parents),
            sides => self.follow_sides(scene, strand, sides, &parents),
        }
    }

    fn follow_one_side(&mut self, scene: &Scene, strand: Strand, side: &Side, parents: &[CommitId]) -> Result<()> {
        let renamed = self.new_file_name(scene, &strand, side);
        // if an older version has the new name already, its commit comes after this one
        let (now, later) = match renamed {
            Some(renamed) if renamed.1.commit == scene.commit => (Some(renamed), None),
            renamed => (None, renamed),
        };
        if let Some((was_there, event)) = now {
            self.tell_if(was_there, event);
        }
        self.follow_to(scene, strand, side, parents)?;
        if let Some((was_there, event)) = later {
            self.tell_if(was_there, event);
        }
        Ok(())
    }

    /// One version before this one: every difference is a change of this commit.
    fn follow_to(&mut self, scene: &Scene, strand: Strand, side: &Side, parents: &[CommitId]) -> Result<()> {
        let old = side.version.clone();
        let compared = Compared::new(old.as_deref(), scene.new.as_deref());
        let concerning = strand.concerning(&compared, self.names);
        let compared = &compared.differences;
        let added = concerning.iter().filter(|difference| difference.old.is_none());
        let mut added: Vec<_> = added.map(|difference| difference.path).collect();
        added.extend(strand.parts_around_lost(scene.new.as_deref(), compared, self.names));
        let mut origins = Vec::new();
        let mut parents = parents;
        for parent in parents {
            let new = compared
                .iter()
                .filter(|one| one.old.is_none())
                .filter_map(|one| one.new);
            let texts = self.telling(new);
            origins = self.find_origins(scene, side, *parent, &added, &texts)?;
            if !origins.is_empty() {
                // the old places may be on no other side
                parents = std::slice::from_ref(parent);
                break;
            }
        }
        let lost = self.lost_on_the_way(scene, &strand, side, &origins);
        let trace = Trace { origins, lost };
        self.tell_changes(scene, &strand, side, &concerning, &trace, parents)?;
        self.pass_on(scene, strand, side, &concerning, trace, parents)
    }

    fn pass_on(
        &mut self,
        scene: &Scene,
        mut strand: Strand,
        side: &Side,
        concerning: &[Difference],
        trace: Trace,
        parents: &[CommitId],
    ) -> Result<()> {
        let Trace { origins, lost } = trace;
        if self.aim == Aim::LastChange {
            strand = self.without_told(scene, strand);
            let gone = concerning.iter().filter(|one| one.new.is_none()).map(|one| one.path);
            let gone: HashSet<_> = gone.chain(lost.iter().map(|one| one.place)).collect();
            strand = strand.without(&gone);
        }
        if let Choice::Only(_) = &strand.choice {
            for added in concerning.iter().filter(|one| one.old.is_none()) {
                strand.around_lost.extend(self.names.upwards(added.path).skip(1));
            }
        }
        let inner = paths_by_origin(&strand, &origins, self.names);
        for (origin, inner) in origins.into_iter().zip(inner) {
            let mut commit = None;
            for parent in parents.iter().filter(|_| origin.old_file != side.file) {
                commit = commit.or(self.before(origin.old_file, scene.commit, *parent)?);
            }
            let is_there = |path: PathId| scene.new.as_ref().is_some_and(|new| new.has(path));
            let is_around = self.names.contains(origin.path, strand.prefix);
            // a value that is not in a copy has nothing to do with the one in the source
            if origin.is_copy && is_around && matches!(strand.choice, Choice::AllBut(_)) && !is_there(strand.prefix) {
                continue;
            }
            let is_covered = origin.old_file == side.file && self.names.contains(strand.prefix, origin.old_path);
            let moved = match &mut strand.choice {
                Choice::AllBut(except) => {
                    let inner: Vec<_> = except
                        .iter()
                        .copied()
                        .filter(|path| self.names.contains(origin.path, *path))
                        .collect();
                    let mut moved_except = HashSet::new();
                    for path in inner {
                        moved_except.insert(self.names.transfer(path, origin.path, origin.old_path));
                    }
                    if is_covered && !is_around {
                        except.extend(moved_except);
                        continue;
                    }
                    // what stays at the old place has nothing to do with the new one
                    if origin.stays(origin.old_path, self.names) {
                        let old: Vec<_> = origin.old.below(origin.old_path, self.names).copied().collect();
                        moved_except.extend(old.into_iter().map(|entry| entry.path).filter(|path| {
                            let place = self.names.transfer(*path, origin.old_path, origin.path);
                            !is_there(place) && origin.stays(*path, self.names)
                        }));
                    }
                    let prefix = if is_around {
                        self.names.transfer(strand.prefix, origin.path, origin.old_path)
                    } else {
                        origin.old_path
                    };
                    Strand {
                        prefix,
                        choice: Choice::AllBut(moved_except),
                        ..strand.clone_empty()
                    }
                }
                Choice::Only(paths) => {
                    let mut moved = HashMap::new();
                    let (mut around_lost, mut wholes) = (HashSet::new(), HashSet::new());
                    for path in inner.into_iter().filter(|path| !origin.is_copy || is_there(*path)) {
                        let todays = paths.remove(&path).unwrap_or_default();
                        let old_path = self.names.transfer(path, origin.path, origin.old_path);
                        if !origin.old.has(old_path) {
                            around_lost.extend(self.names.upwards(old_path).skip(1));
                        }
                        if strand.wholes.contains(&path) {
                            wholes.insert(old_path);
                        }
                        add_todays(&mut moved, old_path, todays);
                    }
                    let prefix = if origin.old_file == side.file {
                        strand.prefix
                    } else {
                        WHOLE_FILE
                    };
                    Strand {
                        prefix,
                        choice: Choice::Only(moved),
                        around_lost,
                        wholes,
                        is_name_only: strand.is_name_only,
                    }
                }
            };
            let moved = moved.with_older_numbers(&origin.numbering, self.names);
            if origin.old_file == side.file {
                self.send_back(side, moved);
            } else {
                self.send(origin.old_file, commit, moved);
            }
            if is_around && matches!(strand.choice, Choice::AllBut(_)) {
                return Ok(());
            }
        }
        self.send_back(side, strand);
        Ok(())
    }
}
