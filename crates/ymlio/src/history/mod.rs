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
use names::{Names, PathId, Step};
use repository::{FileId, NOT_COMMITTED, Repository, Version, read_content};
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
    let disk = address.content()?;
    let start = if let Some(content) = disk {
        repository.add_disk(file, read_content(content, &mut names, reading))?;
        NOT_COMMITTED
    } else {
        newest
    };
    let is_overview = request.path.is_none() && address.line.is_none();
    let aim = if is_overview { Aim::LastChange } else { Aim::Everything };
    let mut walk = Walk::new(&mut repository, &mut names, reading, aim, request.has_lines);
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
    let today = versions.iter().find_map(|(_, version)| match version {
        Version::Readable(snapshot) => Some(Rc::clone(snapshot)),
        _ => None,
    });
    let document = request.document.as_deref();
    let prefix = match (&request.path, address.line, &today) {
        (Some(path), _, _) => {
            let wanted = names::read_path(path)?;
            let found = match &today {
                Some(today) => address::find_path(today, &wanted, document, walk.names),
                None => Err(Problem::new("no-such-key", "the file is deleted", "")),
            };
            match found {
                Ok(path) => path,
                Err(problem) if problem.code == "several-documents" => return Err(problem),
                Err(problem) => {
                    let past = find_in_the_past(&mut walk, file, &versions, &wanted, document)?;
                    let (path, is_value) = past.ok_or(problem)?;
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
    let mut notes = Vec::new();
    if let Some(origin) = today.as_ref().and_then(|today| today.get(prefix)?.origin) {
        let [value, origin] = [prefix, origin].map(|path| walk.names.show(path).1);
        notes.push(format!(
            "{value} is written at {origin} and comes from there through an alias"
        ));
    }
    for (commit, _) in &versions {
        walk.follow(file, *commit, prefix, only.clone());
    }
    walk.run()?;
    let mut report = Builder { walk: &walk, file }.report(prefix, is_overview, notes);
    report.is_single = is_single && !is_overview;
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

/// The path in the newest version that has it, for a value that is gone today, and whether it is a single value.
fn find_in_the_past(
    walk: &mut Walk,
    file: FileId,
    versions: &[(repository::CommitId, Version)],
    wanted: &[names::Wanted],
    document: Option<&str>,
) -> Result<Option<(PathId, bool)>> {
    let mut seen = HashSet::new();
    let mut open: VecDeque<_> = versions.iter().map(|(commit, _)| (file, *commit)).collect();
    while let Some((file, commit)) = open.pop_front() {
        if !seen.insert((file, commit)) {
            continue;
        }
        if let Version::Readable(snapshot) = walk.version(file, commit)?
            && let Ok(path) = address::find_path(&snapshot, wanted, document, walk.names)
        {
            return Ok(Some((path, snapshot.get(path).is_some_and(|entry| entry.is_value))));
        }
        open.extend(walk.before_everywhere(file, commit)?);
    }
    Ok(None)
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
        if !lists.is_empty() {
            notes.push(explain_numbers(&lists));
        }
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
            changes,
            skipped,
            ends,
            notes,
        }
    }
}

fn explain_numbers(lists: &BTreeSet<String>) -> String {
    const MOST_SHOWN: usize = 3;
    let name = |list: &String| {
        if list.is_empty() {
            "the list at the top".to_string()
        } else {
            list.clone()
        }
    };
    let mut shown = lists.iter().take(MOST_SHOWN).map(name).collect::<Vec<_>>().join(", ");
    if lists.len() > MOST_SHOWN {
        shown.push_str(&format!(" and {} more lists", lists.len() - MOST_SHOWN));
    }
    format!(
        "entries without name or id are known by their number, so a new entry before them looks like a change: {shown}"
    )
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
