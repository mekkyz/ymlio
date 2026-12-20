//! Goes back through the commits and follows each value to the commits that changed it.
//!
//! Git gives the commits that changed the file. At each of them the version is compared with the ones before. A value that
//! a merge has from one side is followed on that side only, so a merge that only took over a change is never listed.

use super::names::{Names, PathId, Step, WHOLE_FILE};
use super::origin::{Match, Origin, Search, Source, changes_shape, compare_files, is_silent, may_be_yaml};
use super::repository::{CommitId, FileId, NOT_COMMITTED, Order, Repository, Texts, Version};
use super::snapshot::{Difference, Entry, Reading, Shape, Snapshot, differences, type_name};
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};
use std::rc::Rc;
use ymlio_core::Result;

/// So many files of a commit are looked at, the nearest ones first.
const MOST_FILES: usize = 300;

/// What a commit did to a value.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ChangeKind {
    /// It is new.
    Added,
    /// It has another value.
    Changed,
    /// It is gone.
    Removed,
    /// It is new, but it was there before and was removed in between.
    CameBack,
    /// A key above it or the file has another name. This is a guess.
    Renamed,
    /// It was at another place of this or of another file. This is a guess.
    Moved,
    /// It was taken over from a file that stayed as it is. This is a guess.
    Copied,
    /// It was already there in the oldest commit that this copy of the repository has.
    Present,
    /// Only a comment at it is different.
    Comment,
}

impl ChangeKind {
    /// The word for people.
    pub fn word(self) -> &'static str {
        match self {
            ChangeKind::Added => "added",
            ChangeKind::Changed => "changed",
            ChangeKind::Removed => "removed",
            ChangeKind::CameBack => "came back",
            ChangeKind::Renamed => "renamed",
            ChangeKind::Moved => "moved",
            ChangeKind::Copied => "copied",
            ChangeKind::Present => "present",
            ChangeKind::Comment => "comment",
        }
    }
}

/// What stood at a place.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Piece {
    /// The value as programs read it, `None` for a map or a list.
    pub value: Option<String>,
    /// The value as it is written in the file, without its key.
    pub raw: String,
    /// The type in short, such as `str`, `int`, `map` or `seq`.
    pub type_name: String,
    /// How many single values are there.
    pub values: usize,
    /// The first line, counted from 1.
    pub line: usize,
    /// All lines, only if they were asked for.
    pub lines: String,
}

/// Where the value was before.
#[derive(Clone, Copy, Debug)]
pub(super) struct Before {
    pub(super) file: FileId,
    pub(super) path: PathId,
    pub(super) matching: Match,
}

/// One change of one value or of a part of the file.
#[derive(Clone, Debug)]
pub(super) struct Event {
    pub(super) commit: CommitId,
    /// The file through which the commit was found.
    pub(super) seen_in: FileId,
    /// The file of the path. A value that was lost on its way has the older one.
    pub(super) file: FileId,
    pub(super) kind: ChangeKind,
    pub(super) path: PathId,
    /// The path of today, only in the overview.
    pub(super) today: Option<PathId>,
    pub(super) old: Option<Piece>,
    pub(super) new: Option<Piece>,
    pub(super) before: Option<Before>,
    /// Where a removed part went in the same commit.
    pub(super) after: Option<Before>,
}

/// The values that are followed below a place.
#[derive(Clone, Debug)]
enum Choice {
    /// Everything, also what is gone today.
    AllBut(HashSet<PathId>),
    /// Only these, each with its path of today.
    Only(HashMap<PathId, PathId>),
}

/// Something that is followed back through one file.
#[derive(Clone, Debug)]
struct Strand {
    prefix: PathId,
    choice: Choice,
    /// Only new names are wanted, because the value itself came from another side of a merge.
    is_name_only: bool,
}

impl Strand {
    fn concerns(&self, difference: &Difference, names: &Names) -> bool {
        let path = difference.path;
        let is_chosen = match &self.choice {
            Choice::AllBut(except) => names.contains(self.prefix, path) && !except.contains(&path),
            Choice::Only(paths) => paths.contains_key(&path),
        };
        if !is_chosen || self.is_name_only && difference.old.is_some() && difference.new.is_some() {
            return false;
        }
        // the place where an aliased value is written tells the same change already
        let is_told = |origin: Option<PathId>| origin.is_some_and(|origin| names.contains(self.prefix, origin));
        match (difference.old, difference.new) {
            (Some(old), Some(new)) => !(old.origin == new.origin && is_told(old.origin)),
            (Some(entry), None) | (None, Some(entry)) => !(entry.is_merged && is_told(entry.origin)),
            (None, None) => false,
        }
    }

    /// The same strand without some of its values.
    fn without(mut self, paths: &HashSet<PathId>) -> Strand {
        match &mut self.choice {
            Choice::AllBut(except) => except.extend(paths),
            Choice::Only(chosen) => chosen.retain(|path, _| !paths.contains(path)),
        }
        self
    }

    /// Only these values of the strand.
    fn only(&self, paths: impl Iterator<Item = PathId>) -> Strand {
        let chosen = paths.map(|path| (path, self.today(path).unwrap_or(path)));
        Strand {
            choice: Choice::Only(chosen.collect()),
            ..self.clone_empty()
        }
    }

    fn clone_empty(&self) -> Strand {
        Strand {
            prefix: self.prefix,
            choice: Choice::Only(HashMap::new()),
            is_name_only: self.is_name_only,
        }
    }

    fn today(&self, path: PathId) -> Option<PathId> {
        match &self.choice {
            Choice::AllBut(_) => None,
            Choice::Only(paths) => paths.get(&path).copied(),
        }
    }

    fn is_empty(&self) -> bool {
        matches!(&self.choice, Choice::Only(paths) if paths.is_empty())
    }

    /// Puts two strands together, if they follow the same thing. Otherwise the other one comes back.
    fn join(&mut self, other: Strand, names: &Names) -> Option<Strand> {
        if self.prefix != other.prefix || self.is_name_only != other.is_name_only {
            return Some(other);
        }
        match (&mut self.choice, other.choice) {
            (Choice::AllBut(one), Choice::AllBut(two)) => one.retain(|path| two.contains(path)),
            (Choice::Only(one), Choice::Only(two)) => one.extend(two),
            (Choice::AllBut(except), Choice::Only(mut paths)) => {
                paths.retain(|path, _| !except.remove(path) && !names.contains(other.prefix, *path));
                let rest = Strand {
                    choice: Choice::Only(paths),
                    ..other
                };
                return (!rest.is_empty()).then_some(rest);
            }
            (Choice::Only(_), choice @ Choice::AllBut(_)) => {
                let only = std::mem::replace(&mut self.choice, choice);
                return self.join(Strand { choice: only, ..other }, names);
            }
        }
        None
    }
}

/// A version before the one that is looked at.
#[derive(Clone, Debug)]
struct Side {
    file: FileId,
    /// The newest commit that changed the file there.
    commit: Option<CommitId>,
    version: Option<Rc<Snapshot>>,
    /// The file had another name on this side, and so many values are the same.
    older_name: Option<Match>,
}

/// A merge has the value of one side under the name of another one. Somebody must have renamed it there.
#[derive(Clone, Debug)]
struct Assumption {
    /// Where the change belongs in the list, if nobody did.
    position: usize,
    event: Event,
    new: (FileId, PathId),
    old: (FileId, PathId),
}

/// The commit that is looked at.
struct Scene {
    commit: CommitId,
    file: FileId,
    new: Option<Rc<Snapshot>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Aim {
    /// Every change of what is followed.
    Everything,
    /// Only the last real change of each value.
    LastChange,
}

/// The walk with everything it has found so far.
pub(super) struct Walk<'run> {
    pub(super) repository: &'run mut Repository,
    pub(super) names: &'run mut Names,
    pub(super) reading: Reading<'run>,
    pub(super) aim: Aim,
    pub(super) has_lines: bool,
    waiting: HashMap<(FileId, CommitId), Vec<Strand>>,
    queue: BinaryHeap<(Order, FileId, CommitId)>,
    versions: HashMap<(FileId, CommitId), Version>,
    pub(super) events: Vec<Event>,
    told: HashSet<(CommitId, FileId, PathId, ChangeKind)>,
    /// Versions that could not be read, with the reason.
    pub(super) skipped: BTreeMap<(FileId, CommitId), String>,
    /// Where the content of older versions is missing.
    pub(super) missing: Vec<(FileId, CommitId)>,
    pub(super) has_open_aliases: bool,
    /// The history is too tangled to be followed to its end.
    pub(super) is_stopped: bool,
    searches: HashMap<CommitId, Search>,
    places_after: Option<Search>,
    assumptions: Vec<Assumption>,
    read: HashSet<(FileId, CommitId)>,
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
            places_after: None,
            assumptions: Vec::new(),
            read: HashSet::new(),
        }
    }

    /// The version at a commit that changed the file.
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

    /// A version that is not needed soon.
    pub(super) fn forget(&mut self, file: FileId, commit: CommitId) {
        self.versions.remove(&(file, commit));
    }

    /// Follows everything at a place and below it, or only some values with their path of today.
    pub(super) fn follow(&mut self, file: FileId, commit: CommitId, prefix: PathId, only: Option<Vec<PathId>>) {
        let choice = match only {
            Some(paths) => Choice::Only(paths.into_iter().map(|path| (path, path)).collect()),
            None => Choice::AllBut(HashSet::new()),
        };
        let strand = Strand {
            prefix,
            choice,
            is_name_only: false,
        };
        self.send(file, Some(commit), strand);
    }

    pub(super) fn run(&mut self) -> Result<()> {
        // only a history that was made to be tangled comes back to the same commits so often
        const MOST_VISITS: usize = 200;
        let mut visits: HashMap<(FileId, CommitId), usize> = HashMap::new();
        while let Some((_, file, commit)) = self.queue.pop() {
            // the versions have to be read again, so nothing of this counts
            if self.names.is_outdated {
                return Ok(());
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

    /// An entry that is known by its number looks changed if another one comes before it. Whether such entries have names
    /// can be seen in versions that the walk did not need.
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

    /// The readable versions before a commit. Others are skipped, and the ones before them count.
    pub(super) fn readable(&mut self, file: FileId, start: Vec<CommitId>) -> Result<(Vec<(CommitId, Version)>, bool)> {
        let mut found = Vec::new();
        let mut is_cut = false;
        let mut seen = HashSet::new();
        let mut open = start;
        open.reverse();
        while let Some(commit) = open.pop() {
            if !seen.insert(commit) {
                continue;
            }
            match self.version(file, commit)? {
                Version::Unreadable(reason) => {
                    self.skipped.insert((file, commit), reason);
                    open.extend(self.repository.parents(file, commit).iter().rev());
                }
                Version::Missing => {
                    is_cut = true;
                    self.missing.push((file, commit));
                }
                version => found.push((commit, version)),
            }
        }
        Ok((found, is_cut))
    }

    /// The versions before a commit, also under an older name of the file.
    pub(super) fn before_everywhere(&mut self, file: FileId, commit: CommitId) -> Result<Vec<(FileId, CommitId)>> {
        let parents = self.repository.parents(file, commit).to_vec();
        let mut found: Vec<_> = parents.into_iter().map(|parent| (file, parent)).collect();
        if let Version::Readable(snapshot) = self.version(file, commit)? {
            let new = Some(snapshot);
            let scene = Scene { commit, file, new };
            for parent in self.repository.raw_commit(commit)?.parents {
                if !matches!(self.version(file, parent)?, Version::Absent) {
                    continue;
                }
                if let Some((side, _)) = self.older_name(&scene, parent)? {
                    found.extend(side.commit.map(|commit| (side.file, commit)));
                }
            }
        }
        Ok(found)
    }

    fn visit(&mut self, file: FileId, commit: CommitId, strands: Vec<Strand>) -> Result<()> {
        const MOST_VERSIONS: usize = 64;
        let new = match self.version(file, commit)? {
            Version::Readable(snapshot) => Some(snapshot),
            _ => None,
        };
        let parents = self.repository.parents(file, commit).to_vec();
        let (versions, is_cut) = self.readable(file, parents)?;
        self.versions.remove(&(file, commit));
        if self.versions.len() > MOST_VERSIONS {
            let waiting = &self.waiting;
            let near: HashSet<_> = versions.iter().map(|(commit, _)| (file, *commit)).collect();
            self.versions
                .retain(|place, _| waiting.contains_key(place) || near.contains(place));
        }
        let sides: Vec<Side> = versions
            .into_iter()
            .map(|(commit, version)| Side {
                file,
                commit: Some(commit),
                version: match version {
                    Version::Readable(snapshot) => Some(snapshot),
                    _ => None,
                },
                older_name: None,
            })
            .collect();
        let scene = Scene { commit, file, new };
        let compared: Vec<_> = sides
            .iter()
            .map(|side| differences(side.version.as_deref(), scene.new.as_deref()))
            .collect();
        self.searches.clear();
        self.places_after = None;
        for strand in strands {
            let concerning: Vec<HashSet<PathId>> = compared
                .iter()
                .map(|differences| self.concerning(&strand, differences))
                .collect();
            if let Some(side) = concerning
                .iter()
                .position(HashSet::is_empty)
                .and_then(|same| sides.get(same))
            {
                self.send(side.file, side.commit, strand);
                continue;
            }
            if is_cut && !strand.is_name_only {
                self.tell_present(&scene, &strand);
                continue;
            }
            self.explain(&scene, strand, sides.clone())?;
        }
        Ok(())
    }

    fn concerning(&self, strand: &Strand, differences: &[Difference]) -> HashSet<PathId> {
        let concerned = differences
            .iter()
            .filter(|difference| strand.concerns(difference, self.names));
        concerned.map(|difference| difference.path).collect()
    }

    /// The strand is different from all versions before: the commit changed it, or it is a merge.
    fn explain(&mut self, scene: &Scene, strand: Strand, mut sides: Vec<Side>) -> Result<()> {
        let parents = self.repository.raw_commit(scene.commit)?.parents;
        if parents.is_empty() && sides.is_empty() && self.repository.has_end_at(scene.commit) {
            self.tell_present(scene, &strand);
            return Ok(());
        }
        // git names no side on which the file never was, but it may have had another name there
        if parents.len() > 1 || sides.iter().all(|side| side.version.is_none()) {
            let mut renamed = Vec::new();
            for parent in &parents {
                if !matches!(self.version(scene.file, *parent)?, Version::Absent) {
                    continue;
                }
                if let Some((side, matching)) = self.older_name(scene, *parent)? {
                    renamed.push((side, matching));
                }
            }
            if !renamed.is_empty() {
                sides.retain(|side| side.version.is_some());
            }
            if let ([], [(side, matching)]) = (sides.as_slice(), renamed.as_slice()) {
                let (side, matching) = (side.clone(), *matching);
                self.tell_new_file_name(scene, &strand, &side, matching);
                return self.follow_to(scene, strand, &side, &parents);
            }
            sides.extend(renamed.into_iter().map(|(side, _)| side));
        }
        match sides.as_slice() {
            [] => {
                let side = Side {
                    file: scene.file,
                    commit: None,
                    version: None,
                    older_name: None,
                };
                self.follow_to(scene, strand, &side, &parents)
            }
            [side] => {
                let side = side.clone();
                self.follow_to(scene, strand, &side, &parents)
            }
            _ => self.follow_merge(scene, strand, &sides, &parents),
        }
    }

    /// The file under an older name in a commit before, if this commit renamed it.
    fn older_name(&mut self, scene: &Scene, parent: CommitId) -> Result<Option<(Side, Match)>> {
        let Some(new) = scene.new.clone() else {
            return Ok(None);
        };
        let name = self.repository.name(scene.file).to_string();
        let changed = self.repository.changed_files(parent, scene.commit)?;
        let mut best: Option<(FileId, Rc<Snapshot>, Match)> = None;
        for file in changed.iter() {
            let (Some(id), None, true) = (&file.old, &file.new, may_be_yaml(&file.name, &name)) else {
                continue;
            };
            let Version::Readable(old) = self.repository.version_of(id, self.names, self.reading)? else {
                continue;
            };
            let Some(matching) = compare_files(&new, &old, self.names) else {
                continue;
            };
            // the file that brings the most values along, also if a smaller one is more alike
            let score = |matching: &Match| (matching.same, std::cmp::Reverse(matching.of));
            if best.as_ref().is_none_or(|(_, _, best)| score(&matching) > score(best)) {
                best = Some((self.repository.add_file(&file.name), old, matching));
            }
        }
        let Some((file, old, matching)) = best else {
            return Ok(None);
        };
        let side = Side {
            file,
            commit: self.before(file, scene.commit, parent)?,
            version: Some(old),
            older_name: Some(matching),
        };
        Ok(Some((side, matching)))
    }

    /// The newest change of a file before a commit, seen from one of its parents.
    fn before(&mut self, file: FileId, commit: CommitId, parent: CommitId) -> Result<Option<CommitId>> {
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

    fn tell_new_file_name(&mut self, scene: &Scene, strand: &Strand, side: &Side, matching: Match) {
        let Some(old) = &side.version else {
            return;
        };
        let was_there = match &strand.choice {
            Choice::AllBut(_) => old.below(strand.prefix, self.names).next().is_some(),
            Choice::Only(paths) => paths.keys().any(|path| old.has(*path)),
        };
        if was_there && self.aim == Aim::Everything {
            let before = Before {
                file: side.file,
                path: WHOLE_FILE,
                matching,
            };
            self.tell(Event {
                before: Some(before),
                ..event(scene, ChangeKind::Renamed, WHOLE_FILE)
            });
        }
    }

    /// One version before this one: every difference is a change of this commit.
    fn follow_to(&mut self, scene: &Scene, strand: Strand, side: &Side, parents: &[CommitId]) -> Result<()> {
        let old = side.version.clone();
        let compared = differences(old.as_deref(), scene.new.as_deref());
        let concerning: Vec<_> = compared
            .iter()
            .filter(|difference| strand.concerns(difference, self.names))
            .copied()
            .collect();
        let added = concerning.iter().filter(|difference| difference.old.is_none());
        let added: Vec<_> = added.map(|difference| difference.path).collect();
        let mut origins = Vec::new();
        for parent in parents {
            let new = compared
                .iter()
                .filter(|one| one.old.is_none())
                .filter_map(|one| one.new);
            let texts = self.telling(new);
            origins = self.find_origins(scene, side, *parent, &added, &texts)?;
            if !origins.is_empty() {
                break;
            }
        }
        self.tell_changes(scene, &strand, side, &concerning, &origins, parents)?;
        self.pass_on(scene, strand, side, &concerning, origins, parents)
    }

    /// The texts of the values that can tell where something came from.
    fn telling<'all>(&self, entries: impl Iterator<Item = &'all Entry>) -> Texts {
        let telling = entries.filter(|entry| entry.is_value && entry.is_telling(self.names));
        Texts::new(telling.map(|entry| self.names.text(entry.content.text)))
    }

    /// Looks for the old places of everything that is new here.
    fn find_origins(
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
        let mut open = Vec::new();
        for path in added {
            let mut top = *path;
            for above in self.names.upwards(*path) {
                if was_there(above) {
                    break;
                }
                top = above;
                around.insert(above);
            }
            if !open.contains(&top) {
                open.push(top);
            }
        }
        open.sort_by_key(|path| std::cmp::Reverse(new.get(*path).map(|entry| entry.span.start)));
        let mut search = match self.searches.remove(&parent) {
            Some(search) => search,
            None => self.search(scene, side, parent, texts)?,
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
        self.searches.insert(parent, search);
        Ok(found)
    }

    /// Reads the files that the commit changed, on the side where something went away.
    fn search(&mut self, scene: &Scene, side: &Side, parent: CommitId, texts: &Texts) -> Result<Search> {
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
            let Some(id) = &file.old else {
                continue;
            };
            let number = self.repository.add_file(&file.name);
            if number == side.file {
                continue;
            }
            let before = self.repository.version_with(id, texts, self.names, self.reading)?;
            let Version::Readable(before) = before else {
                continue;
            };
            let after = match &file.new {
                Some(id) => match self.repository.version_of(id, self.names, self.reading)? {
                    Version::Readable(after) => Some(after),
                    // what is left of a damaged file is not known, so nothing can be said to have gone away
                    _ => continue,
                },
                None => None,
            };
            sources.push(Source {
                file: number,
                before,
                after,
                is_unchanged: false,
            });
        }
        if side.version.is_none() && scene.commit != NOT_COMMITTED {
            let mut near = self.repository.files_near(parent, scene.file, MOST_FILES)?;
            near.retain(|(name, _)| may_be_yaml(name, &own_name) && !names_changed.contains(name));
            for (name, id) in near.into_iter().take(MOST_FILES) {
                let before = self.repository.version_with(&id, texts, self.names, self.reading)?;
                if let Version::Readable(before) = before {
                    sources.push(Source {
                        file: self.repository.add_file(&name),
                        before,
                        after: None,
                        is_unchanged: true,
                    });
                }
            }
        }
        let new = new.unwrap_or_else(|| Rc::new(Snapshot::empty()));
        Ok(Search::new(new, side.file, sources, self.names))
    }

    /// Lists what the commit did.
    fn tell_changes(
        &mut self,
        scene: &Scene,
        strand: &Strand,
        side: &Side,
        concerning: &[Difference],
        origins: &[Origin],
        parents: &[CommitId],
    ) -> Result<()> {
        let empty = Rc::new(Snapshot::empty());
        let new = scene.new.clone().unwrap_or_else(|| Rc::clone(&empty));
        let old = side.version.clone().unwrap_or(empty);
        let mut used: HashSet<usize> = HashSet::new();
        let mut changed: Vec<(PathId, Entry, Rc<Snapshot>, Entry)> = Vec::new();
        let mut added = HashMap::new();
        let mut removed: BTreeMap<FileId, (Rc<Snapshot>, HashMap<PathId, Entry>)> = BTreeMap::new();
        let mut shapes = HashSet::new();
        for difference in concerning {
            let path = difference.path;
            let origin = origins
                .iter()
                .enumerate()
                .find(|(_, origin)| self.names.contains(origin.path, path));
            match (difference.old, difference.new, origin) {
                (None, Some(entry), Some((number, origin))) => {
                    let old_path = self.names.transfer(path, origin.path, origin.old_path);
                    match origin.old.get(old_path) {
                        Some(before) => {
                            used.insert(number);
                            if !before.is_same(entry) {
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
                    let went = origins.iter().find(|origin| {
                        origin.old_file == side.file && !origin.is_copy && self.names.contains(origin.old_path, path)
                    });
                    let is_moved = went.is_some_and(|origin| {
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
        // what was lost on the way from the old place to the new one
        if let Choice::AllBut(_) = strand.choice {
            for number in &used {
                let Some(origin) = origins.get(*number).filter(|origin| !origin.is_copy) else {
                    continue;
                };
                if origin.old_file == side.file && self.names.contains(strand.prefix, origin.old_path) {
                    continue;
                }
                for before in origin
                    .old
                    .below(origin.old_path, self.names)
                    .copied()
                    .collect::<Vec<_>>()
                {
                    let place = self.names.transfer(before.path, origin.old_path, origin.path);
                    if self.names.contains(strand.prefix, place) && !new.has(place) && !before.is_merged {
                        let files = removed
                            .entry(origin.old_file)
                            .or_insert_with(|| (Rc::clone(&origin.old), HashMap::new()));
                        files.1.insert(before.path, before);
                    }
                }
            }
        }
        let is_overview = self.aim == Aim::LastChange;
        let mut used: Vec<_> = used.into_iter().collect();
        used.sort_unstable();
        for origin in used.into_iter().filter_map(|number| origins.get(number)) {
            if !is_overview {
                self.tell_origin(scene, side.file, origin);
            }
        }
        if strand.is_name_only {
            return Ok(());
        }
        changed.sort_by_key(|(_, _, _, entry)| entry.span.start);
        for (path, before, snapshot, entry) in changed {
            if entry.content.shape == Shape::Comment {
                self.tell_comment(scene, path, Some((&before, &snapshot)), Some((&entry, &new)));
                continue;
            }
            self.tell(Event {
                today: strand.today(path),
                old: Some(self.piece(&snapshot, &before)),
                new: Some(self.piece(&new, &entry)),
                ..event(scene, ChangeKind::Changed, path)
            });
        }
        for (path, entry) in tops(&added, &shapes, self.names) {
            if entry.content.shape == Shape::Comment {
                self.tell_comment(scene, path, None, Some((&entry, &new)));
                continue;
            }
            self.tell(Event {
                today: strand.today(path),
                new: Some(self.piece(&new, &entry)),
                ..event(scene, ChangeKind::Added, path)
            });
        }
        for (file, (snapshot, entries)) in removed {
            for (path, entry) in tops(&entries, &shapes, self.names) {
                if entry.content.shape == Shape::Comment {
                    self.tell_comment(scene, path, Some((&entry, &snapshot)), None);
                    continue;
                }
                let is_own = !is_overview && file == side.file;
                let after = if is_own {
                    self.find_new_place(scene, side, &snapshot, path, parents)?
                } else {
                    None
                };
                self.tell(Event {
                    file,
                    today: strand.today(path),
                    old: Some(self.piece(&snapshot, &entry)),
                    after,
                    ..event(scene, ChangeKind::Removed, path)
                });
            }
        }
        Ok(())
    }

    /// Where something went that was removed here: to another place, or into another file of the same commit.
    fn find_new_place(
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
        let mut search = match self.places_after.take() {
            Some(search) => search,
            None => self.search_after(scene, side, old, *parent)?,
        };
        let is_left = |path| path == WHOLE_FILE || scene.new.as_ref().is_some_and(|new| new.has(path));
        let gone: Vec<_> = self.names.upwards(path).take_while(|above| !is_left(*above)).collect();
        let mut found = None;
        for above in gone.into_iter().rev() {
            if let Some(origin) = search.find(above, above == path, self.names) {
                let there = self.names.transfer(path, above, origin.old_path);
                found = origin.old.has(there).then_some(Before {
                    file: origin.old_file,
                    path: there,
                    matching: origin.matching,
                });
                break;
            }
        }
        self.places_after = Some(search);
        Ok(found)
    }

    /// The same search with old and new in each other's place.
    fn search_after(&mut self, scene: &Scene, side: &Side, old: &Rc<Snapshot>, parent: CommitId) -> Result<Search> {
        let own_name = self.repository.name(side.file).to_string();
        let compared = differences(Some(old), scene.new.as_deref());
        let texts = &self.telling(
            compared
                .iter()
                .filter(|one| one.new.is_none())
                .filter_map(|one| one.old),
        );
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
            let Some(id) = &changed.new else {
                continue;
            };
            let before = self.repository.version_with(id, texts, self.names, self.reading)?;
            let Version::Readable(before) = before else {
                continue;
            };
            let after = match &changed.old {
                Some(id) => match self.repository.version_of(id, self.names, self.reading)? {
                    Version::Readable(after) => Some(after),
                    _ => continue,
                },
                None => None,
            };
            sources.push(Source {
                file: self.repository.add_file(&changed.name),
                before,
                after,
                is_unchanged: false,
            });
        }
        Ok(Search::new(Rc::clone(old), side.file, sources, self.names))
    }

    fn tell_origin(&mut self, scene: &Scene, old_name: FileId, origin: &Origin) {
        if let Some(event) = self.event_of(scene, old_name, origin) {
            self.tell(event);
        }
    }

    /// The change that a guess about an old place stands for.
    fn event_of(&self, scene: &Scene, old_name: FileId, origin: &Origin) -> Option<Event> {
        let is_same_file = origin.old_file == old_name;
        let is_sibling = self.names.parent(origin.path) == self.names.parent(origin.old_path);
        if is_same_file && is_silent(origin.path, origin.old_path, self.names) {
            return None;
        }
        let kind = if origin.is_copy {
            ChangeKind::Copied
        } else if is_same_file && is_sibling {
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
                matching: origin.matching,
            }),
            ..event(scene, kind, origin.path)
        })
    }

    /// Lists the new names that were only assumed and that no other commit explains.
    fn check_assumptions(&mut self) {
        let mut assumptions = std::mem::take(&mut self.assumptions);
        assumptions.sort_by_key(|assumption| assumption.position);
        for assumption in assumptions.into_iter().rev() {
            let mut known = HashSet::from([assumption.new]);
            for event in self.events.iter().skip(assumption.position) {
                let Some(before) = &event.before else {
                    continue;
                };
                for (file, path) in known.clone() {
                    if file == event.file && self.names.contains(event.path, path) {
                        known.insert((before.file, self.names.transfer(path, event.path, before.path)));
                    }
                }
            }
            let key = (
                assumption.event.commit,
                assumption.event.file,
                assumption.event.path,
                assumption.event.kind,
            );
            if !known.contains(&assumption.old) && self.told.insert(key) {
                self.events.insert(assumption.position, assumption.event);
            }
        }
    }

    fn tell_comment(
        &mut self,
        scene: &Scene,
        path: PathId,
        old: Option<(&Entry, &Snapshot)>,
        new: Option<(&Entry, &Snapshot)>,
    ) {
        let owner = self.names.parent(path).unwrap_or(path);
        self.tell(Event {
            old: old.map(|(entry, snapshot)| self.piece(snapshot, entry)),
            new: new.map(|(entry, snapshot)| self.piece(snapshot, entry)),
            ..event(scene, ChangeKind::Comment, owner)
        });
    }

    /// The oldest commit that this copy has: nothing can be said about who set the value.
    fn tell_present(&mut self, scene: &Scene, strand: &Strand) {
        let Some(new) = scene.new.clone() else {
            return;
        };
        let compared = differences(None, Some(&new));
        let there: HashMap<_, _> = compared
            .iter()
            .filter(|difference| strand.concerns(difference, self.names))
            .filter_map(|difference| Some((difference.path, *difference.new?)))
            .filter(|(_, entry)| entry.content.shape != Shape::Comment)
            .collect();
        for (path, entry) in tops(&there, &HashSet::new(), self.names) {
            self.tell(Event {
                today: strand.today(path),
                new: Some(self.piece(&new, &entry)),
                ..event(scene, ChangeKind::Present, path)
            });
        }
    }

    fn tell(&mut self, event: Event) {
        let path = event
            .today
            .filter(|_| self.aim == Aim::LastChange)
            .unwrap_or(event.path);
        if self.told.insert((event.commit, event.file, path, event.kind)) {
            self.events.push(event);
        }
    }

    fn piece(&self, snapshot: &Snapshot, entry: &Entry) -> Piece {
        let (line, lines) = snapshot.lines(entry);
        let is_single = matches!(entry.content.shape, Shape::Single | Shape::Comment);
        Piece {
            value: is_single.then(|| self.names.text(entry.content.text).to_string()),
            raw: snapshot.raw_value(entry).to_string(),
            type_name: type_name(&entry.content, self.names).to_string(),
            values: if entry.is_value {
                1
            } else {
                snapshot.values(entry.path, self.names).count()
            },
            line,
            lines: if self.has_lines {
                lines.to_string()
            } else {
                String::new()
            },
        }
    }

    /// Sends a strand to the versions before this commit.
    fn pass_on(
        &mut self,
        scene: &Scene,
        mut strand: Strand,
        side: &Side,
        concerning: &[Difference],
        origins: Vec<Origin>,
        parents: &[CommitId],
    ) -> Result<()> {
        if self.aim == Aim::LastChange {
            // a value that is new may have been there before, so it is followed a little further
            let set: HashSet<_> = self
                .events
                .iter()
                .filter(|event| event.commit == scene.commit && event.kind != ChangeKind::Added)
                .map(|event| event.path)
                .collect();
            strand = strand.without(&set);
            let is_gone = |path: &PathId| concerning.iter().any(|one| one.path == *path && one.new.is_none());
            if let Choice::Only(paths) = &mut strand.choice {
                paths.retain(|path, _| !is_gone(path));
            }
        }
        for origin in origins {
            let mut commit = None;
            if origin.old_file == side.file {
                commit = side.commit;
            } else {
                for parent in parents {
                    commit = commit.or(self.before(origin.old_file, scene.commit, *parent)?);
                }
            }
            let is_around = self.names.contains(origin.path, strand.prefix);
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
                    let prefix = if is_around {
                        self.names.transfer(strand.prefix, origin.path, origin.old_path)
                    } else {
                        origin.old_path
                    };
                    Strand {
                        prefix,
                        choice: Choice::AllBut(moved_except),
                        is_name_only: strand.is_name_only,
                    }
                }
                Choice::Only(paths) => {
                    let inner: Vec<_> = paths
                        .iter()
                        .map(|(path, today)| (*path, *today))
                        .filter(|(path, _)| self.names.contains(origin.path, *path))
                        .collect();
                    let mut moved = HashMap::new();
                    for (path, today) in inner {
                        paths.remove(&path);
                        moved.insert(self.names.transfer(path, origin.path, origin.old_path), today);
                    }
                    let prefix = if origin.old_file == side.file {
                        strand.prefix
                    } else {
                        WHOLE_FILE
                    };
                    Strand {
                        prefix,
                        choice: Choice::Only(moved),
                        is_name_only: strand.is_name_only,
                    }
                }
            };
            self.send(origin.old_file, commit, moved);
            if is_around && matches!(strand.choice, Choice::AllBut(_)) {
                return Ok(());
            }
        }
        self.send(side.file, side.commit, strand);
        Ok(())
    }

    /// Several versions before this one: each value is followed on a side that has the same.
    fn follow_merge(&mut self, scene: &Scene, strand: Strand, sides: &[Side], parents: &[CommitId]) -> Result<()> {
        let compared: Vec<_> = sides
            .iter()
            .map(|side| differences(side.version.as_deref(), scene.new.as_deref()))
            .collect();
        let concerning: Vec<HashSet<PathId>> = compared
            .iter()
            .map(|differences| self.concerning(&strand, differences))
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
            let mut search = Search::new(Rc::clone(&new), side.file, sources.into_iter().collect(), self.names);
            let mut moved = HashMap::new();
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
                    let is_same = origin.old.get(old_path).zip(new.get(path));
                    if is_same.is_some_and(|(old, new)| old.is_same(new)) {
                        moved.insert(old_path, strand.today(path).unwrap_or(path));
                        own.remove(&path);
                        names_wanted.insert(path);
                        assumed.push((path, side.file, old_path, self.event_of(scene, side.file, &origin)));
                        break;
                    }
                }
            }
            let moved = Strand {
                choice: Choice::Only(moved),
                ..strand.clone_empty()
            };
            self.send(side.file, side.commit, moved);
        }
        for (side, taken) in sides.iter().zip(&taken) {
            let Some(matching) = side.older_name else {
                continue;
            };
            for path in taken
                .iter()
                .filter(|path| side.version.as_ref().is_some_and(|version| version.has(**path)))
            {
                let before = Before {
                    file: side.file,
                    path: WHOLE_FILE,
                    matching,
                };
                let renamed = Event {
                    before: Some(before),
                    ..event(scene, ChangeKind::Renamed, WHOLE_FILE)
                };
                assumed.push((*path, side.file, *path, Some(renamed)));
            }
            names_wanted.extend(taken);
        }
        if self.aim == Aim::Everything {
            let position = self.events.len();
            for (path, file, old_path, event) in assumed {
                self.assumptions.extend(event.map(|event| Assumption {
                    position,
                    event,
                    new: (scene.file, path),
                    old: (file, old_path),
                }));
            }
        }
        if self.aim == Aim::Everything && !strand.is_name_only && !names_wanted.is_empty() {
            for side in sides.iter().filter(|side| side.older_name.is_none()) {
                let there = names_wanted
                    .iter()
                    .copied()
                    .filter(|path| side.version.as_ref().is_some_and(|version| version.has(*path)));
                let mut named = strand.only(there);
                named.is_name_only = true;
                self.send(side.file, side.commit, named);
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
            let only = strand.only(own.iter().copied());
            for (side, paths) in groups.into_values() {
                let compared = differences(side.version.as_deref(), scene.new.as_deref());
                let changed: Vec<_> = compared
                    .into_iter()
                    .filter(|difference| paths.contains(&difference.path))
                    .collect();
                self.tell_changes(scene, &only, &side, &changed, &[], parents)?;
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
                self.send(side.file, side.commit, strand.only(taken.iter().copied()));
            }
        }
        if self.aim == Aim::LastChange {
            elsewhere.extend(&own);
        }
        if let Some(side) = sides.get(main) {
            self.send(side.file, side.commit, strand.without(&elsewhere));
        }
        Ok(())
    }

    /// A value that is new and was removed in an older commit came back.
    fn mark_returns(&mut self) {
        let mut removed: HashSet<(FileId, PathId)> = HashSet::new();
        for number in (0..self.events.len()).rev() {
            let Some(event) = self.events.get_mut(number) else {
                continue;
            };
            let names = &self.names;
            match event.kind {
                ChangeKind::Removed => {
                    removed.insert((event.file, event.path));
                }
                ChangeKind::Added => {
                    let file = event.file;
                    let is_back = names.upwards(event.path).any(|path| removed.contains(&(file, path)));
                    if is_back {
                        event.kind = ChangeKind::CameBack;
                    }
                    let added = event.path;
                    removed.retain(|(other, path)| *other != file || !names.contains(added, *path));
                }
                _ => {}
            }
        }
    }
}

fn event(scene: &Scene, kind: ChangeKind, path: PathId) -> Event {
    Event {
        commit: scene.commit,
        seen_in: scene.file,
        file: scene.file,
        kind,
        path,
        today: None,
        old: None,
        new: None,
        before: None,
        after: None,
    }
}

/// The outermost places of a set, in the order of the file. What is below them is told with them.
fn tops(entries: &HashMap<PathId, Entry>, shapes: &HashSet<PathId>, names: &Names) -> Vec<(PathId, Entry)> {
    let is_told = |path: PathId| {
        let mut above = names.upwards(path).skip(1);
        // a comment belongs to its value and not to the whole part, so it is told only if it is alone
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

/// How far two files are apart, counted in folders that they do not share.
fn distance(one: &str, two: &str) -> usize {
    let folders = |name: &str| -> Vec<String> {
        let mut parts: Vec<_> = name.split('/').map(str::to_string).collect();
        parts.pop();
        parts
    };
    let (one, two) = (folders(one), folders(two));
    let shared = one.iter().zip(&two).take_while(|(one, two)| one == two).count();
    one.len() + two.len() - 2 * shared
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_strands_at_one_commit_become_one() {
        let mut names = Names::new();
        let mut path = |name: &str| {
            let text = names.add_text(name);
            names.add(WHOLE_FILE, super::super::names::Step::Key(text))
        };
        let [a, b, c] = ["a", "b", "c"].map(&mut path);
        let strand = |choice| Strand {
            prefix: WHOLE_FILE,
            choice,
            is_name_only: false,
        };
        let all_but = |paths: &[PathId]| strand(Choice::AllBut(paths.iter().copied().collect()));
        let only = |paths: &[PathId]| strand(Choice::Only(paths.iter().map(|path| (*path, *path)).collect()));
        let misses = |strand: &Strand| match &strand.choice {
            Choice::AllBut(except) => except.iter().copied().collect::<std::collections::BTreeSet<_>>(),
            Choice::Only(_) => panic!("it follows everything"),
        };
        // what one of them leaves out is followed by the other one
        for (mut one, two, expected) in [
            (all_but(&[a, b]), all_but(&[b, c]), vec![b]),
            (all_but(&[a, b]), only(&[a]), vec![b]),
            (only(&[a]), all_but(&[a, b]), vec![b]),
            (all_but(&[a]), only(&[b]), vec![a]),
        ] {
            assert!(one.join(two, &names).is_none());
            assert_eq!(misses(&one), expected.into_iter().collect());
        }
        let mut one = only(&[a]);
        assert!(one.join(only(&[b]), &names).is_none());
        assert_eq!((one.today(a), one.today(b), one.today(c)), (Some(a), Some(b), None));
        let names_only = Strand {
            is_name_only: true,
            ..only(&[c])
        };
        assert!(
            one.join(names_only, &names).is_some(),
            "new names are followed on their own"
        );
    }

    #[test]
    fn files_next_to_each_other_are_near() {
        assert_eq!(distance("a/b.yml", "a/c.yml"), 0);
        assert_eq!(distance("a/b.yml", "c.yml"), 1);
        assert_eq!(distance("a/x/b.yml", "a/y/z/c.yml"), 3);
    }
}
