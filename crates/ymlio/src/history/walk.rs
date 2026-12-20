//! Goes back through the commits and follows each value to the commits that changed it.
//!
//! Git gives the commits that changed the file. At each of them the version is compared with the ones before. A value that
//! a merge has from one side is followed on that side only, so a merge that only took over a change is never listed.

use super::graph::only_first;
use super::names::{Names, PathId, Step, WHOLE_FILE};
use super::numbering::Numbering;
use super::origin::{Match, Origin, Search, Source, changes_shape, compare_files, is_silent, may_be_yaml};
use super::repository::{CommitId, FileId, NOT_COMMITTED, Order, Repository, Texts, Version, distance};
use super::snapshot::{Compared, Difference, Entry, Reading, Shape, Snapshot, differences, type_name};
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
#[derive(Clone, Debug)]
pub(super) struct Before {
    pub(super) file: FileId,
    /// With the numbers that entries without a name have in the newer version.
    path: PathId,
    /// As it was in that version.
    pub(super) shown: PathId,
    /// Which entries of lists are the same below both places.
    numbering: Rc<Numbering>,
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
    /// With the numbers that entries without a name have in this commit.
    path: PathId,
    /// The path for people. Of a removed value it is the one in the version before.
    pub(super) shown: PathId,
    /// The path of today, only in the overview.
    pub(super) today: Option<PathId>,
    /// A list in which only the place says which entry it was, with its name of today.
    pub(super) list: Option<PathId>,
    pub(super) old: Option<Piece>,
    pub(super) new: Option<Piece>,
    pub(super) before: Option<Before>,
    /// Where a removed part went in the same commit.
    pub(super) after: Option<Before>,
    /// A new name around a value that was not there. It is listed only if the value came back under another path.
    is_hidden: bool,
    /// Nothing that is listed: in this commit the entries of some lists got other numbers. Each one comes with the file
    /// before, which can have another name.
    numberings: Vec<(FileId, Rc<Numbering>)>,
}

/// The values that are followed below a place.
#[derive(Clone, Debug)]
enum Choice {
    /// Everything, also what is gone today.
    AllBut(HashSet<PathId>),
    /// Only these, each with its paths of today: two parts of today can come from the same old part.
    Only(HashMap<PathId, Vec<PathId>>),
}

fn add_todays(paths: &mut HashMap<PathId, Vec<PathId>>, path: PathId, todays: Vec<PathId>) {
    let known = paths.entry(path).or_default();
    for today in todays {
        if !known.contains(&today) {
            known.push(today);
        }
    }
}

/// Something that is followed back through one file.
#[derive(Clone, Debug)]
struct Strand {
    prefix: PathId,
    choice: Choice,
    /// The parts around chosen values that may not be there, and perhaps some more.
    around_lost: HashSet<PathId>,
    /// Chosen places that count together with everything below them, as an alias does.
    wholes: HashSet<PathId>,
    /// Only new names are wanted, because the value itself came from another side of a merge.
    is_name_only: bool,
}

impl Strand {
    /// What is different in the things that are followed.
    fn concerning<'all>(&self, compared: &Compared<'all>, names: &Names) -> Vec<Difference<'all>> {
        let differences = compared.differences.iter();
        let concerning =
            differences.filter(|difference| !self.is_whole(difference.path) && self.concerns(difference, names));
        let mut found: Vec<_> = concerning.copied().collect();
        if self.wholes.is_empty() {
            return found;
        }
        let mut told = HashSet::new();
        for difference in &compared.differences {
            let entry = difference.new.or(difference.old);
            if entry.is_some_and(|entry| entry.content.shape == Shape::Comment) {
                continue;
            }
            let around = names.upwards(difference.path).filter(|path| self.is_whole(*path));
            for path in around.collect::<Vec<_>>() {
                if told.insert(path) {
                    let [old, new] =
                        [compared.old, compared.new].map(|version| version.and_then(|version| version.get(path)));
                    found.push(Difference { path, old, new });
                }
            }
        }
        found
    }

    /// True if a place is followed together with everything below it.
    fn is_whole(&self, path: PathId) -> bool {
        self.wholes.contains(&path) && matches!(&self.choice, Choice::Only(paths) if paths.contains_key(&path))
    }

    fn concerns(&self, difference: &Difference, names: &Names) -> bool {
        let path = difference.path;
        let is_chosen = match &self.choice {
            Choice::AllBut(except) => names.contains(self.prefix, path) && !except.contains(&path),
            Choice::Only(paths) => paths.contains_key(&path),
        };
        if !is_chosen || self.is_name_only && difference.old.is_some() && difference.new.is_some() {
            return false;
        }
        // in the overview each value is told at its own place
        let is_listed = !self.todays(path).is_empty();
        // the place where an aliased value is written tells the same change already
        let is_told =
            |origin: Option<PathId>| !is_listed && origin.is_some_and(|origin| names.contains(self.prefix, origin));
        match (difference.old, difference.new) {
            // the entries tell this themselves, only the overview has nothing else for an empty list
            (Some(old), Some(new)) if old.is_only_filled(new) => is_listed,
            (Some(old), Some(new)) if old.is_other_behind(new) => is_listed || path == self.prefix,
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
    fn only(&self, paths: impl Iterator<Item = PathId>, names: &Names) -> Strand {
        let chosen: HashMap<_, _> = paths.map(|path| (path, self.todays(path).to_vec())).collect();
        let mut around_lost = self.around_lost.clone();
        for path in chosen.keys() {
            around_lost.extend(names.upwards(*path).skip(1));
        }
        Strand {
            choice: Choice::Only(chosen),
            around_lost,
            ..self.clone_empty()
        }
    }

    /// The same strand with the numbers that the entries of lists have in the older version.
    fn with_older_numbers(self, numbering: &Numbering, names: &mut Names) -> Strand {
        if numbering.is_empty() {
            return self;
        }
        let mut older = |path| numbering.older(path, names);
        Strand {
            prefix: older(self.prefix),
            choice: match self.choice {
                Choice::AllBut(except) => Choice::AllBut(except.into_iter().map(&mut older).collect()),
                Choice::Only(paths) => {
                    let mut found = HashMap::new();
                    for (path, todays) in paths {
                        add_todays(&mut found, older(path), todays);
                    }
                    Choice::Only(found)
                }
            },
            around_lost: self.around_lost.into_iter().map(&mut older).collect(),
            wholes: self.wholes.into_iter().map(&mut older).collect(),
            is_name_only: self.is_name_only,
        }
    }

    fn clone_empty(&self) -> Strand {
        Strand {
            prefix: self.prefix,
            choice: Choice::Only(HashMap::new()),
            around_lost: HashSet::new(),
            wholes: self.wholes.clone(),
            is_name_only: self.is_name_only,
        }
    }

    /// The paths of today, only in the overview.
    fn todays(&self, path: PathId) -> &[PathId] {
        match &self.choice {
            Choice::AllBut(_) => &[],
            Choice::Only(paths) => paths.get(&path).map_or(&[], Vec::as_slice),
        }
    }

    /// New parts around values that are not there. Such a part may have had another name, and then the value was lost
    /// on the way from there.
    fn parts_around_lost(&self, new: Option<&Snapshot>, differences: &[Difference], names: &Names) -> Vec<PathId> {
        let Some(new) = new.filter(|_| !self.is_name_only) else {
            return Vec::new();
        };
        let fresh = differences.iter().filter(|one| one.old.is_none());
        let fresh = fresh.map(|one| one.path);
        match &self.choice {
            Choice::AllBut(_) if new.has(self.prefix) => Vec::new(),
            Choice::AllBut(_) => fresh.filter(|path| names.contains(*path, self.prefix)).collect(),
            Choice::Only(paths) => {
                let mut parts: Vec<_> = fresh.filter(|path| self.around_lost.contains(path)).collect();
                if !parts.is_empty() {
                    let lost = paths.keys().filter(|path| !new.has(**path));
                    let around: HashSet<_> = lost.flat_map(|path| names.upwards(*path)).collect();
                    parts.retain(|part| around.contains(part));
                }
                parts
            }
        }
    }

    fn is_empty(&self) -> bool {
        matches!(&self.choice, Choice::Only(paths) if paths.is_empty())
    }

    /// Puts two strands together, if they follow the same thing. Otherwise the other one comes back.
    fn join(&mut self, other: Strand, names: &Names) -> Option<Strand> {
        let is_alike = matches!(
            (&self.choice, &other.choice),
            (Choice::AllBut(_), Choice::AllBut(_)) | (Choice::Only(_), Choice::Only(_))
        );
        if is_alike && self.prefix != other.prefix || self.is_name_only != other.is_name_only {
            return Some(other);
        }
        self.around_lost.extend(&other.around_lost);
        self.wholes.extend(&other.wholes);
        match (&mut self.choice, other.choice) {
            (Choice::AllBut(one), Choice::AllBut(two)) => one.retain(|path| two.contains(path)),
            (Choice::Only(one), Choice::Only(two)) => {
                for (path, todays) in two {
                    add_todays(one, path, todays);
                }
            }
            (Choice::AllBut(except), Choice::Only(mut paths)) => {
                paths.retain(|path, _| !except.remove(path) && !names.contains(self.prefix, *path));
                let rest = Strand {
                    choice: Choice::Only(paths),
                    ..other
                };
                return (!rest.is_empty()).then_some(rest);
            }
            (Choice::Only(_), choice @ Choice::AllBut(_)) => {
                let only = std::mem::replace(&mut self.choice, choice);
                let prefix = std::mem::replace(&mut self.prefix, other.prefix);
                let only = Strand {
                    choice: only,
                    prefix,
                    ..other
                };
                return self.join(only, names);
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

    /// The real place in this version.
    fn real_place(&self, path: PathId, names: &mut Names) -> PathId {
        self.numbering.older(path, names)
    }
}

/// The file had another name on this side.
#[derive(Clone, Copy, Debug)]
struct OlderName {
    /// So many values are the same.
    matching: Match,
    /// The commit that gave the file its new name, perhaps with a content that cannot be read.
    commit: CommitId,
    /// The commit before it.
    before: CommitId,
}

/// Which side of a merge each value is followed on.
struct Shares {
    /// The side for everything that is the same on several ones.
    main: usize,
    /// For each side what is different there.
    different: Vec<HashSet<PathId>>,
    /// For each side but the main one what is followed there.
    taken: Vec<HashSet<PathId>>,
    /// What is different from all sides.
    own: HashSet<PathId>,
}

impl Shares {
    fn owner(&self, path: PathId) -> Option<usize> {
        let taken = self.taken.iter().position(|taken| taken.contains(&path));
        taken.or((!self.own.contains(&path)).then_some(self.main))
    }
}

/// Values of a merge that had another place on one of its sides.
#[derive(Default)]
struct Elsewhere {
    strands: Vec<(FileId, Option<CommitId>, Strand)>,
    /// Each value with its old place, and the new name that explains it.
    assumed: Vec<Assumed>,
}

type Assumed = (PathId, (FileId, PathId), Option<Rc<Event>>);

/// Values that were below another place of a side.
struct Moved {
    origin: Origin,
    paths: HashMap<PathId, Vec<PathId>>,
    wholes: HashSet<PathId>,
    /// The new name of each part that the main side does not have.
    events: HashMap<PathId, Option<Rc<Event>>>,
}

impl Moved {
    fn new(origin: Origin) -> Moved {
        Moved {
            origin,
            paths: HashMap::new(),
            wholes: HashSet::new(),
            events: HashMap::new(),
        }
    }
}

/// The side from which a merge itself moved something, so its history goes on there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lead {
    Nobody,
    /// The first side with an old place.
    First,
    Side(CommitId),
}

/// A value that a merge did not take.
pub(super) struct LeftOut {
    pub(super) merge: CommitId,
    pub(super) file: FileId,
    /// As it is written there.
    pub(super) value: String,
    /// It was on the main line until then.
    pub(super) was_live: bool,
}

/// The versions before a commit that can be read, and what was left out on the way.
#[derive(Default)]
struct Back {
    found: Vec<(CommitId, Version)>,
    broken: Vec<(CommitId, String)>,
    missing: Vec<CommitId>,
}

/// A merge has the value of one side under the name of another one. Somebody must have renamed it there.
#[derive(Clone, Debug)]
struct Assumption {
    /// Where the change belongs in the list, if nobody did.
    position: usize,
    event: Rc<Event>,
    /// The value in the merge, and on each side if it has another number there.
    new: Vec<(FileId, PathId)>,
    old: (FileId, PathId),
}

/// A value that was at the old place of a part and is not at the new one.
struct Lost {
    /// Where it would be now.
    place: PathId,
    file: FileId,
    old: Rc<Snapshot>,
    entry: Entry,
    /// Where it was.
    shown: PathId,
}

/// Where the new things of a commit were before.
#[derive(Default)]
struct Trace {
    origins: Vec<Origin>,
    lost: Vec<Lost>,
}

/// The commit that is looked at.
pub(super) struct Scene {
    pub(super) commit: CommitId,
    pub(super) file: FileId,
    pub(super) new: Option<Rc<Snapshot>>,
}

/// A file before it got another name.
pub(super) struct OlderFile {
    pub(super) file: FileId,
    /// The last version that can be read, and its commit.
    pub(super) version: Rc<Snapshot>,
    pub(super) commit: CommitId,
    /// The last commit in which the file has this name.
    pub(super) before: CommitId,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Aim {
    /// Every change of what is followed.
    Everything,
    /// Only the last real change of each value.
    LastChange,
}

/// When the walk may end before the oldest commit.
#[derive(Clone, Copy, Default, Debug)]
pub(super) struct End {
    /// Nothing that is older counts.
    pub(super) since: Option<i64>,
    /// So many commits, in the overview so many values.
    pub(super) most: Option<usize>,
    /// Nobody wants to know whether something new was there before.
    pub(super) only_changes: bool,
}

/// The walk with everything it has found so far.
pub(super) struct Walk<'run> {
    pub(super) repository: &'run mut Repository,
    pub(super) names: &'run mut Names,
    pub(super) reading: Reading<'run>,
    pub(super) aim: Aim,
    pub(super) has_lines: bool,
    pub(super) end: End,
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
    /// By the commit before, the version there, and whether files that stayed are read too.
    searches: HashMap<(CommitId, Option<CommitId>, bool), Search<'run>>,
    /// Where two sides of the commit that is looked at began.
    bases: HashMap<(CommitId, CommitId), Option<Rc<[Side]>>>,
    /// The last answer and its sides.
    main_side: Option<(Vec<Option<CommitId>>, usize)>,
    pub(super) left_out: Vec<LeftOut>,
    places_after: Option<Search<'run>>,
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
            assumptions: Vec::new(),
            read: HashSet::new(),
            numbered: HashSet::new(),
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
            ..all_below(prefix)
        };
        self.send(file, Some(commit), strand);
    }

    pub(super) fn run(&mut self) -> Result<()> {
        // only a history that was made to be tangled comes back to the same commits so often
        const MOST_VISITS: usize = 200;
        let mut visits: HashMap<(FileId, CommitId), usize> = HashMap::new();
        while let Some((order, file, commit)) = self.queue.pop() {
            // the versions have to be read again, so nothing of this counts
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

    /// True if this commit and all older ones cannot change what will be shown.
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

    /// Goes on with a strand on one side.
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

    /// Entries of lists without a name are the same ones if they have the same contents, whatever their numbers are.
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

    /// Remembers that entries have other numbers since this commit, once for all strands.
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

    /// The readable versions before a commit. Others are skipped, and the ones before them count.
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

    /// The file before it got the name that it has in a commit, seen from a commit before.
    pub(super) fn older_file(&mut self, scene: &Scene, parent: CommitId) -> Result<Option<OlderFile>> {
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

    /// The name that a place has in the version without it. `None` if the entry is still there and has only another number.
    pub(super) fn name_after(&mut self, file: FileId, commit: CommitId, path: PathId) -> Result<Option<PathId>> {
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
            if let Version::Readable(old) = version {
                sides.push(Side::new(file, Some(commit), Some(old)));
            }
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

    /// Follows a value that a merge left out, although its first parent had it.
    pub(super) fn follow_left_out(&mut self, file: FileId, merge: CommitId, prefix: PathId) -> Result<()> {
        let new = match self.version(file, merge)? {
            Version::Readable(snapshot) => Some(snapshot),
            _ => None,
        };
        let scene = Scene {
            commit: merge,
            file,
            new,
        };
        let Some(parent) = self.repository.raw_commit(merge)?.parents.first().copied() else {
            return Ok(());
        };
        let start = self.repository.newest(file, parent)?.into_iter().collect();
        let (versions, _) = self.readable(file, start)?;
        let side = versions.into_iter().find_map(|(commit, version)| match version {
            Version::Readable(snapshot) => Some(Side::new(file, Some(commit), Some(snapshot))),
            _ => None,
        });
        let side = match side {
            Some(side) => Some(side),
            None => self.older_name(&scene, parent)?,
        };
        let Some(side) = side else {
            return Ok(());
        };
        let side = self.with_numbers(&scene, side);
        self.note_numbers(&scene, std::slice::from_ref(&side));
        let prefix = side.numbering.newer(prefix, self.names);
        self.repository.add_commit_text(merge)?;
        self.follow_one_side(&scene, all_below(prefix), &side, &[parent])
    }

    fn visit(&mut self, file: FileId, commit: CommitId, strands: Vec<Strand>) -> Result<()> {
        const MOST_VERSIONS: usize = 64;
        let new = match self.version(file, commit)? {
            Version::Readable(snapshot) => Some(snapshot),
            _ => None,
        };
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

    /// Adds the sides on which nothing happened to the file, or on which it had another name.
    fn all_sides(&mut self, scene: &Scene, sides: Vec<Side>, parents: &[CommitId]) -> Result<Vec<Side>> {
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
    fn parents_of(&mut self, scene: &Scene, sides: &[Side]) -> Result<Vec<Option<CommitId>>> {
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

    fn follow_one_side(&mut self, scene: &Scene, strand: Strand, side: &Side, parents: &[CommitId]) -> Result<()> {
        let renamed = self.new_file_name(scene, &strand, side);
        // if an older version has the new name already, its commit comes behind this one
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

    /// The file under an older name in a commit before, if this commit renamed it, or a broken version before it.
    fn older_name(&mut self, scene: &Scene, parent: CommitId) -> Result<Option<Side>> {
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
    fn older_name_before(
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
        let mut asked = 0;
        // the file that brings the most values along, also if a smaller one is more alike
        let score = |matching: &Match| (matching.same, std::cmp::Reverse(matching.of));
        for file in changed.iter() {
            let (Some(id), None, true) = (&file.old, &file.new, may_be_yaml(&file.name, &name)) else {
                continue;
            };
            let number = self.repository.add_file(&file.name);
            let old = match self.repository.version_of(id, self.names, self.reading)? {
                Version::Readable(old) => old,
                Version::Missing | Version::Absent => {
                    missing.push((number, parent));
                    continue;
                }
                Version::Unreadable(_) => {
                    let start = self.before(number, commit, parent)?;
                    let versions = self.read_back(number, start.into_iter().collect())?.found;
                    let readable = versions.into_iter().find_map(|(_, version)| match version {
                        Version::Readable(old) => Some(old),
                        _ => None,
                    });
                    let Some(old) = readable else {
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

    /// The new name of the file, and whether the value was there.
    fn new_file_name(&self, scene: &Scene, strand: &Strand, side: &Side) -> Option<(bool, Event)> {
        let old = side.version.as_ref().filter(|_| self.aim == Aim::Everything)?;
        let was_there = match &strand.choice {
            Choice::AllBut(_) => old.below(strand.prefix, self.names).next().is_some(),
            Choice::Only(paths) => paths.keys().any(|path| old.has(*path)),
        };
        Some((was_there, renamed_file(scene, side)?))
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
                // the old places are perhaps on no other side
                parents = std::slice::from_ref(parent);
                break;
            }
        }
        let lost = self.lost_on_the_way(scene, &strand, side, &origins);
        let trace = Trace { origins, lost };
        self.tell_changes(scene, &strand, side, &concerning, &trace, parents)?;
        self.pass_on(scene, strand, side, &concerning, trace, parents)
    }

    /// Values that were at an old place and are not at the new one.
    fn lost_on_the_way(&mut self, scene: &Scene, strand: &Strand, side: &Side, origins: &[Origin]) -> Vec<Lost> {
        let Some(new) = scene.new.clone().filter(|_| !strand.is_name_only) else {
            return Vec::new();
        };
        let mut lost = Vec::new();
        let mut inner = match &strand.choice {
            Choice::AllBut(_) => Vec::new(),
            Choice::Only(paths) => paths_by_origin(paths.keys().copied(), origins, self.names),
        }
        .into_iter();
        for origin in origins {
            let inner = inner.next().unwrap_or_default();
            if origin.is_copy {
                continue;
            }
            let places: Vec<(PathId, PathId)> = match &strand.choice {
                // what is gone from its own place is told anyway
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
                let Some(entry) = origin.old.get(old_place) else {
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

    /// The texts of the values that can tell where something came from.
    fn telling<'all>(&self, entries: impl Iterator<Item = &'all Entry>) -> Texts {
        let telling = entries.filter(|entry| entry.is_value && entry.is_telling(self.names));
        Texts::new(telling.map(|entry| self.names.text(entry.written)))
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

    /// Reads the files that the commit changed, on the side where something went away.
    fn search(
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
        if has_copies && scene.commit != NOT_COMMITTED {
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
        Ok(Search::new(new, side.file, sources, self.reading.hasher, self.names))
    }

    /// Lists what the commit did.
    fn tell_changes(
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
        let empty = Rc::new(Snapshot::empty());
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

    /// True if a value is the same at its old place. Of an alias everything behind it counts.
    fn is_unchanged(&mut self, strand: &Strand, old: (&Snapshot, &Entry), new: (&Snapshot, &Entry)) -> bool {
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
        let gone: Vec<_> = self.names.upwards(path).take_while(|above| !is_left(*above)).collect();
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

    /// The same place in a new file that has most of the values of a deleted one.
    fn newer_name(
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
            let Version::Readable(new) = self.repository.version_of(id, self.names, self.reading)? else {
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

    /// The same search with old and new in each other's place.
    fn search_after(
        &mut self,
        scene: &Scene,
        side: &Side,
        old: &Rc<Snapshot>,
        parent: CommitId,
    ) -> Result<Search<'run>> {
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
        Ok(Search::new(
            Rc::clone(old),
            side.file,
            sources,
            self.reading.hasher,
            self.names,
        ))
    }

    /// The change that a guess about an old place stands for.
    fn event_of(&mut self, scene: &Scene, side: &Side, origin: &Origin) -> Option<Event> {
        let is_same_file = origin.old_file == side.file;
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
                shown: real_place(origin, side, origin.old_path, self.names),
                numbering: Rc::clone(&origin.numbering),
                matching: origin.matching,
            }),
            ..event(scene, kind, origin.path)
        })
    }

    /// Lists the new names that were only assumed and that no other commit explains. The ones that explain it are shown.
    fn check_assumptions(&mut self) {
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
            let key = (
                assumption.event.commit,
                assumption.event.file,
                assumption.event.path,
                assumption.event.kind,
            );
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
            } else if self.told.insert(key) {
                self.events
                    .insert(assumption.position, Rc::unwrap_or_clone(assumption.event));
            }
        }
    }

    /// Lists a new name that was hidden, because the value was not there at that time.
    fn show_hidden(&mut self, number: usize) {
        if let Some(event) = self.events.get_mut(number)
            && event.is_hidden
        {
            let key = (event.commit, event.file, event.path, event.kind);
            event.is_hidden = !self.told.insert(key);
        }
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

    /// The oldest commit that this copy has: nothing can be said about who set the value.
    fn tell_present(&mut self, scene: &Scene, strand: &Strand) {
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
    fn tell_each(&mut self, todays: &[PathId], event: Event) {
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

    /// A new name is told only if the value was there. Otherwise it is kept in case that the value came back later.
    fn tell_if(&mut self, was_there: bool, event: Event) {
        if was_there {
            self.tell(event);
        } else {
            let is_hidden = true;
            self.events.push(Event { is_hidden, ..event });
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

    pub(super) fn piece(&self, snapshot: &Snapshot, entry: &Entry) -> Piece {
        // the list of all values shows an alias as it is written, what is behind it has its own line
        let alias = snapshot.alias_at(entry.path).filter(|_| self.aim == Aim::LastChange);
        let entry = alias.unwrap_or(entry);
        let (line, lines) = snapshot.lines(entry);
        let is_single = matches!(entry.content.shape, Shape::Single | Shape::Comment);
        Piece {
            value: is_single.then(|| self.names.text(entry.written).to_string()),
            raw: snapshot.raw_value(entry).to_string(),
            type_name: type_name(entry, self.names).to_string(),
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
        let mut inner = match &strand.choice {
            Choice::AllBut(_) => Vec::new(),
            Choice::Only(paths) => paths_by_origin(paths.keys().copied(), &origins, self.names),
        }
        .into_iter();
        for origin in origins {
            let inner = inner.next().unwrap_or_default();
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

    /// The side that is on the main line, or the older one if the file began twice.
    fn main_side(&mut self, scene: &Scene, sides: &[Side]) -> Result<usize> {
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
    fn side_on_main_line(&mut self, scene: &Scene, sides: &[Side], able: &[usize]) -> Result<Option<usize>> {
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
    fn older_side(&self, scene: &Scene, sides: &[Side]) -> Option<usize> {
        let commits = sides.iter().filter(|side| side.file == scene.file && !side.is_left_out);
        let began = commits.map(|side| self.repository.began(scene.file, side.commit?));
        only_first(&began.collect::<Option<Vec<_>>>()?)
    }

    /// Several versions before this one.
    fn follow_merge(&mut self, scene: &Scene, strand: Strand, sides: &[Side], is_cut: bool) -> Result<()> {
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
    fn share(&self, scene: &Scene, strand: &Strand, sides: &[Side], main: usize) -> Shares {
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
    fn follow_sides(&mut self, scene: &Scene, strand: Strand, sides: &[Side], parents: &[CommitId]) -> Result<()> {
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
    fn follow_merge_of_one(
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

    /// Follows only the names of values that came from another side.
    fn follow_names(&mut self, side: &Side, strand: &Strand, paths: &HashSet<PathId>) {
        let there = paths
            .iter()
            .copied()
            .filter(|path| side.version.as_ref().is_some_and(|version| version.has(*path)));
        let mut named = strand.only(there, self.names);
        named.is_name_only = true;
        self.send_back(side, named);
    }

    /// Remembers the names that values of a merge must have got on the way.
    fn assume(&mut self, scene: &Scene, sides: &[Side], assumed: Vec<Assumed>) {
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

    /// Looks for `own` values under another key or in another file of a side, and takes out what it finds.
    fn find_elsewhere(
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
    fn find_changed_there(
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

    /// Values that only one side had changed, and of which the merge has the old state all the same.
    fn find_undone(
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
                    .filter(|path| side.numbering.list_by_place(*path, self.names).is_none())
                    .collect();
                if paths.is_empty() {
                    continue;
                }
                let Some(bases) = self.bases(scene, side, other)? else {
                    continue;
                };
                let (mut old, mut lost) = (HashSet::new(), None);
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
                    } else if path == strand.prefix
                        && !states.any(|base| self.is_same_at(strand, base.as_deref(), side.version.as_deref(), path))
                    {
                        lost = Some(path);
                    }
                }
                if old.is_empty() && lost.is_none() {
                    continue;
                }
                let parent = self.parents_of(scene, sides)?.get(number).copied().flatten();
                let is_live = match parent {
                    Some(parent) => self.repository.is_on_main_line(parent)?,
                    None => false,
                };
                let is_asked = old.contains(&strand.prefix);
                let was_live = is_live && self.repository.is_on_main_line(scene.commit)?;
                let version = side.version.as_ref();
                let value =
                    version.and_then(|version| Some(version.raw_value(version.get(strand.prefix)?).to_string()));
                // a value that is gone has its own explanation
                let value = value.filter(|_| is_there(strand.prefix) && self.aim == Aim::Everything);
                if is_live {
                    for taken in &mut shares.taken {
                        taken.retain(|path| !old.contains(path));
                    }
                    if let Some(undone) = undone.get_mut(number) {
                        undone.extend(old);
                    }
                }
                if let Some(value) = value.filter(|_| lost.is_some() && was_live || is_asked && !is_live) {
                    self.left_out.push(LeftOut {
                        merge: scene.commit,
                        file: scene.file,
                        value,
                        was_live,
                    });
                }
            }
        }
        Ok(undone)
    }

    /// The versions where two sides of a merge began, `None` if that is not known.
    fn bases(&mut self, scene: &Scene, one: &Side, two: &Side) -> Result<Option<Rc<[Side]>>> {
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
            // the file is newer than the place where the sides began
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

    fn is_same_at(&mut self, strand: &Strand, old: Option<&Snapshot>, new: Option<&Snapshot>, path: PathId) -> bool {
        let at = |version: Option<&Snapshot>| version.and_then(|version| version.get(path)).copied();
        match (old.zip(at(old)), new.zip(at(new))) {
            (None, None) => true,
            (Some((old, before)), Some((new, now))) => self.is_unchanged(strand, (old, &before), (new, &now)),
            _ => false,
        }
    }

    /// Tells what a merge did to some values of one of its sides.
    fn tell_in_merge(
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
    fn without_told(&self, scene: &Scene, strand: Strand) -> Strand {
        if self.aim != Aim::LastChange {
            return strand;
        }
        let told = self
            .events
            .iter()
            .filter(|event| event.commit == scene.commit && event.kind != ChangeKind::Added);
        strand.without(&told.map(|event| event.path).collect())
    }

    /// A value that is new and was removed in an older commit came back, also if a part around it has a new name since then.
    fn mark_returns(&mut self) {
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

    /// Gives the lists in which the place decided the names that they have today.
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

/// What is gone, with the numbers that entries without a name have since a commit.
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

/// A value that was removed.
#[derive(Clone, Debug)]
struct Gone {
    /// Where it was last.
    place: (FileId, PathId),
    /// The events since then that gave a part around it another name.
    names: Vec<usize>,
}

/// The real place of something that moved.
fn real_place(origin: &Origin, side: &Side, path: PathId, names: &mut Names) -> PathId {
    let path = origin.numbering.older(path, names);
    if origin.old_file == side.file {
        side.real_place(path, names)
    } else {
        path
    }
}

/// Everything at a place and below it.
fn all_below(prefix: PathId) -> Strand {
    Strand {
        prefix,
        choice: Choice::AllBut(HashSet::new()),
        around_lost: HashSet::new(),
        wholes: HashSet::new(),
        is_name_only: false,
    }
}

/// The paths in each new place. No new place is inside of another one.
fn paths_by_origin(paths: impl Iterator<Item = PathId>, origins: &[Origin], names: &Names) -> Vec<Vec<PathId>> {
    let numbers = origins.iter().enumerate();
    let numbers: HashMap<_, _> = numbers.map(|(number, origin)| (origin.path, number)).collect();
    let mut found = vec![Vec::new(); origins.len()];
    for path in paths.filter(|_| !numbers.is_empty()) {
        let number = names.upwards(path).find_map(|above| numbers.get(&above));
        if let Some(inner) = number.and_then(|number| found.get_mut(*number)) {
            inner.push(path);
        }
    }
    found
}

fn event(scene: &Scene, kind: ChangeKind, path: PathId) -> Event {
    Event {
        commit: scene.commit,
        seen_in: scene.file,
        file: scene.file,
        kind,
        path,
        shown: path,
        today: None,
        list: None,
        old: None,
        new: None,
        before: None,
        after: None,
        is_hidden: false,
        numberings: Vec::new(),
    }
}

/// How many folders and names at the end of two paths are the same.
fn same_ending(one: &str, two: &str) -> usize {
    let pairs = one.rsplit('/').zip(two.rsplit('/'));
    pairs.take_while(|(one, two)| one == two).count()
}

/// Each side of a merge with the version that it has, or without one.
fn places_before(scene: &Scene, sides: &[Side], parents: &[CommitId]) -> Vec<(CommitId, Side)> {
    let side_of = |parent: &CommitId| sides.iter().find(|side| side.parent == Some(*parent)).cloned();
    let places = parents.iter().map(|parent| {
        let side = side_of(parent).unwrap_or_else(|| Side::new(scene.file, None, None));
        (*parent, side)
    });
    places.collect()
}

/// The commit that gave the file another name than it has on this side.
fn renamed_file(scene: &Scene, side: &Side) -> Option<Event> {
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
            around_lost: HashSet::new(),
            wholes: HashSet::new(),
            is_name_only: false,
        };
        let all_but = |paths: &[PathId]| strand(Choice::AllBut(paths.iter().copied().collect()));
        let only = |paths: &[PathId]| strand(Choice::Only(paths.iter().map(|path| (*path, vec![*path])).collect()));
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
        assert_eq!([one.todays(a), one.todays(b), one.todays(c)], [&[a][..], &[b], &[]]);
        let names_only = Strand {
            is_name_only: true,
            ..only(&[c])
        };
        assert!(
            one.join(names_only, &names).is_some(),
            "new names are followed on their own"
        );
    }
}
