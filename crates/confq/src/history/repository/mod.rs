//! What the history needs from a repository: commits, the versions of a file, and which files a commit changed.

mod commits;
mod folders;

pub(super) use folders::distance;

use super::git::{Git, ObjectKind, Objects, existing_folder};
use super::names::Names;
use super::since::{UnclearTime, is_clear, written};
use super::snapshot::{Reading, Snapshot};
use confq_core::{Language, Problem, Result};
use folders::ChangedFile;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::rc::{Rc, Weak};

const MOST_RECENT: usize = 64;

/// A commit as git gives it, with the names from `.mailmap`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Commit {
    /// The whole id.
    pub id: String,
    /// The name of the author, `None` if the commit has none that git can read.
    pub author: Option<String>,
    pub email: Option<String>,
    /// When the change was written, with time and time zone, such as `2026-08-01T10:00:00+02:00`.
    pub date: Option<String>,
    /// When the commit was made, in the same form. After a rebase it is later.
    pub committed: Option<String>,
    /// The first line of the message.
    pub subject: String,
    /// On this computer, such as `2026-08-01 10:00`.
    pub(super) local: Option<String>,
    /// In seconds since 1970.
    pub(super) time: i64,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct CommitId(u32);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct FileId(u32);

/// Stands for the file on the disk.
pub(super) const NOT_COMMITTED: CommitId = CommitId(0);

/// A commit that changed the file, or a merge of two sides that both did.
#[derive(Clone, Debug)]
struct Node {
    commit: Rc<Commit>,
    parents: Vec<CommitId>,
    /// For each of them its place among the real parents, if git lists as many.
    places: Vec<usize>,
    listed: usize,
    order: Order,
    /// The time of the oldest commit before it.
    began: i64,
}

/// Children always come before their parents.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) struct Order {
    time: i64,
    rank: std::cmp::Reverse<u64>,
}

impl Order {
    pub(super) fn is_before(self, time: i64) -> bool {
        self.time < time
    }

    const FIRST: Order = Order {
        time: i64::MAX,
        rank: std::cmp::Reverse(0),
    };
}

#[derive(Debug, Default)]
struct FileHistory {
    nodes: HashMap<CommitId, Node>,
    /// The newest commit that changed the file, seen from another one.
    newest: HashMap<CommitId, Option<CommitId>>,
}

#[derive(Clone, Debug)]
pub(super) enum Version {
    Absent,
    Readable(Rc<Snapshot>),
    Unreadable(String),
    /// Git knows the file, but this copy does not have its content.
    Missing,
}

impl Version {
    pub(super) fn readable(self) -> Option<Rc<Snapshot>> {
        match self {
            Version::Readable(snapshot) => Some(snapshot),
            _ => None,
        }
    }
}

#[derive(Debug)]
struct Disk {
    content: Vec<u8>,
    version: Version,
    /// The id that git would give to this content.
    id: Option<String>,
}

#[derive(Debug)]
pub(super) struct Repository {
    git: Git,
    objects: Objects,
    head: CommitId,
    /// The folder of the file, relative to the top of the repository, with a `/` at its end.
    pub(super) prefix: String,
    /// Where this copy ends, if it does not have all commits.
    ends: HashSet<CommitId>,
    commits: HashMap<Rc<str>, CommitId>,
    commit_list: Vec<Rc<str>>,
    files: HashMap<Rc<str>, FileId>,
    file_list: Vec<(Rc<str>, FileHistory)>,
    /// By the id of the content and the language that its name tells.
    snapshots: HashMap<(String, Language), Weak<Snapshot>>,
    /// The last ones stay, because the next commit often asks for them again.
    recent: VecDeque<Rc<Snapshot>>,
    disk: Option<Disk>,
    ranks: u64,
    /// The last answer, because a commit is asked about several times.
    changed: Option<(CommitId, CommitId, Rc<[ChangedFile]>)>,
    /// Author and subject of merges that git does not list for a file.
    merges: HashMap<CommitId, Rc<Commit>>,
    content_ids: HashMap<(FileId, CommitId), Option<String>>,
    /// The last commit and always the first parent before it.
    main_line: Option<HashSet<CommitId>>,
}

/// For a message.
pub(super) fn language_of(name: &str) -> &'static str {
    match Language::of_name(name) {
        Language::Toml => "TOML",
        Language::Hcl(_) => "HCL",
        Language::Settings(settings) if settings.is_env() => ".env",
        Language::Settings(_) => "INI",
        Language::Yaml(_) => "YAML",
    }
}

/// The same for all names of YAML and JSON, because the whole history is read like the file of today then.
fn reader_of(name: &str) -> Language {
    match Language::of_name(name) {
        Language::Yaml(_) => Language::default(),
        other => other,
    }
}

impl Repository {
    /// The file may be deleted.
    pub(super) fn open(file: &Path) -> Result<Repository> {
        let folder = existing_folder(file);
        let git = Git::new(folder.clone())?;
        let wanted = [
            "rev-parse",
            "--is-shallow-repository",
            "--git-path",
            "shallow",
            "--show-prefix",
        ];
        let answer = git.run(&wanted)?;
        let mut lines = answer.lines();
        let (is_shallow, ends, prefix) = (lines.next(), lines.next(), lines.next().unwrap_or_default());
        let mut repository = Repository {
            objects: git.objects()?,
            git,
            head: NOT_COMMITTED,
            prefix: prefix.to_string(),
            ends: HashSet::new(),
            commits: HashMap::new(),
            commit_list: vec!["".into()],
            files: HashMap::new(),
            file_list: Vec::new(),
            snapshots: HashMap::new(),
            recent: VecDeque::new(),
            disk: None,
            ranks: 0,
            changed: None,
            merges: HashMap::new(),
            content_ids: HashMap::new(),
            main_line: None,
        };
        let Some(head) = repository.objects.read("HEAD^{commit}")? else {
            return Err(Problem::new(
                "no-commits",
                "the repository has no commits yet",
                "there is a history after the first commit",
            ));
        };
        repository.head = repository.add_commit(&head.id);
        if is_shallow == Some("true") {
            let ids = std::fs::read_to_string(folder.join(ends.unwrap_or_default())).unwrap_or_default();
            repository.ends = ids.lines().map(|id| repository.add_commit(id.trim())).collect();
        }
        Ok(repository)
    }

    /// Git works out what a text such as `2 weeks ago` means.
    pub(super) fn read_time(&self, text: &str) -> Result<(i64, Option<UnclearTime>)> {
        let wrong = || {
            let message = format!("the time {} cannot be read", confq_core::text::excerpt(text));
            let commit = self.time_of_commit(text);
            let commit = commit.map(|time| format!(", and {time} for this commit"));
            let hint = "write 2026-08-01 or \"2 weeks ago\"".to_string() + &commit.unwrap_or_default();
            Problem::new("wrong-time", message, hint)
        };
        if text.trim().is_empty()
            || !text.contains(|character: char| character.is_ascii_digit()) && !has_time_word(text)
        {
            return Err(wrong());
        }
        let start_of_day = if is_day(text) { " 00:00" } else { "" };
        let time = self.ask_for_time(&format!("{text}{start_of_day}"))?.ok_or_else(wrong)?;
        if is_clear(text) {
            return Ok((time, None));
        }
        // git reads it on the clock of this computer, and that shows how far this clock is from UTC
        let other = self.ask_for_time(&written(time))?.unwrap_or(time);
        let read_as = written(time + (time - other));
        let unclear = UnclearTime {
            read_as: read_as.get(..16).unwrap_or(&read_as).to_string(),
            committed: self.time_of_commit(text),
        };
        Ok((time, Some(unclear)))
    }

    fn ask_for_time(&self, text: &str) -> Result<Option<i64>> {
        let answer = self.git.run(&["rev-parse", &format!("--since={text}")])?;
        let time = answer.trim().strip_prefix("--max-age=");
        Ok(time.and_then(|time| time.parse().ok()))
    }

    /// For the name of a tag or a branch and for an id.
    fn time_of_commit(&self, name: &str) -> Option<String> {
        if name.starts_with('-') {
            return None;
        }
        let id = self
            .git
            .run(&["rev-parse", "--verify", "--quiet", &format!("{name}^{{commit}}")])
            .ok()?;
        let time = self.git.run(&["log", "-1", "--format=%cI", id.trim()]).ok()?;
        Some(time.trim().to_string()).filter(|time| !time.is_empty())
    }

    pub(super) fn head(&self) -> CommitId {
        self.head
    }

    /// True if this copy does not have all commits.
    pub(super) fn has_ends(&self) -> bool {
        !self.ends.is_empty()
    }

    pub(super) fn has_end_at(&self, commit: CommitId) -> bool {
        self.ends.contains(&commit)
    }

    fn add_commit(&mut self, id: &str) -> CommitId {
        if let Some(known) = self.commits.get(id) {
            return *known;
        }
        let number = CommitId(u32::try_from(self.commit_list.len()).unwrap_or(u32::MAX));
        let id: Rc<str> = id.into();
        self.commit_list.push(Rc::clone(&id));
        self.commits.insert(id, number);
        number
    }

    pub(super) fn id(&self, commit: CommitId) -> &str {
        self.commit_list.get(commit.0 as usize).map_or("", |id| id)
    }

    pub(super) fn add_file(&mut self, name: &str) -> FileId {
        if let Some(known) = self.files.get(name) {
            return *known;
        }
        let number = FileId(u32::try_from(self.file_list.len()).unwrap_or(u32::MAX));
        let name: Rc<str> = name.into();
        self.file_list.push((Rc::clone(&name), FileHistory::default()));
        self.files.insert(name, number);
        number
    }

    pub(super) fn name(&self, file: FileId) -> &str {
        self.file_list.get(file.0 as usize).map_or("", |(name, _)| name)
    }

    fn object_name(&self, file: FileId, commit: CommitId) -> String {
        format!("{}:{}", self.id(commit), self.name(file))
    }

    /// No character of the name has a special meaning for git.
    fn pathspec(&self, file: FileId) -> String {
        format!(":(top,literal){}", self.name(file))
    }

    fn history(&self, file: FileId) -> Option<&FileHistory> {
        self.file_list.get(file.0 as usize).map(|(_, history)| history)
    }

    fn node(&self, file: FileId, commit: CommitId) -> Option<&Node> {
        self.history(file)?.nodes.get(&commit)
    }

    /// Puts the file on the disk in front of the last commit.
    pub(super) fn add_disk(
        &mut self,
        file: FileId,
        content: Vec<u8>,
        names: &mut Names,
        reading: Reading,
    ) -> Result<()> {
        let parents = self.newest(file, self.head)?.into_iter().collect();
        let version = read_content(content.clone(), self.name(file), names, reading);
        self.disk = Some(Disk {
            content,
            version,
            id: None,
        });
        let commit = Rc::new(Commit {
            id: String::new(),
            author: None,
            email: None,
            date: None,
            committed: None,
            subject: String::new(),
            local: None,
            time: i64::MAX,
        });
        if let Some((_, history)) = self.file_list.get_mut(file.0 as usize) {
            let order = Order::FIRST;
            let node = Node {
                commit,
                parents,
                places: Vec::new(),
                listed: 0,
                order,
                began: i64::MAX,
            };
            history.nodes.insert(NOT_COMMITTED, node);
        }
        Ok(())
    }

    /// Needed as soon as more is known about the names of list entries.
    pub(super) fn forget_versions(&mut self) {
        self.snapshots.clear();
        self.recent.clear();
        self.disk = None;
    }

    /// The file on the disk, if its content is the one with this id.
    fn disk_with(&mut self, id: &str) -> Result<Option<Version>> {
        let Some(disk) = &mut self.disk else {
            return Ok(None);
        };
        if disk.id.is_none() {
            disk.id = Some(self.git.id_of(&disk.content)?);
        }
        Ok((disk.id.as_deref() == Some(id)).then(|| disk.version.clone()))
    }

    pub(super) fn commit(&self, file: FileId, commit: CommitId) -> Option<Rc<Commit>> {
        let listed = self.node(file, commit).map(|node| &node.commit);
        listed.or_else(|| self.merges.get(&commit)).cloned()
    }

    pub(super) fn add_commit_text(&mut self, commit: CommitId) -> Result<()> {
        let id = self.id(commit).to_string();
        let found = self.read_commits(&["--no-walk", &id])?;
        self.merges
            .extend(found.into_iter().map(|listed| (listed.number, listed.commit)));
        Ok(())
    }

    /// True if a commit since this time has an older child.
    pub(super) fn has_wrong_clock(&self, since: i64) -> bool {
        let nodes = self.file_list.iter().flat_map(|(_, history)| history.nodes.values());
        nodes
            .into_iter()
            .any(|node| node.commit.time >= since && node.order.is_before(since))
    }

    pub(super) fn short_id(&self, commit: CommitId) -> String {
        short_id(self.id(commit)).to_string()
    }

    pub(super) fn order(&self, file: FileId, commit: CommitId) -> Order {
        self.node(file, commit).map_or(Order::FIRST, |node| node.order)
    }

    /// The commits before this one that changed the file.
    pub(super) fn parents(&self, file: FileId, commit: CommitId) -> &[CommitId] {
        self.node(file, commit).map_or(&[], |node| &node.parents)
    }

    /// Starts at a commit and goes back.
    pub(super) fn newest(&mut self, file: FileId, start: CommitId) -> Result<Option<CommitId>> {
        if self.node(file, start).is_some() {
            return Ok(Some(start));
        }
        if let Some(known) = self.history(file).and_then(|history| history.newest.get(&start)) {
            return Ok(*known);
        }
        let nodes = self.list_commits(file, start)?;
        let newest = nodes.first().map(|(commit, _)| *commit);
        if let Some((_, history)) = self.file_list.get_mut(file.0 as usize) {
            history.newest.insert(start, newest);
            for (commit, node) in nodes {
                history.nodes.entry(commit).or_insert(node);
            }
        }
        Ok(newest)
    }

    /// When the history of the file began, seen from this commit.
    pub(super) fn began(&self, file: FileId, commit: CommitId) -> Option<i64> {
        self.node(file, commit).map(|node| node.began)
    }

    /// The commits of a file that were listed so far, the newest ones first.
    pub(super) fn known_commits(&self, file: FileId) -> Vec<CommitId> {
        let nodes = self.history(file).map(|history| &history.nodes);
        let mut commits: Vec<_> = nodes.into_iter().flatten().collect();
        commits.sort_by_key(|(_, node)| std::cmp::Reverse(node.order));
        commits.into_iter().map(|(commit, _)| *commit).collect()
    }

    /// Without it there is no text such as `PORT=80`, and this is far quicker than reading the YAML.
    pub(super) fn has_equals_sign(&mut self, file: FileId, commit: CommitId) -> Result<bool> {
        let name = self.object_name(file, commit);
        let content = self.objects.read(&name)?.and_then(|object| object.content);
        Ok(content.is_some_and(|content| content.contains(&b'=')))
    }

    pub(super) fn content_id(&mut self, file: FileId, commit: CommitId) -> Result<Option<String>> {
        if let Some(known) = self.content_ids.get(&(file, commit)) {
            return Ok(known.clone());
        }
        let name = self.object_name(file, commit);
        let object = self.objects.read(&name)?;
        let id = object
            .filter(|object| object.kind == ObjectKind::File)
            .map(|object| object.id);
        self.content_ids.insert((file, commit), id.clone());
        Ok(id)
    }

    pub(super) fn has_file(&mut self, file: FileId, commit: CommitId) -> Result<bool> {
        Ok(self.content_id(file, commit)?.is_some())
    }

    pub(super) fn version(
        &mut self,
        file: FileId,
        commit: CommitId,
        names: &mut Names,
        reading: Reading,
    ) -> Result<Version> {
        if commit == NOT_COMMITTED {
            let disk = self.disk.as_ref().map(|disk| disk.version.clone());
            return Ok(disk.unwrap_or(Version::Absent));
        }
        let name = self.object_name(file, commit);
        let Some(object) = self.objects.read(&name)? else {
            let Some(id) = self.find_in_commit(commit, file)? else {
                return Ok(Version::Absent);
            };
            return Ok(self.disk_with(&id)?.unwrap_or(Version::Missing));
        };
        if object.kind != ObjectKind::File {
            return Ok(Version::Absent);
        }
        self.content_ids.insert((file, commit), Some(object.id.clone()));
        let name = self.name(file).to_string();
        Ok(self.read_version((&name, object.id), object.content, names, reading))
    }

    fn read_version(
        &mut self,
        (name, id): (&str, String),
        content: Option<Vec<u8>>,
        names: &mut Names,
        reading: Reading,
    ) -> Version {
        let id = (id, reader_of(name));
        if let Some(known) = self.snapshots.get(&id).and_then(Weak::upgrade) {
            return Version::Readable(known);
        }
        let Some(content) = content else {
            return Version::Unreadable("the file is larger than 64 MB".into());
        };
        let version = read_content(content, name, names, reading);
        if let Version::Readable(snapshot) = &version {
            self.snapshots.insert(id, Rc::downgrade(snapshot));
            self.recent.push_back(Rc::clone(snapshot));
            if self.recent.len() > MOST_RECENT {
                self.recent.pop_front();
            }
        }
        version
    }

    /// Only if it has one of these texts, because searching the bytes is far quicker than reading the YAML.
    pub(super) fn version_with(
        &mut self,
        (name, id): (&str, &str),
        texts: &Texts,
        names: &mut Names,
        reading: Reading,
    ) -> Result<Version> {
        let known = self.snapshots.get(&(id.to_string(), reader_of(name)));
        if let Some(known) = known.and_then(Weak::upgrade) {
            return Ok(Version::Readable(known));
        }
        match self.objects.read(id)? {
            Some(object) if object.content.as_ref().is_some_and(|content| !texts.is_any_in(content)) => {
                Ok(Version::Unreadable("it has none of the values".into()))
            }
            Some(object) => Ok(self.read_version((name, object.id), object.content, names, reading)),
            None => Ok(Version::Missing),
        }
    }

    pub(super) fn version_of(
        &mut self,
        (name, id): (&str, &str),
        names: &mut Names,
        reading: Reading,
    ) -> Result<Version> {
        match self.objects.read(id)? {
            Some(object) => Ok(self.read_version((name, object.id), object.content, names, reading)),
            None => Ok(Version::Missing),
        }
    }
}

/// Texts that a file must have to be worth a closer look.
#[derive(Debug)]
pub(super) enum Texts {
    /// Too many, or some that a file can write in another way.
    Unknown,
    OneOf(Vec<String>),
}

impl Texts {
    pub(super) fn new<'text>(texts: impl Iterator<Item = &'text str>) -> Texts {
        const MOST: usize = 30;
        let mut found = Vec::new();
        for text in texts {
            let is_simple = text
                .bytes()
                .all(|byte| matches!(byte, b' '..=b'~') && !matches!(byte, b'"' | b'\'' | b'\\'));
            if !is_simple || found.len() == MOST {
                return Texts::Unknown;
            }
            // a long text can be folded over several lines
            let word = text.split(' ').max_by_key(|word| word.len()).unwrap_or_default();
            found.push(word.to_string());
        }
        Texts::OneOf(found)
    }

    fn is_any_in(&self, content: &[u8]) -> bool {
        let Texts::OneOf(texts) = self else {
            return true;
        };
        let content = String::from_utf8_lossy(content);
        texts.iter().any(|text| content.contains(text))
    }
}

fn read_content(content: Vec<u8>, name: &str, names: &mut Names, reading: Reading) -> Version {
    match Snapshot::read(content, name, names, reading) {
        Ok(snapshot) => Version::Readable(Rc::new(snapshot)),
        Err(problem) => Version::Unreadable(problem.to_string()),
    }
}

pub(super) fn short_id(id: &str) -> &str {
    const LENGTH: usize = 8;
    id.get(..LENGTH).unwrap_or(id)
}

/// Git takes every word as a time and reads the ones it does not know as "now".
fn has_time_word(text: &str) -> bool {
    let words = ["now", "today", "yesterday", "noon", "midnight", "tea", "last", "ago"];
    let text = text.to_ascii_lowercase();
    text.split(|character: char| !character.is_ascii_alphabetic())
        .any(|word| words.contains(&word))
}

/// Git adds the time of the clock to a day, so the same question would get another answer in the evening.
fn is_day(text: &str) -> bool {
    let times = ["ago", "now", "noon", "midnight", "tea", "am", "pm"];
    let text = text.trim().to_ascii_lowercase();
    let mut words = text.split(|character: char| !character.is_ascii_alphabetic());
    let is_number = text.bytes().all(|byte| byte.is_ascii_digit() || byte == b'@');
    !text.contains(':') && !is_number && !words.any(|word| times.contains(&word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_told_from_a_time() {
        for day in [
            "2026-08-01",
            " 2026/08/01",
            "01.08.2026",
            "Aug 1 2026",
            "yesterday",
            "last friday",
        ] {
            assert!(is_day(day), "{day}");
        }
        for time in [
            "2026-08-01 12:30",
            "2 weeks ago",
            "now",
            "5pm yesterday",
            "1785535200",
            "@1785535200",
            "noon",
        ] {
            assert!(!is_day(time), "{time}");
        }
    }

    #[test]
    fn words_that_are_no_time_are_found() {
        assert!(has_time_word("Yesterday") && has_time_word("two weeks ago") && !has_time_word("hello"));
    }
}
