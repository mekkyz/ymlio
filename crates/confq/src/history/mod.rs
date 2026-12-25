//! The history of one value from git. Versions are compared place by place, so sorting or indenting does not count as a change.

mod address;
mod git;
mod graph;
mod lines;
mod names;
mod numbering;
mod origin;
mod past;
mod report;
mod repository;
mod since;
mod snapshot;
mod walk;

use address::Address;
use confq_core::text::excerpt;
use confq_core::{Json, Problem, Result, Settings};
use names::{Names, PathId, Step, Wanted};
use past::{Past, Start};
use repository::{CommitId, FileId, NOT_COMMITTED, Repository, Version, language_of, short_id};
use snapshot::{Reading, Snapshot};
use std::collections::{BTreeSet, HashMap};
use std::hash::RandomState;
use std::rc::Rc;
use walk::{Aim, Before, End, Event, LeftOut, Walk};

pub(crate) use git::{find_program, git_stopped};
pub(crate) use names::has_key_number;
pub use origin::{Match, Rule};
pub use report::{Layout, to_json, to_text};
pub use repository::Commit;
pub use since::UnclearTime;
pub use walk::{ChangeKind, Piece};

/// A question for [`history`].
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Request {
    /// The file, or `FILE:LINE` or `FILE:LINE:COLUMN` for the value there.
    pub file: String,
    /// The path, such as `containers[name=web].image`. Without it and without a line every value is listed.
    pub path: Option<String>,
    /// The document if the file has several: its number or its name such as `Deployment/web`.
    pub document: Option<String>,
    /// Only changes since this time, as git understands it, such as `2 weeks ago`.
    pub since: Option<String>,
    /// Only the newest commits, this many. Without a path: this many values.
    pub most: Option<usize>,
    /// Also list commits that only changed a comment.
    pub has_comments: bool,
    /// Keep the lines of each change.
    pub has_lines: bool,
    /// Only name the paths, because a value could be a password.
    pub hides_values: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Place {
    /// The file, relative to the top of the repository.
    pub file: String,
    /// The document if the file has several.
    pub document: Option<String>,
    /// The path of the value, empty for the whole file or document.
    pub path: String,
}

/// The other place of a renamed, moved or copied value, and the reason for the guess.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Guess {
    pub place: Place,
    pub matching: Match,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Change {
    /// The commit, `None` for a change that is not committed yet.
    pub commit: Option<Rc<Commit>>,
    pub kind: ChangeKind,
    /// Where the value was in this commit.
    pub place: Place,
    pub old: Option<Piece>,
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
    /// What the skipped versions should have been, `YAML` or `TOML`.
    pub skipped_language: &'static str,
    /// The oldest commits of a shallow copy, if its history ends at them.
    pub ends: Vec<Rc<Commit>>,
    /// Notes for people, in whole sentences.
    pub notes: Vec<String>,
    /// How many values were removed since the time, only for the list of all values.
    pub removed: usize,
    /// Only the paths are shown.
    pub hides_values: bool,
    /// Set if the time that was asked for could be meant in another way.
    pub unclear_time: Option<UnclearTime>,
}

impl Report {
    /// True if a value is from a file with passwords, such as `.env`.
    pub fn has_hidden_values(&self) -> bool {
        let mut pieces = self.changes.iter().flat_map(|change| [&change.old, &change.new]);
        pieces.any(|piece| piece.as_ref().is_some_and(|piece| piece.is_hidden))
    }
}

pub fn history(request: &Request) -> Result<Report> {
    let hasher = RandomState::new();
    let mut names = Names::new();
    let address = Address::read(&request.file)?;
    let reading = Reading {
        has_comments: request.has_comments,
        json: Json::of_name(&address.file.to_string_lossy()),
        hasher: &hasher,
    };
    if address.line.is_some() && request.path.is_some() {
        return Err(Problem::new(
            "two-places",
            "use a line or a path, not both",
            "leave the line or the path out",
        ));
    }
    if request.most == Some(0) {
        let message = "the number must be at least 1, with 0 nothing is left to show";
        return Err(Problem::new("wrong-number", message, "leave it out to see everything"));
    }
    let mut repository = Repository::open(&address.file)?;
    let (since, unclear_time) = match &request.since {
        Some(since) => repository
            .read_time(since)
            .map(|(time, unclear)| (Some(time), unclear))?,
        None => (None, None),
    };
    let name = address.name_in(&repository.prefix)?;
    let file = repository.add_file(&name);
    let head = repository.head();
    let Some(newest) = repository.newest(file, head)? else {
        let similar = repository.files_called(&name)?;
        return Err(address.unknown_to_git(&repository.prefix, &similar));
    };
    let question = Question {
        request,
        address: &address,
        since,
        unclear_time,
        file,
        newest,
        disk: address.content()?,
    };
    // an older version can show that list entries have names, then everything is read again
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

/// Only a history that was made for it needs more.
const MOST_ATTEMPTS: usize = 20;

struct Question<'all> {
    request: &'all Request,
    address: &'all Address,
    since: Option<i64>,
    unclear_time: Option<UnclearTime>,
    file: FileId,
    newest: CommitId,
    disk: Option<Vec<u8>>,
}

impl Question<'_> {
    /// In any spelling.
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
            ..
        } = self;
        let (file, since) = (*file, *since);
        let start = if let Some(content) = disk {
            repository.add_disk(file, content.clone(), names, reading)?;
            NOT_COMMITTED
        } else {
            *newest
        };
        let is_overview = request.path.is_none() && address.line.is_none();
        let aim = if is_overview { Aim::LastChange } else { Aim::Everything };
        let mut walk = Walk::new(repository, names, reading, aim, request.has_lines);
        walk.end = End {
            since,
            most: request.most,
            only_changes: false,
        };
        if let Some((line, _)) = address.line
            && let Version::Unreadable(reason) = walk.version(file, start)?
        {
            let message = format!("the value on line {line} is not known, because the file has a mistake: {reason}");
            return Err(Problem::new("unreadable", message, "repair it first, or give a path"));
        }
        let (versions, _) = walk.readable(file, vec![start])?;
        if versions.is_empty() {
            return Err(no_readable_version(&walk));
        }
        let mut is_single = false;
        let mut name_after = None;
        let mut notes = Vec::new();
        let mut starts: Vec<_> = versions.iter().map(|(commit, _)| Start::At((file, *commit))).collect();
        let today = versions.into_iter().find_map(|(_, version)| version.readable());
        walk.hides_values = today.as_ref().is_some_and(|today| today.hides_values());
        let document = request.document.as_deref();
        let typed = request.path.as_deref().unwrap_or_default();
        let wanted = names::read_path(typed)?;
        let prefix = match (&request.path, address.line, &today) {
            (Some(_), _, _) => {
                let found = match &today {
                    Some(today) => address::find_path(today, &wanted, document, walk.names),
                    None => Err(past::explain_deleted(&mut walk, file, typed, &wanted, document)?),
                };
                match found {
                    Ok(path) => path,
                    Err(problem) if problem.code == "several-documents" => return Err(problem),
                    Err(problem) => {
                        let past = self.find_gone(&mut walk, today.as_deref(), start, &wanted, problem.clone())?;
                        if let Some(start) = past.start {
                            let (Start::At((file, commit)) | Start::Merge((file, commit))) = start;
                            name_after = walk.name_after(file, commit, past.path)?;
                            if name_after.is_none() {
                                return Err(problem);
                            }
                            starts = vec![start];
                            notes.extend(past.note);
                        }
                        is_single = past.is_value;
                        past.path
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
            notes.extend(explain_double_names(today, prefix, walk.names).filter(|_| !is_overview));
        }
        let followed = name_after.unwrap_or(prefix);
        for start in starts {
            match start {
                Start::At((file, commit)) => walk.follow(file, commit, followed, only.clone(), today.as_deref()),
                Start::Merge((file, merge)) => walk.follow_left_out(file, merge, prefix)?,
            }
        }
        walk.run()?;
        let mut report = Builder {
            hides_values: request.hides_values,
            walk: &walk,
            file,
            today: today.as_deref(),
        }
        .report(prefix, is_overview, notes);
        report.unclear_time.clone_from(&self.unclear_time);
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
        if let (true, Some(since)) = (is_overview, since) {
            let mut walk = Walk::new(repository, names, reading, Aim::Everything, false);
            report.removed = count_removed(&mut walk, file, start, prefix, since)?;
        }
        Ok(report)
    }

    /// Looks in older versions. `problem` says why the value is not there today.
    fn find_gone(
        &self,
        walk: &mut Walk,
        today: Option<&Snapshot>,
        start: CommitId,
        wanted: &[Wanted],
        problem: Problem,
    ) -> Result<Past> {
        let document = self.request.document.as_deref();
        // git lists only one of the lines on which a file was deleted
        let start = if today.is_some() { start } else { walk.repository.head() };
        let find = |snapshot: &Snapshot, names: &mut Names| address::find_path(snapshot, wanted, document, names).ok();
        if let Some(mut past) = past::find(walk, self.file, start, &find)? {
            let path = past.path;
            if today.is_some_and(|today| today.has(path)) {
                past.start = None;
            } else if wanted.iter().any(Wanted::is_number) {
                // a number can mean another entry in each version
                let has_path = |snapshot: &Snapshot, _: &mut Names| snapshot.has(path).then_some(path);
                past = past::find(walk, self.file, start, &has_path)?.unwrap_or(past);
            }
            return Ok(past);
        }
        let without = without_merge_keys(wanted);
        if without.len() < wanted.len() {
            let find =
                |snapshot: &Snapshot, names: &mut Names| address::find_path(snapshot, &without, document, names).ok();
            if let Some(past) = past::find(walk, self.file, start, &find)? {
                return Err(explain_merge_key(&walk.names.show(past.path).1));
            }
        }
        Err(problem)
    }
}

fn count_removed(walk: &mut Walk, file: FileId, start: CommitId, prefix: PathId, since: i64) -> Result<usize> {
    walk.end = End {
        since: Some(since),
        most: None,
        only_changes: true,
    };
    walk.follow(file, start, prefix, None, None);
    walk.run()?;
    let removed = walk.events.iter().filter(|event| event.kind == ChangeKind::Removed);
    let removed = removed.filter(|event| {
        let commit = walk.repository.commit(event.seen_in, event.commit);
        event.commit == NOT_COMMITTED || commit.is_some_and(|commit| commit.time >= since)
    });
    Ok(removed
        .filter_map(|event| event.old.as_ref())
        .map(|old| old.values)
        .sum())
}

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
    if today.settings().is_some() {
        return Some(format!(
            "a key and a section have the same name, the key is the one with \"(key number 1)\": {shown}"
        ));
    }
    Some(format!(
        "of a key that appears twice, the last one counts, as for most programs: {shown}"
    ))
}

fn explain_double_names(today: &Snapshot, prefix: PathId, names: &Names) -> Option<String> {
    let (named, others) = names
        .upwards(prefix)
        .find_map(|path| Some((path, today.doubles_of(path)?)))?;
    let list = names.show(names.parent(named)?).1;
    let around = if list.is_empty() { "the list at the top" } else { &list };
    let name = match names.last_step(named)? {
        Step::Entry(_, name) => names.text(name),
        _ => return None,
    };
    let count = others.len() + 1;
    let this = format!("{list}[{}]", today.get(named)?.position);
    let is_or_are = if others.len() == 1 {
        "other one is"
    } else {
        "others are"
    };
    let others = list_some(others.iter().map(|path| names.show(*path).1), "entries")?;
    Some(format!(
        "{count} entries of {around} are called {name}: this is {this}, the {is_or_are} {others}"
    ))
}

/// What comes through a merge key has the same path as if it were written directly, without `<<`.
fn without_merge_keys(wanted: &[Wanted]) -> Vec<Wanted> {
    let is_merge_key = |wanted: Option<&Wanted>| matches!(wanted, Some(Wanted::Key(key)) if key == "<<");
    let mut found = Vec::new();
    for (number, step) in wanted.iter().enumerate() {
        let before = number.checked_sub(1).and_then(|before| wanted.get(before));
        // the sources of a merge key can be a list
        if !is_merge_key(Some(step)) && !(is_merge_key(before) && step.is_number()) {
            found.push(step.clone());
        }
    }
    found
}

fn explain_merge_key(path: &str) -> Problem {
    let message = "a value that comes through << has a path without it";
    Problem::new("merge-key", message, format!("did you mean {path}"))
}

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

/// The values of a document that are written there. An alias is one of them, what comes through it is not.
fn values_of(today: &Snapshot, prefix: PathId, names: &Names) -> Vec<PathId> {
    let values = today.below(prefix, names);
    let aliases = today.aliases().filter(|entry| names.contains(prefix, entry.path));
    let mut values: Vec<_> = values
        .filter(|entry| entry.is_value && entry.origin.is_none())
        .chain(aliases)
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
    let language = skipped_language(walk);
    let message = format!("none of the {count} versions can be read as {language}: {reason}");
    Problem::new("unreadable", message, "")
}

fn skipped_language(walk: &Walk) -> &'static str {
    let language = |(file, _): &(FileId, CommitId)| language_of(walk.repository.name(*file));
    let languages: BTreeSet<_> = walk.skipped.keys().map(language).collect();
    match (languages.first(), languages.len()) {
        (Some(language), 1) => language,
        (None, _) => "YAML",
        _ if languages.contains(".env") => "YAML or .env",
        _ if languages.contains("INI") => "YAML or INI",
        _ => "YAML or TOML",
    }
}

struct Builder<'all, 'run> {
    walk: &'all Walk<'run>,
    file: FileId,
    hides_values: bool,
    today: Option<&'all Snapshot>,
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
            place: self.place(before.file, before.shown),
            matching: before.matching,
        }
    }

    fn commit(&self, file: FileId, commit: CommitId) -> Option<Rc<Commit>> {
        let is_committed = commit != NOT_COMMITTED;
        is_committed.then(|| self.walk.repository.commit(file, commit))?
    }

    fn commit_of(&self, event: &Event) -> Option<Rc<Commit>> {
        self.commit(event.seen_in, event.commit)
    }

    fn change(&self, event: &Event, is_overview: bool) -> Change {
        let (file, path) = match event.today.filter(|_| is_overview) {
            Some(today) => (self.file, today),
            None => (event.file, event.shown),
        };
        Change {
            commit: self.commit_of(event),
            kind: event.kind,
            place: self.place(file, path),
            old: event.old.clone(),
            new: match event.today.filter(|_| is_overview) {
                Some(today) => self.piece_of_today(event, today),
                None => event.new.clone(),
            },
            from: event.before.as_ref().map(|before| self.guess(before)),
            to: event.after.as_ref().map(|after| self.guess(after)),
        }
    }

    fn explain_left_out(&self) -> Vec<String> {
        const MOST_SHOWN: usize = 3;
        let is_late = |one: &&LeftOut| {
            let commit = self.walk.repository.commit(one.file, one.merge);
            let since = self.walk.end.since;
            since.is_none_or(|since| commit.is_some_and(|commit| commit.time >= since))
        };
        let mut merges: Vec<(&LeftOut, BTreeSet<String>)> = Vec::new();
        for one in self.walk.left_out.iter().filter(is_late) {
            let settings = Settings::of_name(self.walk.repository.name(one.file));
            let is_hidden = settings.is_some_and(Settings::has_passwords);
            let value = excerpt(&one.value);
            let is_hidden = is_hidden || self.hides_values;
            let value = match one.path.map(|path| self.walk.names.show(path).1) {
                Some(path) if !is_hidden => format!("{path} {value}"),
                Some(path) if self.hides_values => path,
                Some(path) => format!("another value of {path}"),
                None if !is_hidden => value,
                None => "another value".into(),
            };
            let is_same = |(other, _): &&mut (&LeftOut, _)| (other.merge, other.was_live) == (one.merge, one.was_live);
            match merges.iter_mut().find(is_same) {
                Some((_, values)) => {
                    values.insert(value);
                }
                None => merges.push((one, BTreeSet::from([value]))),
            }
        }
        let shown = merges.iter().take(MOST_SHOWN).filter_map(|(one, values)| {
            let merge = self.walk.repository.short_id(one.merge);
            let shown = list_some(values.iter().cloned(), "values")?;
            Some(if one.was_live {
                let what = if values.len() == 1 { "value" } else { "values" };
                format!("the main line had {shown} until the merge {merge}, which took the {what} of its other side")
            } else {
                format!("the merge {merge} did not take over {shown} from its other side")
            })
        });
        let mut notes: Vec<_> = shown.collect();
        let left = merges.len().saturating_sub(MOST_SHOWN);
        if left > 0 {
            notes.push(format!("{left} more merges did not take over a value"));
        }
        notes
    }

    /// The value as the file has it now, with the lines that the commit changed.
    fn piece_of_today(&self, event: &Event, path: PathId) -> Option<Piece> {
        let then = event.new.as_ref()?;
        let now = self.today.and_then(|today| Some((today, today.get(path)?)));
        Some(now.map_or(then.clone(), |(today, entry)| Piece {
            lines: then.lines.clone(),
            ..self.walk.piece(today, entry)
        }))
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
        for event in events.iter().filter(|event| event.list.is_some()) {
            let numbered = |today: PathId| walk.names.upwards(today).find(|above| walk.names.is_numbered(*above));
            let list = match event.today {
                Some(today) => numbered(today).and_then(|entry| walk.names.parent(entry)),
                None => event.list,
            };
            lists.extend(list.map(|list| walk.names.show(list).1));
        }
        notes.extend(explain_numbers(&lists));
        notes.extend(self.explain_left_out());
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
            hides_values: self.hides_values,
            place: self.place(self.file, prefix),
            is_overview,
            is_single: false,
            has_other_place: false,
            changes,
            skipped,
            skipped_language: skipped_language(walk),
            ends,
            notes,
            removed: 0,
            unclear_time: None,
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
        "entries without name or id are known by their contents, and by their place in the list if these are new: {shown}"
    ))
}

fn explain_changes(report: &Report) -> Vec<String> {
    let mut notes = Vec::new();
    let short = |commit: &Option<Rc<Commit>>| match commit {
        Some(commit) => short_id(&commit.id).to_string(),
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
        let language = report.skipped_language;
        let what = match report.skipped.len() {
            1 => format!("1 version is not valid {language} and was"),
            count => format!("{count} versions are not valid {language} and were"),
        };
        notes.push(format!(
            "{what} skipped, a change in it is listed at the next one: {}{more}",
            shown.join(", ")
        ));
    }
    if !report.ends.is_empty() {
        let ends: Vec<_> = report.ends.iter().map(|commit| short_id(&commit.id)).collect();
        notes.push(format!(
            "this copy of the repository does not have all commits, its history ends at {}: git fetch --unshallow gets the rest",
            ends.join(", ")
        ));
    }
    notes
}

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
