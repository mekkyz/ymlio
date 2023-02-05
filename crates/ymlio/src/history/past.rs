//! A value that is gone today: where it was last, and which commit removed it.
//!
//! The main line counts first, that is the last commit and always the first parent before it. If the value was never there,
//! it was only on a branch. Such a branch is searched in the whole history, because git leaves out what a merge did not take.

use super::address::find_path;
use super::names::{Names, PathId, Wanted};
use super::repository::{CommitId, FileId, NOT_COMMITTED, Version};
use super::snapshot::Snapshot;
use super::walk::{OlderFile, Scene, Walk};
use std::collections::{HashMap, HashSet, VecDeque};
use ymlio_core::{Problem, Result};

/// Finds a path in a version.
pub(super) type Find<'all> = &'all dyn Fn(&Snapshot, &mut Names) -> Option<PathId>;

/// A place in the history of a file.
type At = (FileId, CommitId);

/// What a version shows of the value.
#[derive(Clone, Copy, Debug)]
enum Seen {
    With(Value),
    Without,
    /// The version cannot be read, so it says nothing.
    Nothing,
}

/// Looks for one value. Every content is read as YAML only once, also if many commits have it.
struct Looks<'all> {
    find: Find<'all>,
    seen: HashMap<String, Seen>,
}

impl<'all> Looks<'all> {
    fn new(find: Find<'all>) -> Looks<'all> {
        let seen = HashMap::new();
        Looks { find, seen }
    }

    fn look(&mut self, walk: &mut Walk, (file, commit): At) -> Result<Seen> {
        let id = match commit {
            NOT_COMMITTED => None,
            commit => walk.repository.content_id(file, commit)?,
        };
        if let Some(seen) = id.as_ref().and_then(|id| self.seen.get(id)) {
            return Ok(*seen);
        }
        let seen = match walk.version(file, commit)? {
            Version::Readable(snapshot) => self.look_into(walk, &snapshot),
            Version::Absent => Seen::Without,
            Version::Unreadable(_) | Version::Missing => Seen::Nothing,
        };
        walk.forget(file, commit);
        if let Some(id) = id {
            self.seen.insert(id, seen);
        }
        Ok(seen)
    }

    fn look_into(&self, walk: &mut Walk, snapshot: &Snapshot) -> Seen {
        let Some(path) = (self.find)(snapshot, walk.names) else {
            return Seen::Without;
        };
        let is_value = snapshot.get(path).is_some_and(|entry| entry.is_value);
        Seen::With(Value { path, is_value })
    }
}

/// Where the way back begins.
#[derive(Clone, Debug)]
pub(super) enum Start {
    /// At the commit that removed the value, or at the last one that had it.
    At(At),
    /// At a merge that left out what its first parent had.
    Merge(At),
}

/// A value of an older version.
#[derive(Clone, Debug)]
pub(super) struct Past {
    pub(super) path: PathId,
    /// It was one single value and no part with several ones.
    pub(super) is_value: bool,
    /// `None` if no version without the value is known.
    pub(super) start: Option<Start>,
    /// What else has to be said about it.
    pub(super) note: Option<String>,
}

/// The newest version with the value, and the commit after it that does not have it any more.
pub(super) fn find(walk: &mut Walk, file: FileId, start: CommitId, find: Find) -> Result<Option<Past>> {
    let looks = &mut Looks::new(find);
    let (last, before_file) = find_on_main_line(walk, (file, start), looks)?;
    if let Some(last) = last {
        return explain_main_line(walk, (file, start), last).map(Some);
    }
    let start = if start == NOT_COMMITTED {
        walk.repository.head()
    } else {
        start
    };
    let Some(removal) = find_removal(walk, (file, start), looks)? else {
        return Ok(None);
    };
    let mut was_on_main_line = false;
    if let Some(before_file) = before_file {
        // a side can know an older name of the file that the main line does not show
        for older in older_names(walk, (file, start), looks)? {
            if let (Some(last), _) = find_on_main_line(walk, (older, before_file), looks)? {
                if last.after.is_some() {
                    return explain_main_line(walk, (older, before_file), last).map(Some);
                }
                was_on_main_line = true;
            }
        }
    }
    Ok(Some(explain_side(walk, removal, was_on_main_line)))
}

/// Why a path leads to nothing if the file is deleted. Its last version says what could be meant.
pub(super) fn explain_deleted(
    walk: &mut Walk,
    file: FileId,
    typed: &str,
    wanted: &[Wanted],
    document: Option<&str>,
) -> Result<Problem> {
    let message = format!("the file is deleted, and no version of it has {typed}");
    let mut line = MainLine::new(walk, file, walk.repository.head())?;
    while let Some((file, commit)) = line.next(walk)? {
        let Version::Readable(snapshot) = walk.version(file, commit)? else {
            continue;
        };
        let hint = match find_path(&snapshot, wanted, document, walk.names) {
            Err(problem) => problem.hint,
            Ok(_) => String::new(),
        };
        let hint = match hint.strip_prefix("there is ") {
            Some(keys) => format!("the last version had {keys}"),
            None => hint,
        };
        return Ok(Problem::new("no-such-key", message, hint));
    }
    Ok(Problem::new("no-such-key", message, ""))
}

/// The last version of the main line with a value.
#[derive(Clone, Copy, Debug)]
struct Last {
    value: Value,
    /// The place right after it, which does not have the value.
    after: Option<At>,
}

/// Says who removed a value of the main line.
fn explain_main_line(walk: &mut Walk, newest: At, last: Last) -> Result<Past> {
    let Last { value, after } = last;
    let mut past = Past {
        path: value.path,
        is_value: value.is_value,
        start: after.map(Start::At),
        note: None,
    };
    let Some((file, commit)) = after else {
        return Ok(past);
    };
    if let Some(at) = find_where_part_came_from(walk, newest, (file, commit), value.path)? {
        past.start = Some(Start::At(at));
        return Ok(past);
    }
    let parents = walk.repository.raw_commit(commit)?.parents;
    let (Some(main), true) = (parents.first(), parents.len() > 1) else {
        return Ok(past);
    };
    let has_path = |snapshot: &Snapshot, _: &mut Names| snapshot.has(value.path).then_some(value.path);
    // a merge can have it from its other side that the value is gone
    if let Some(Removal::Commit(at, _)) = find_removal(walk, (file, commit), &mut Looks::new(&has_path))? {
        if was_there_again(walk, *main, at, value.path)? {
            past.note = Some(format!(
                "the main line had it until the merge {}, which did not take it over",
                walk.repository.short_id(commit)
            ));
        }
        past.start = Some(Start::At(at));
    } else {
        past.start = Some(Start::Merge((file, commit)));
    }
    Ok(past)
}

/// The value went away with the whole part around it, and a merge brought the part back. Then the side that it came from says
/// who removed the value.
fn find_where_part_came_from(walk: &mut Walk, newest: At, removed: At, path: PathId) -> Result<Option<At>> {
    let mut line = MainLine::new(walk, newest.0, newest.1)?;
    let mut part = None;
    let mut back = None;
    while let Some(at) = line.next(walk)? {
        let snapshot = match walk.version(at.0, at.1)? {
            Version::Readable(snapshot) => snapshot,
            Version::Absent => break,
            Version::Unreadable(_) | Version::Missing => continue,
        };
        // the innermost part that is there today
        let around = part.or_else(|| walk.names.upwards(path).skip(1).find(|above| snapshot.has(*above)));
        part = around;
        if at == removed || !around.is_some_and(|around| snapshot.has(around)) {
            break;
        }
        back = Some(at);
    }
    let (Some(part), Some((file, commit))) = (part, back) else {
        return Ok(None);
    };
    let has_part = |version: Version| matches!(version, Version::Readable(snapshot) if snapshot.has(part));
    if has_part(walk.version(removed.0, removed.1)?) {
        return Ok(None);
    }
    let has_path = |snapshot: &Snapshot, _: &mut Names| snapshot.has(path).then_some(path);
    for side in walk.repository.raw_commit(commit)?.parents.into_iter().skip(1) {
        if has_part(walk.version(file, side)?)
            && let Some(Removal::Commit(at, _)) = find_removal(walk, (file, side), &mut Looks::new(&has_path))?
        {
            return Ok(Some(at));
        }
    }
    Ok(None)
}

/// Says how a value went away on the side of a merge.
fn explain_side(walk: &Walk, removal: Removal, was_on_main_line: bool) -> Past {
    let (start, value, note) = match removal {
        Removal::Commit(at, value) => {
            let note = "this was only on a branch, and it was gone before the branch was merged";
            (at, value, (!was_on_main_line).then(|| note.to_string()))
        }
        Removal::LeftOut { last, value, merges } => {
            let merges: Vec<_> = merges.iter().map(|merge| walk.repository.short_id(*merge)).collect();
            let merges = merges.join(", ");
            let branch = if was_on_main_line {
                ""
            } else {
                "this was only on a branch, and "
            };
            let note = format!("{branch}the merge {merges} did not take it over");
            (last, value, Some(note))
        }
    };
    Past {
        path: value.path,
        is_value: value.is_value,
        start: Some(Start::At(start)),
        note,
    }
}

/// True if the main line had the value for another reason than the one that was removed: where both sides began, it was not
/// there.
fn was_there_again(walk: &mut Walk, main: CommitId, (file, commit): At, path: PathId) -> Result<bool> {
    for base in walk.repository.common_commits(main, commit)? {
        if let Version::Readable(snapshot) = walk.version(file, base)? {
            return Ok(!snapshot.has(path));
        }
    }
    Ok(false)
}

#[derive(Clone, Copy, Debug)]
struct Value {
    path: PathId,
    is_value: bool,
}

/// The newest version of the main line that has the value, and the commit before the file came to the main line.
fn find_on_main_line(walk: &mut Walk, start: At, looks: &mut Looks) -> Result<(Option<Last>, Option<CommitId>)> {
    let mut line = MainLine::new(walk, start.0, start.1)?;
    let mut after = None;
    while let Some(at) = line.next(walk)? {
        match looks.look(walk, at)? {
            Seen::With(value) => {
                if let Some((file, commit)) = after {
                    // from now on git knows what came before it
                    walk.repository.newest(file, commit)?;
                }
                return Ok((Some(Last { value, after }), line.before_file));
            }
            Seen::Without => after = Some(at),
            Seen::Nothing => {}
        }
    }
    Ok((None, line.before_file))
}

/// The versions of a file on the main line, also under its older names.
struct MainLine {
    file: FileId,
    commits: VecDeque<CommitId>,
    /// The commits since the file is there, the newest one first.
    since: Vec<CommitId>,
    /// The commit before the file came, if no older name is known.
    before_file: Option<CommitId>,
}

impl MainLine {
    fn new(walk: &mut Walk, file: FileId, start: CommitId) -> Result<MainLine> {
        let mut commits = VecDeque::new();
        let mut head = start;
        if start == NOT_COMMITTED {
            commits.push_back(start);
            head = walk.repository.head();
        }
        commits.extend(walk.repository.main_commits(file, head)?);
        Ok(MainLine {
            file,
            commits,
            since: Vec::new(),
            before_file: None,
        })
    }

    fn next(&mut self, walk: &mut Walk) -> Result<Option<At>> {
        let Some(commit) = self.commits.pop_front() else {
            return Ok(None);
        };
        let at = (self.file, commit);
        if commit == NOT_COMMITTED || walk.repository.has_file(self.file, commit)? {
            self.since.push(commit);
        } else {
            self.since.clear();
        }
        let is_first = match self.commits.front() {
            Some(before) => !walk.repository.has_file(self.file, *before)?,
            None => true,
        };
        if is_first {
            self.take_older_name(walk)?;
        }
        Ok(Some(at))
    }

    /// Goes on with the older name, if the file was renamed here.
    fn take_older_name(&mut self, walk: &mut Walk) -> Result<()> {
        // the oldest version that can be read is compared with the files that went away
        while let Some(commit) = self.since.pop() {
            let Version::Readable(snapshot) = walk.version(self.file, commit)? else {
                continue;
            };
            self.since.clear();
            let scene = Scene {
                commit,
                file: self.file,
                new: Some(snapshot),
            };
            let parent = walk.repository.raw_commit(commit)?.parents.first().copied();
            let Some(parent) = parent else {
                return Ok(());
            };
            if let Some(older) = walk.older_file(&scene, parent)? {
                self.commits = walk.repository.main_commits(older.file, older.before)?.into();
                self.file = older.file;
            } else {
                self.before_file = self.before_file.or(Some(parent));
            }
        }
        Ok(())
    }
}

/// How a value went away.
#[derive(Debug)]
enum Removal {
    /// All versions before this commit had it.
    Commit(At, Value),
    /// No commit removed it, but these merges have it only on one side. This was the last commit with it.
    LeftOut {
        last: At,
        value: Value,
        merges: Vec<CommitId>,
    },
}

/// A commit without the value, and what is known about the versions before it.
#[derive(Debug, Default)]
struct Without {
    /// So many versions before it are still to be read.
    open: usize,
    /// One of them does not have the value either.
    has_lack: bool,
    with: Vec<(At, Value)>,
}

/// Goes back through all versions without the value, on all sides of each merge, to the commit that removed it.
fn find_removal(walk: &mut Walk, start: At, looks: &mut Looks) -> Result<Option<Removal>> {
    let mut files = VecDeque::from([start]);
    let mut seen = HashSet::from([start.0]);
    let mut left_out = None;
    while let Some((file, start)) = files.pop_front() {
        let commits = walk.repository.all_commits(file, start)?;
        let mut wanted: HashSet<_> = commits.first().map(|(commit, _)| *commit).into_iter().collect();
        let mut without: HashMap<CommitId, Without> = HashMap::new();
        let mut followers: HashMap<CommitId, Vec<CommitId>> = HashMap::new();
        for (commit, parents) in &commits {
            if !wanted.contains(commit) {
                continue;
            }
            let mut after = followers.remove(commit).unwrap_or_default();
            let (value, is_known) = match looks.look(walk, (file, *commit))? {
                Seen::With(value) => (Some(value), true),
                Seen::Without => (None, true),
                Seen::Nothing => (None, false),
            };
            for follower in &after {
                let follower = without.entry(*follower).or_default();
                // a version that cannot be read is replaced by the ones before it
                follower.open = (follower.open + if is_known { 0 } else { parents.len() }).saturating_sub(1);
                follower.has_lack |= value.is_none() && (is_known || parents.is_empty());
                follower.with.extend(value.map(|value| ((file, *commit), value)));
            }
            if is_known && value.is_none() {
                let mut own = Without {
                    open: parents.len(),
                    ..Without::default()
                };
                // git leaves out a side of a merge that has nothing new
                let sides = walk.repository.raw_commit(*commit)?.parents;
                for side in sides.iter().filter(|_| sides.len() > parents.len().max(1)) {
                    own.has_lack |= matches!(looks.look(walk, (file, *side))?, Seen::Without);
                }
                for older in older_files(walk, (file, *commit), looks)? {
                    if let Seen::With(value) = looks.look_into(walk, &older.version) {
                        own.with.push(((older.file, older.commit), value));
                    } else {
                        own.has_lack = true;
                        files.extend(seen.insert(older.file).then_some((older.file, older.before)));
                    }
                }
                without.insert(*commit, own);
                after = vec![*commit];
            }
            if value.is_none() {
                for parent in parents {
                    wanted.insert(*parent);
                    followers.entry(*parent).or_default().extend(&after);
                }
            }
            for commit in &after {
                if let Some(Without {
                    open: 0,
                    has_lack: false,
                    with,
                }) = without.get(commit)
                    && let Some((_, value)) = with.first()
                {
                    walk.repository.newest(file, *commit)?;
                    return Ok(Some(Removal::Commit((file, *commit), *value)));
                }
            }
        }
        if left_out.is_none() {
            left_out = find_left_out(&commits, &without);
        }
    }
    if let Some(Removal::LeftOut { last: (file, last), .. }) = &left_out {
        walk.repository.newest(*file, *last)?;
    }
    Ok(left_out)
}

/// All names that a file had before, on every side of each merge.
fn older_names(walk: &mut Walk, start: At, looks: &mut Looks) -> Result<Vec<FileId>> {
    let mut open = VecDeque::from([start]);
    let mut names = vec![start.0];
    while let Some((file, start)) = open.pop_front() {
        for (commit, _) in walk.repository.all_commits(file, start)? {
            for older in older_files(walk, (file, commit), looks)? {
                if !names.contains(&older.file) {
                    names.push(older.file);
                    open.push_back((older.file, older.before));
                }
            }
        }
    }
    names.retain(|name| *name != start.0);
    Ok(names)
}

/// The files that had this content under another name before a commit.
fn older_files(walk: &mut Walk, (file, commit): At, looks: &mut Looks) -> Result<Vec<OlderFile>> {
    let mut found = Vec::new();
    if !walk.repository.has_file(file, commit)? {
        return Ok(found);
    }
    for parent in walk.repository.raw_commit(commit)?.parents {
        // a version that can be read has the same name, so there is no older one to look for
        let has_file = walk.repository.has_file(file, parent)?;
        if has_file && !matches!(looks.look(walk, (file, parent))?, Seen::Nothing) {
            continue;
        }
        let Version::Readable(snapshot) = walk.version(file, commit)? else {
            return Ok(found);
        };
        let new = Some(snapshot);
        found.extend(walk.older_file(&Scene { commit, file, new }, parent)?);
    }
    Ok(found)
}

/// The newest commit with the value that a merge did not take over.
fn find_left_out(commits: &[(CommitId, Vec<CommitId>)], without: &HashMap<CommitId, Without>) -> Option<Removal> {
    let mut merges = commits.iter().map(|(commit, _)| *commit);
    let (last, value) = merges.find_map(|merge| without.get(&merge)?.with.first().copied())?;
    let has_last = |merge: &CommitId| {
        let with = without.get(merge).map(|one| one.with.as_slice());
        with.unwrap_or_default().iter().any(|(at, _)| *at == last)
    };
    let merges = commits.iter().map(|(commit, _)| *commit).filter(has_last).collect();
    Some(Removal::LeftOut { last, value, merges })
}
