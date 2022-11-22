//! The history of one value, read from git.
//!
//! [`history`] lists the commits that changed a value, a part of a file or every value of it. A commit that only sorted,
//! indented or quoted in another way is not in the list, and a merge that only took over a change is not either.
//!
//! The work is done with paths and not with lines: each version of the file becomes a list of places with their values,
//! and two versions are compared place by place. If a value is new at its place, the same commit is searched for the
//! place where it was before: below a renamed key, under an older name of the file, or in another YAML file. These answers
//! are guesses, and each one says by which rule it was made.
//!
//! The history is read with the program git. The library gix would be 104 more packages and was not faster in a trial, and
//! git already knows every kind of repository. How it is started safely stands in the module `git`.
//!
//! Nothing is ever written, neither to the repository nor to the disk.

mod address;
mod git;
mod lines;
mod names;
mod origin;
mod report;
mod repository;
mod snapshot;
mod walk;

use address::Address;
use names::{Names, PathId, Step, Wanted};
use repository::{CommitId, FileId, NOT_COMMITTED, Repository, Version};
use snapshot::{Reading, Snapshot};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::RandomState;
use std::rc::Rc;
use walk::{Aim, Before, Event, Walk};
use ymlio_core::{Problem, Result};

pub use origin::{Match, Rule};
pub use report::{Layout, to_json, to_text};
pub use repository::Commit;
pub use walk::{ChangeKind, Piece};

/// What somebody wants to know.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Request {
    /// The file, or `FILE:LINE` or `FILE:LINE:COLUMN` for the value that stands there.
    pub file: String,
    /// The path of the value, such as `services.web.image` or `containers[name=web].image`. Without it and without a line
    /// each value of the file is listed with its last change.
    pub path: Option<String>,
    /// The document if the file has several: its number or its name such as `Deployment/web`.
    pub document: Option<String>,
    /// Only changes since this time, in all words that git understands.
    pub since: Option<String>,
    /// Only so many commits, the newest ones. Without a path: so many values.
    pub most: Option<usize>,
    /// List commits that changed nothing but a comment too.
    pub has_comments: bool,
    /// Keep the lines of each change.
    pub has_lines: bool,
}

/// A place in a file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Place {
    /// The file, seen from the top of the repository.
    pub file: String,
    /// The document if the file has several.
    pub document: Option<String>,
    /// The path of the value, empty for the whole file or document.
    pub path: String,
}

/// The other place of a value that was renamed, moved or copied, with the reason for this guess.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Guess {
    /// The other place.
    pub place: Place,
    /// How many values are the same there.
    pub matching: Match,
}

/// One change.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Change {
    /// The commit, `None` for a change that is not committed yet.
    pub commit: Option<Rc<Commit>>,
    /// What happened.
    pub kind: ChangeKind,
    /// Where the value was in this commit.
    pub place: Place,
    /// The value before.
    pub old: Option<Piece>,
    /// The value after.
    pub new: Option<Piece>,
    /// Where a renamed, moved or copied value was before.
    pub from: Option<Guess>,
    /// Where a removed value went.
    pub to: Option<Guess>,
}

/// The answer to a [`Request`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Report {
    /// What was asked for.
    pub place: Place,
    /// Each value of the file is listed once, because no path was given.
    pub is_overview: bool,
    /// It is the history of one single value, so the table needs no paths.
    pub is_single: bool,
    /// The place is not the one that was typed, so the table names it first.
    pub has_other_place: bool,
    /// The changes, the newest one first.
    pub changes: Vec<Change>,
    /// The commits whose version of the file could not be read, each with the reason.
    pub skipped: Vec<(Option<Rc<Commit>>, String)>,
    /// The oldest commits that this copy of the repository has, if the history goes on somewhere else.
    pub ends: Vec<Rc<Commit>>,
    /// What else is worth knowing, in whole sentences.
    pub notes: Vec<String>,
}

/// Finds the changes of a value.
pub fn history(request: &Request) -> Result<Report> {
    let hasher = RandomState::new();
    let reading = Reading {
        has_comments: request.has_comments,
        hasher: &hasher,
    };
    let mut names = Names::new();
    let address = Address::read(&request.file)?;
    if address.line.is_some() && request.path.is_some() {
        return Err(Problem::new(
            "two-places",
            "there is a line and a path, only one of them can be meant",
            "leave the line or the path out",
        ));
    }
    if request.most == Some(0) {
        let message = "the number must be at least 1, with 0 nothing is left to show";
        return Err(Problem::new("wrong-number", message, "leave it out to see everything"));
    }
    let mut repository = Repository::open(&address.file)?;
    let since = match &request.since {
        Some(since) => Some(repository.read_time(since)?),
        None => None,
    };
    let name = address.name_in(&repository.prefix)?;
    let file = repository.add_file(&name);
    let head = repository.head();
    let Some(newest) = repository.newest(file, head)? else {
        return Err(address.unknown_to_git());
    };
    let question = Question {
        request,
        address: &address,
        since,
        file,
        newest,
        disk: address.content()?,
    };
    // an older version can show that the entries of a list have names, then everything is read again with this knowledge
    for _ in 0..MOST_ATTEMPTS {
        let answer = question.answer(&mut repository, &mut names, reading);
        if !names.is_outdated {
            return answer;
        }
        names.is_outdated = false;
        repository.forget_versions();
    }
    names.is_last_attempt = true;
    question.answer(&mut repository, &mut names, reading)
}

/// More attempts are only needed for a history that was made for it.
const MOST_ATTEMPTS: usize = 20;

/// What somebody wants to know, with the place where the search starts.
struct Question<'all> {
    request: &'all Request,
    address: &'all Address,
    since: Option<i64>,
    file: FileId,
    newest: CommitId,
    disk: Option<Vec<u8>>,
}

impl Question<'_> {
    /// True if somebody typed exactly this place, in whatever spelling.
    fn is_typed(&self, place: &Place, wanted: &[Wanted]) -> bool {
        let is_path = names::read_path(&place.path).is_ok_and(|path| path == wanted);
        self.address.line.is_none() && is_path && place.document == self.request.document
    }

    fn answer(&self, repository: &mut Repository, names: &mut Names, reading: Reading) -> Result<Report> {
        let Question {
            request,
            address,
            since,
            file,
            newest,
            disk,
        } = self;
        let (mut file, since) = (*file, *since);
        let start = if let Some(content) = disk {
            repository.add_disk(file, content.clone(), names, reading)?;
            NOT_COMMITTED
        } else {
            *newest
        };
        let is_overview = request.path.is_none() && address.line.is_none();
        let aim = if is_overview { Aim::LastChange } else { Aim::Everything };
        let mut walk = Walk::new(repository, names, reading, aim, request.has_lines);
        if let Some((line, _)) = address.line
            && let Version::Unreadable(reason) = walk.version(file, start)?
        {
            let message = format!("the value in line {line} is not known, because the file has a mistake: {reason}");
            return Err(Problem::new("unreadable", message, "repair it first, or give a path"));
        }
        let (versions, _) = walk.readable(file, vec![start])?;
        if versions.is_empty() {
            return Err(no_readable_version(&walk));
        }
        let mut is_single = false;
        let mut notes = Vec::new();
        let mut starts: Vec<_> = versions.iter().map(|(commit, _)| *commit).collect();
        let today = versions.iter().find_map(|(_, version)| match version {
            Version::Readable(snapshot) => Some(Rc::clone(snapshot)),
            _ => None,
        });
        let document = request.document.as_deref();
        let mut is_past = false;
        let mut seen = HashSet::new();
        let wanted = names::read_path(request.path.as_deref().unwrap_or_default())?;
        let find = |snapshot: &Snapshot, names: &mut Names| address::find_path(snapshot, &wanted, document, names).ok();
        let prefix = match (&request.path, address.line, &today) {
            (Some(_), _, _) => {
                let found = match &today {
                    Some(today) => address::find_path(today, &wanted, document, walk.names),
                    None => Err(Problem::new("no-such-key", "the file is deleted", "")),
                };
                match found {
                    Ok(path) => path,
                    Err(problem) if problem.code == "several-documents" => return Err(problem),
                    Err(problem) => {
                        is_past = true;
                        let (path, is_value) = match find_in_the_past(&mut walk, file, &starts, &find, &mut seen)? {
                            Some(past) => past,
                            None => {
                                let branch = find_branch(&mut walk, &find, &files_of(&seen), &seen)?.ok_or(problem)?;
                                notes.push(branch.explain());
                                (file, starts, is_past) = (branch.file, branch.starts, false);
                                (branch.path, branch.is_value)
                            }
                        };
                        is_single = is_value;
                        path
                    }
                }
            }
            (None, Some((line, column)), Some(today)) => address::find_line(today, line, column, walk.names)?,
            (None, Some((line, _)), None) => {
                let message = format!("the file is deleted, so line {line} is not known");
                return Err(Problem::new("no-such-line", message, "give a path"));
            }
            (None, None, _) => address::find_document(today.as_deref(), document, walk.names)?,
        };
        is_single |= today
            .as_ref()
            .and_then(|today| today.get(prefix))
            .is_some_and(|entry| entry.is_value);
        let only = match &today {
            Some(today) if is_overview => Some(values_of(today, prefix, walk.names)),
            None if is_overview => {
                let hint = "give the path of a value that was in it";
                return Err(Problem::new(
                    "deleted-file",
                    "the file is deleted, so it has no values today",
                    hint,
                ));
            }
            _ => None,
        };
        let order = only.clone();
        if let Some(origin) = today.as_ref().and_then(|today| today.get(prefix)?.origin) {
            let [value, origin] = [prefix, origin].map(|path| walk.names.show(path).1);
            notes.push(format!(
                "{value} is written at {origin} and comes from there through an alias"
            ));
        }
        if let Some(today) = &today {
            notes.extend(explain_double_keys(today, prefix, walk.names));
        }
        for start in starts {
            walk.follow(file, start, prefix, only.clone());
        }
        walk.run()?;
        // the way back from today can miss a branch that had the value
        if is_past
            && walk.events.is_empty()
            && !walk.names.is_outdated
            && let Some(branch) = find_branch(&mut walk, &find, &files_of(&seen), &HashSet::new())?
        {
            notes.push(branch.explain());
            file = branch.file;
            for start in branch.starts {
                walk.follow(file, start, branch.path, None);
            }
            walk.run()?;
        }
        let mut report = Builder { walk: &walk, file }.report(prefix, is_overview, notes);
        report.is_single = is_single && !is_overview;
        report.has_other_place = !is_overview && !self.is_typed(&report.place, &wanted);
        if let Some(order) = order {
            sort_overview(&mut report.changes, &walk, &order);
        }
        if let Some(since) = since {
            report
                .changes
                .retain(|change| change.commit.as_ref().is_none_or(|commit| commit.time >= since));
        }
        if let Some(most) = request.most {
            keep_newest(&mut report.changes, most, is_overview);
        }
        report.notes.extend(explain_changes(&report));
        Ok(report)
    }
}

/// A branch with a value that did not come through its merge.
struct Branch {
    path: PathId,
    is_value: bool,
    file: FileId,
    /// The commits from which the value is followed back.
    starts: Vec<CommitId>,
    /// The merges that did not take it over.
    merges: Vec<String>,
}

/// Finds a path in a version.
type Find<'all> = &'all dyn Fn(&Snapshot, &mut Names) -> Option<PathId>;

type Versions = HashSet<(FileId, CommitId)>;

fn files_of(versions: &Versions) -> BTreeSet<FileId> {
    versions.iter().map(|(file, _)| *file).collect()
}

/// The path in the newest version that has it, and whether it is a single value there. All versions that were looked at
/// are added to the ones that were seen.
fn find_in_the_past(
    walk: &mut Walk,
    file: FileId,
    starts: &[CommitId],
    find: Find,
    seen: &mut Versions,
) -> Result<Option<(PathId, bool)>> {
    let mut open: VecDeque<_> = starts.iter().map(|commit| (file, *commit)).collect();
    while let Some((file, commit)) = open.pop_front() {
        if !seen.insert((file, commit)) {
            continue;
        }
        if let Version::Readable(snapshot) = walk.version(file, commit)?
            && let Some(path) = find(&snapshot, walk.names)
        {
            return Ok(Some((path, snapshot.get(path).is_some_and(|entry| entry.is_value))));
        }
        open.extend(walk.before_everywhere(file, commit)?);
        walk.forget(file, commit);
    }
    Ok(None)
}

/// The newest version with a value that was only on a branch, without the versions that were seen. Git leaves such a branch
/// out if the merge took nothing of it.
fn find_branch(walk: &mut Walk, find: Find, files: &BTreeSet<FileId>, seen: &Versions) -> Result<Option<Branch>> {
    for file in files {
        let mut followers: HashMap<CommitId, Vec<CommitId>> = HashMap::new();
        for (commit, parents) in walk.repository.all_commits(*file)? {
            if !seen.contains(&(*file, commit))
                && let Version::Readable(snapshot) = walk.version(*file, commit)?
                && let Some(path) = find(&snapshot, walk.names)
            {
                let is_value = snapshot.get(path).is_some_and(|entry| entry.is_value);
                let (starts, merges) =
                    Branch::starts(walk, *file, commit, followers.remove(&commit).unwrap_or_default())?;
                return Ok(Some(Branch {
                    path,
                    is_value,
                    file: *file,
                    starts,
                    merges,
                }));
            }
            walk.forget(*file, commit);
            for parent in parents {
                followers.entry(parent).or_default().push(commit);
            }
        }
    }
    Ok(None)
}

impl Branch {
    /// From the last commit that has the value and the ones after it: the commits that removed it, and the merges that left
    /// it out.
    fn starts(
        walk: &mut Walk,
        file: FileId,
        last: CommitId,
        followers: Vec<CommitId>,
    ) -> Result<(Vec<CommitId>, Vec<String>)> {
        let (mut starts, mut merges) = (Vec::new(), Vec::new());
        for follower in followers {
            if walk.repository.raw_commit(follower)?.parents.len() > 1 {
                merges.push(walk.repository.id(follower).to_string());
            } else if matches!(walk.version(file, follower)?, Version::Readable(_) | Version::Absent) {
                starts.extend(walk.repository.newest(file, follower)?);
            }
        }
        if starts.is_empty() {
            starts.extend(walk.repository.newest(file, last)?);
        } else {
            merges.clear();
        }
        Ok((starts, merges))
    }

    fn explain(&self) -> String {
        let merges: Vec<_> = self.merges.iter().map(|id| report::short_id(id)).collect();
        if merges.is_empty() {
            "this was only on a branch, and it was gone before the branch was merged".into()
        } else {
            format!(
                "this was only on a branch, and the merge {} did not take it over",
                merges.join(", ")
            )
        }
    }
}

/// Says which keys are there twice in what was asked for.
fn explain_double_keys(today: &Snapshot, prefix: PathId, names: &Names) -> Option<String> {
    let double = today
        .entries()
        .iter()
        .filter_map(|entry| match names.last_step(entry.path) {
            Some(Step::Again(_)) => names.parent(entry.path),
            _ => None,
        });
    let asked = double.filter(|path| names.contains(prefix, *path) || names.contains(*path, prefix));
    let keys: BTreeSet<_> = asked.map(|path| names.show(path).1).collect();
    let shown = list_some(keys.iter().cloned(), "keys")?;
    Some(format!(
        "of a key that is there twice the last one counts, as for most programs: {shown}"
    ))
}

/// The first few names, and how many more there are.
fn list_some(all: impl ExactSizeIterator<Item = String>, word: &str) -> Option<String> {
    const MOST_SHOWN: usize = 3;
    let left = all.len().saturating_sub(MOST_SHOWN);
    let shown = all.take(MOST_SHOWN).collect::<Vec<_>>().join(", ");
    match (shown.is_empty(), left) {
        (true, _) => None,
        (_, 0) => Some(shown),
        _ => Some(format!("{shown} and {left} more {word}")),
    }
}

/// The values of a document that are written there, without what comes through an alias.
fn values_of(today: &Snapshot, prefix: PathId, names: &Names) -> Vec<PathId> {
    let mut values: Vec<_> = today
        .below(prefix, names)
        .filter(|entry| entry.is_value && entry.origin.is_none())
        .collect();
    values.sort_by_key(|entry| entry.span.start);
    values.into_iter().map(|entry| entry.path).collect()
}

fn no_readable_version(walk: &Walk) -> Problem {
    if !walk.missing.is_empty() {
        return Problem::new(
            "missing-content",
            "this copy of the repository does not have the content of the file",
            "git fetch --refetch gets it, or use a full copy",
        );
    }
    let count = walk.skipped.len();
    let reason = walk.skipped.values().next().cloned().unwrap_or_default();
    let message = format!("none of the {count} versions can be read as YAML: {reason}");
    Problem::new("unreadable", message, "")
}

/// Turns what the walk has found into a report.
struct Builder<'all, 'run> {
    walk: &'all Walk<'run>,
    file: FileId,
}

impl Builder<'_, '_> {
    fn place(&self, file: FileId, path: PathId) -> Place {
        let (document, path) = self.walk.names.show(path);
        Place {
            file: self.walk.repository.name(file).to_string(),
            document,
            path,
        }
    }

    fn guess(&self, before: &Before) -> Guess {
        Guess {
            place: self.place(before.file, before.path),
            matching: before.matching,
        }
    }

    fn commit(&self, file: FileId, commit: repository::CommitId) -> Option<Rc<Commit>> {
        let is_committed = commit != NOT_COMMITTED;
        is_committed.then(|| self.walk.repository.commit(file, commit))?
    }

    /// The commit of an event. The file of a removed value can be another one than the file that is followed.
    fn commit_of(&self, event: &Event) -> Option<Rc<Commit>> {
        self.commit(event.seen_in, event.commit)
    }

    fn change(&self, event: &Event, is_overview: bool) -> Change {
        let (file, path) = match event.today.filter(|_| is_overview) {
            Some(today) => (self.file, today),
            None => (event.file, event.path),
        };
        Change {
            commit: self.commit_of(event),
            kind: event.kind,
            place: self.place(file, path),
            old: event.old.clone(),
            new: event.new.clone(),
            from: event.before.as_ref().map(|before| self.guess(before)),
            to: event.after.as_ref().map(|after| self.guess(after)),
        }
    }

    fn report(&self, prefix: PathId, is_overview: bool, mut notes: Vec<String>) -> Report {
        let walk = self.walk;
        // a removed value is only looked at in the overview to know whether another one came back
        let is_listed = |event: &&Event| !is_overview || event.kind != ChangeKind::Removed;
        let events: Vec<_> = walk.events.iter().filter(is_listed).collect();
        let changes: Vec<_> = events.iter().map(|event| self.change(event, is_overview)).collect();
        let skipped = walk.skipped.iter();
        let skipped: Vec<_> = skipped
            .map(|((file, commit), reason)| (self.commit(*file, *commit), reason.clone()))
            .collect();
        let is_end = |event: &&&Event| event.kind == ChangeKind::Present && walk.repository.has_end_at(event.commit);
        let present = events.iter().filter(is_end);
        let mut ends: Vec<Rc<Commit>> = Vec::new();
        for commit in present.filter_map(|event| self.commit_of(event)) {
            if !ends.contains(&commit) {
                ends.push(commit);
            }
        }
        let mut lists = BTreeSet::new();
        for path in events.iter().map(|event| event.path).chain([prefix]) {
            for above in walk.names.upwards(path) {
                if let (Some(Step::Number(_)), Some(list)) = (walk.names.last_step(above), walk.names.parent(above)) {
                    lists.insert(walk.names.show(list).1);
                }
            }
        }
        notes.extend(explain_numbers(&lists));
        if walk.has_open_aliases {
            notes.push("the aliases would write out far too much, so they were not followed".into());
        }
        if walk.is_stopped {
            notes.push("the history goes back and forth too often to be followed to its end".into());
        }
        if !walk.missing.is_empty() {
            let count = walk.missing.len();
            let versions = if count == 1 {
                "1 older version is"
            } else {
                &format!("{count} older versions are")
            };
            notes.push(format!(
                "{versions} not in this copy of the repository, so the history ends there: use a full copy"
            ));
        }
        Report {
            place: self.place(self.file, prefix),
            is_overview,
            is_single: false,
            has_other_place: false,
            changes,
            skipped,
            ends,
            notes,
        }
    }
}

fn explain_numbers(lists: &BTreeSet<String>) -> Option<String> {
    let name = |list: &String| match list.as_str() {
        "" => "the list at the top".to_string(),
        list => list.to_string(),
    };
    let shown = list_some(lists.iter().map(name), "lists")?;
    Some(format!(
        "entries without name or id are known by their number, so a new entry before them looks like a change: {shown}"
    ))
}

/// Sentences for the changes that are really listed.
fn explain_changes(report: &Report) -> Vec<String> {
    let mut notes = Vec::new();
    let short = |commit: &Option<Rc<Commit>>| match commit {
        Some(commit) => report::short_id(&commit.id).to_string(),
        None => "the file on the disk".into(),
    };
    if !report.skipped.is_empty() {
        const MOST_SHOWN: usize = 3;
        let shown: Vec<_> = report
            .skipped
            .iter()
            .take(MOST_SHOWN)
            .map(|(commit, _)| short(commit))
            .collect();
        let more = if report.skipped.len() > MOST_SHOWN { ", ..." } else { "" };
        let what = match report.skipped.len() {
            1 => "1 version is not valid YAML and was".to_string(),
            count => format!("{count} versions are not valid YAML and were"),
        };
        notes.push(format!(
            "{what} skipped, a change in it is listed at the next one: {}{more}",
            shown.join(", ")
        ));
    }
    if !report.ends.is_empty() {
        let ends: Vec<_> = report.ends.iter().map(|commit| report::short_id(&commit.id)).collect();
        notes.push(format!(
            "this copy of the repository does not have all commits, its history ends at {}: git fetch --unshallow gets the rest",
            ends.join(", ")
        ));
    }
    notes
}

/// The commits in the order in which they are listed, each with its number.
fn number_commits(changes: &[Change]) -> HashMap<Option<String>, usize> {
    let mut numbers = HashMap::new();
    for change in changes {
        let number = numbers.len();
        numbers.entry(id_of(change)).or_insert(number);
    }
    numbers
}

fn id_of(change: &Change) -> Option<String> {
    change.commit.as_ref().map(|commit| commit.id.clone())
}

/// The newest change first, and the order of the file within a commit.
fn sort_overview(changes: &mut [Change], walk: &Walk, order: &[PathId]) {
    let order = order.iter().enumerate();
    let places: HashMap<_, _> = order.map(|(number, path)| (walk.names.show(*path), number)).collect();
    let numbers = number_commits(changes);
    changes.sort_by_cached_key(|change| {
        let place = (change.place.document.clone(), change.place.path.clone());
        (numbers.get(&id_of(change)).copied(), places.get(&place).copied())
    });
}

/// The changes of the newest commits, or the first values of the overview.
fn keep_newest(changes: &mut Vec<Change>, most: usize, is_overview: bool) {
    if is_overview {
        changes.truncate(most);
        return;
    }
    let numbers = number_commits(changes);
    changes.retain(|change| numbers.get(&id_of(change)).is_some_and(|number| *number < most));
}
