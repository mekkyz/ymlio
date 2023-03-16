//! What the history needs from a repository: commits, the versions of a file, and which files a commit changed.

use super::git::{Git, ObjectKind, Objects, existing_folder};
use super::graph::{Kept, Listed, simplify};
use super::names::Names;
use super::snapshot::{Reading, Snapshot};
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::ffi::OsStr;
use std::path::Path;
use std::rc::{Rc, Weak};
use ymlio_core::{Problem, Result};

/// So many versions are kept in case they are needed again.
const MOST_RECENT: usize = 64;

/// A commit as git gives it, with the names from `.mailmap`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Commit {
    /// The whole id.
    pub id: String,
    /// The name of the author, `None` if the commit has none that git can read.
    pub author: Option<String>,
    /// The address of the author.
    pub email: Option<String>,
    /// When the change was written, with time and time zone, such as `2026-08-01T10:00:00+02:00`.
    pub date: Option<String>,
    /// When the commit was made, in the same form. After a rebase it is later.
    pub committed: Option<String>,
    /// The first line of the message.
    pub subject: String,
    /// The day and the time of the commit on this computer, such as `2026-08-01 10:00`.
    pub(super) local: Option<String>,
    /// When the commit was made, in seconds since 1970.
    pub(super) time: i64,
}

/// The number of a commit in a [`Repository`].
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct CommitId(u32);

/// The number of a file in a [`Repository`].
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct FileId(u32);

/// Stands for the file on the disk.
pub(super) const NOT_COMMITTED: CommitId = CommitId(0);

/// A commit that changed a file, or a merge of two sides that both did.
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

/// The content of a file in one commit.
#[derive(Clone, Debug)]
pub(super) enum Version {
    /// There is no such file.
    Absent,
    Readable(Rc<Snapshot>),
    /// The file is there, but it is no YAML that can be read.
    Unreadable(String),
    /// Git knows the file, but this copy does not have its content.
    Missing,
}

/// A file that a commit changed.
#[derive(Clone, Debug)]
pub(super) struct ChangedFile {
    pub(super) name: String,
    pub(super) old: Option<String>,
    pub(super) new: Option<String>,
}

type ReadCommit = (CommitId, Rc<Commit>);

/// The parts of a raw commit that are needed.
#[derive(Clone, Debug, Default)]
pub(super) struct RawCommit {
    tree: String,
    pub(super) parents: Vec<CommitId>,
}

/// The file on the disk.
#[derive(Debug)]
struct Disk {
    content: Vec<u8>,
    version: Version,
    /// The id that git would give to this content.
    id: Option<String>,
}

/// The repository around a file.
#[derive(Debug)]
pub(super) struct Repository {
    git: Git,
    objects: Objects,
    head: CommitId,
    /// The folder of the file, seen from the top of the repository, with a `/` at its end.
    pub(super) prefix: String,
    /// Where this copy ends, if it does not have all commits.
    ends: HashSet<CommitId>,
    commits: HashMap<Rc<str>, CommitId>,
    commit_list: Vec<Rc<str>>,
    files: HashMap<Rc<str>, FileId>,
    file_list: Vec<(Rc<str>, FileHistory)>,
    snapshots: HashMap<String, Weak<Snapshot>>,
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

impl Repository {
    /// Finds the repository around a file, which may be deleted.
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
        let answer = git.run(&wanted.map(OsStr::new))?;
        let answer = String::from_utf8_lossy(&answer).into_owned();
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

    /// The oldest time that git understands under a text such as `2 weeks ago`.
    pub(super) fn read_time(&self, text: &str) -> Result<i64> {
        let wrong = || {
            let message = format!("the time {} cannot be read", ymlio_core::text::excerpt(text));
            Problem::new("wrong-time", message, "write 2026-08-01 or \"2 weeks ago\"")
        };
        if text.trim().is_empty()
            || !text.contains(|character: char| character.is_ascii_digit()) && !has_time_word(text)
        {
            return Err(wrong());
        }
        let start_of_day = if is_day(text) { " 00:00" } else { "" };
        let argument = format!("--since={text}{start_of_day}");
        let answer = self.git.run(&["rev-parse", argument.as_str()].map(OsStr::new))?;
        let answer = String::from_utf8_lossy(&answer);
        let time = answer
            .trim()
            .strip_prefix("--max-age=")
            .and_then(|time| time.parse().ok());
        time.ok_or_else(wrong)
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
        let version = read_content(content.clone(), names, reading);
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

    /// The versions have to be read again, because more is known about the names of their entries.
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
        let own = match disk.id.take() {
            Some(own) => own,
            None => self.git.id_of(&disk.content)?,
        };
        let is_same = own == id;
        disk.id = Some(own);
        Ok(is_same.then(|| disk.version.clone()))
    }

    pub(super) fn commit(&self, file: FileId, commit: CommitId) -> Option<Rc<Commit>> {
        let listed = self.node(file, commit).map(|node| &node.commit);
        listed.or_else(|| self.merges.get(&commit)).cloned()
    }

    /// Reads author and subject of a commit that git may not list for a file.
    pub(super) fn add_commit_text(&mut self, commit: CommitId) -> Result<()> {
        let id = self.id(commit).to_string();
        let found = self.read_commits(&["--no-walk", &id])?;
        self.merges
            .extend(found.into_iter().map(|(commit, _)| (commit.0, commit.1)));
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

    /// The real parent of a merge from which the file has come to one of its sides.
    pub(super) fn real_parent(
        &self,
        file: FileId,
        merge: CommitId,
        side: CommitId,
        real: &[CommitId],
    ) -> Option<CommitId> {
        let node = self.node(file, merge).filter(|node| node.listed == real.len())?;
        let number = node.parents.iter().position(|parent| *parent == side)?;
        real.get(*node.places.get(number)?).copied()
    }

    /// The newest commit that changed the file, starting at a commit and going back.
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

    /// All commits that changed the file, also on branches of which a merge took nothing. Each one comes with the commits
    /// before it, and after the ones that follow it.
    pub(super) fn all_commits(&mut self, file: FileId, start: CommitId) -> Result<Vec<(CommitId, Vec<CommitId>)>> {
        let options = ["--topo-order", "--parents", "--full-history", "--simplify-merges"];
        self.list_ids(file, start, &options)
    }

    /// The commits that changed the file on the main line: each one is compared with its first parent.
    pub(super) fn main_commits(&mut self, file: FileId, start: CommitId) -> Result<Vec<CommitId>> {
        let commits = self.list_ids(file, start, &["--topo-order", "--first-parent"])?;
        Ok(commits.into_iter().map(|(commit, _)| commit).collect())
    }

    /// The ids of commits that changed a file, each with the ids behind it.
    fn list_ids(&mut self, file: FileId, start: CommitId, options: &[&str]) -> Result<Vec<(CommitId, Vec<CommitId>)>> {
        let place = format!(":(top,literal){}", self.name(file));
        let start = self.id(start).to_string();
        let mut arguments = vec!["rev-list"];
        arguments.extend(options);
        arguments.extend([start.as_str(), "--", &place]);
        let arguments: Vec<_> = arguments.into_iter().map(OsStr::new).collect();
        let answer = self.git.run(&arguments)?;
        let answer = String::from_utf8_lossy(&answer);
        let mut found = Vec::new();
        for line in answer.lines() {
            let mut ids = line.split(' ').map(|id| self.add_commit(id));
            found.extend(ids.next().map(|commit| (commit, ids.collect())));
        }
        Ok(found)
    }

    /// The last commits of a file that two others have in common, several ones after crosswise merges.
    pub(super) fn common_versions(&self, file: FileId, one: CommitId, two: CommitId) -> Vec<CommitId> {
        const ONE: u8 = 1;
        const TWO: u8 = 2;
        const BOTH: u8 = ONE | TWO;
        const OLD: u8 = 4;
        let mut marks: HashMap<CommitId, u8> = HashMap::new();
        let mut queue = BinaryHeap::new();
        // entries that can still lead to a new one
        let mut open = 0_usize;
        let add = |commit: CommitId, mark: u8, marks: &mut HashMap<CommitId, u8>, open: &mut usize| {
            let known = marks.entry(commit).or_default();
            if *known | mark != *known {
                *known |= mark;
                let is_old = *known & OLD != 0;
                *open += usize::from(!is_old);
                return Some((self.order(file, commit), commit, is_old));
            }
            None
        };
        queue.extend(add(one, ONE, &mut marks, &mut open));
        queue.extend(add(two, TWO, &mut marks, &mut open));
        let mut found = Vec::new();
        while let Some((_, commit, is_old)) = queue.pop().filter(|_| open > 0) {
            open -= usize::from(!is_old);
            let mut mark = marks.get(&commit).copied().unwrap_or_default();
            if mark == BOTH && !found.contains(&commit) {
                found.push(commit);
            }
            if mark & BOTH == BOTH {
                mark |= OLD;
            }
            for parent in self.parents(file, commit) {
                queue.extend(add(*parent, mark, &mut marks, &mut open));
            }
        }
        found.retain(|commit| marks.get(commit).is_some_and(|mark| mark & OLD == 0));
        found
    }

    /// The time of the oldest commit in the history of a file before this one.
    pub(super) fn began(&self, file: FileId, commit: CommitId) -> Option<i64> {
        self.node(file, commit).map(|node| node.began)
    }

    pub(super) fn is_on_main_line(&mut self, commit: CommitId) -> Result<bool> {
        let line = match self.main_line.take() {
            Some(line) => line,
            None => {
                let head = self.id(self.head).to_string();
                let answer = self.git.run(&["rev-list", "--first-parent", &head].map(OsStr::new))?;
                let answer = String::from_utf8_lossy(&answer);
                answer.lines().map(|id| self.add_commit(id)).collect()
            }
        };
        let is_there = line.contains(&commit);
        self.main_line = Some(line);
        Ok(is_there)
    }

    /// The last commits that two lines have in common.
    pub(super) fn common_commits(&mut self, one: CommitId, two: CommitId) -> Result<Vec<CommitId>> {
        let range = format!("{}...{}", self.id(one), self.id(two));
        let answer = self.git.run(&["rev-parse", range.as_str()].map(OsStr::new))?;
        let answer = String::from_utf8_lossy(&answer);
        let ids = answer.lines().filter_map(|line| line.strip_prefix('^'));
        Ok(ids.map(|id| self.add_commit(id)).collect())
    }

    fn list_commits(&mut self, file: FileId, start: CommitId) -> Result<Vec<(CommitId, Node)>> {
        let start = self.id(start).to_string();
        let place = format!(":(top,literal){}", self.name(file));
        let options = ["--topo-order", "--parents", "--full-history"];
        let commits = self.read_commits(&[&options[..], &[&start, "--", &place]].concat())?;
        let mut known = HashMap::new();
        let mut listed = Vec::new();
        for ((number, commit), parents) in commits {
            known.insert(number, commit);
            listed.push((number, parents));
        }
        let contents = self.contents_of(file, &listed)?;
        let mut mistake = None;
        let time = |commit: CommitId| known.get(&commit).map_or(i64::MAX, |commit: &Rc<Commit>| commit.time);
        let found = simplify(&listed, &contents, time, |merge, sides| {
            let side = self.side_on_main_line(merge, sides);
            side.unwrap_or_else(|problem| {
                mistake = Some(problem);
                None
            })
        });
        if let Some(problem) = mistake {
            return Err(problem);
        }
        let counts: HashMap<_, _> = listed
            .iter()
            .map(|(commit, parents)| (*commit, parents.len()))
            .collect();
        let mut nodes = Vec::new();
        // no parent may have a later time than its child, also if a clock was wrong
        let mut latest: HashMap<CommitId, i64> = HashMap::new();
        for kept in found {
            let Kept {
                id: number,
                parents,
                places,
                began,
            } = kept;
            let Some(commit) = known.remove(&number) else {
                continue;
            };
            let time = latest
                .get(&number)
                .map_or(commit.time, |latest| commit.time.min(*latest));
            for parent in &parents {
                latest
                    .entry(*parent)
                    .and_modify(|other| *other = time.min(*other))
                    .or_insert(time);
            }
            self.ranks += 1;
            let order = Order {
                time,
                rank: std::cmp::Reverse(self.ranks),
            };
            let node = Node {
                commit,
                parents,
                places,
                listed: counts.get(&number).copied().unwrap_or_default(),
                order,
                began,
            };
            nodes.push((number, node));
        }
        Ok(nodes)
    }

    /// The id of the file in each commit that has it.
    fn contents_of(&mut self, file: FileId, listed: &[Listed<CommitId>]) -> Result<HashMap<CommitId, String>> {
        let name = self.name(file).to_string();
        let mut found = HashMap::new();
        let names: Vec<_> = listed
            .iter()
            .map(|(commit, _)| format!("{}:{name}", self.id(*commit)))
            .collect();
        let ids = if name.contains('\n') {
            vec![None; names.len()]
        } else {
            self.git.ids_of(&names)?
        };
        for ((commit, parents), id) in listed.iter().zip(ids).rev() {
            let id = match id {
                Some(id) => Some(id),
                // the content can be missing, but a merge of sides without the file does not have it either
                None if parents.iter().any(|parent| found.contains_key(parent))
                    || parents.len() < 2 && self.raw_commit(*commit)?.parents.len() < 2 =>
                {
                    self.find_in_commit(*commit, file)?
                }
                None => None,
            };
            if let Some(id) = id {
                found.insert(*commit, id);
            }
        }
        Ok(found)
    }

    fn side_on_main_line(&mut self, merge: CommitId, sides: &[CommitId]) -> Result<Option<CommitId>> {
        let parents = self.raw_commit(merge)?.parents;
        for (parent, side) in parents.iter().zip(sides).filter(|_| parents.len() == sides.len()) {
            if self.is_on_main_line(*parent)? {
                return Ok(Some(*side));
            }
        }
        Ok(None)
    }

    /// Commits with author and subject, and with the ids behind each one.
    fn read_commits(&mut self, options: &[&str]) -> Result<Vec<(ReadCommit, Vec<CommitId>)>> {
        const FORMAT: &str = "--format=%x00%ct%x00%aI%x00%cI%x00%cd%x00%aN%x00%aE%x00%s";
        const LOCAL: &str = "--date=format-local:%Y-%m-%d %H:%M";
        let mut arguments = vec!["rev-list", "--encoding=UTF-8", LOCAL, FORMAT];
        arguments.extend(options);
        let arguments: Vec<_> = arguments.into_iter().map(OsStr::new).collect();
        let answer = self.git.run(&arguments)?;
        let answer = String::from_utf8_lossy(&answer);
        let mut found = Vec::new();
        let mut lines = answer.split('\n');
        while let (Some(header), Some(line)) = (lines.next(), lines.next()) {
            let mut ids = header.strip_prefix("commit ").unwrap_or_default().split(' ');
            let id = ids.next().unwrap_or_default();
            let mut fields = line.split('\0').skip(1);
            let mut field = || fields.next().unwrap_or_default();
            let time = field().parse().unwrap_or_default();
            // git leaves the mark as it is if it cannot read the line of the author
            let known = |text: &str, mark: &str| (!text.is_empty() && text != mark).then(|| text.to_string());
            let commit = Commit {
                id: id.to_string(),
                time,
                date: known(field(), "%aI"),
                committed: known(field(), "%cI"),
                local: known(field(), "%cd"),
                author: known(field(), "%aN"),
                email: known(field(), "%aE"),
                subject: field().to_string(),
            };
            let number = self.add_commit(id);
            let parents = ids.map(|id| self.add_commit(id)).collect();
            found.push(((number, Rc::new(commit)), parents));
        }
        Ok(found)
    }

    /// The commits of a file that were listed so far, the newest ones first.
    pub(super) fn known_commits(&self, file: FileId) -> Vec<CommitId> {
        let nodes = self.history(file).map(|history| &history.nodes);
        let mut commits: Vec<_> = nodes.into_iter().flatten().collect();
        commits.sort_by_key(|(_, node)| std::cmp::Reverse(node.order));
        commits.into_iter().map(|(commit, _)| *commit).collect()
    }

    /// True if a text such as `PORT=80` can be in the file. This is far quicker than reading the YAML.
    pub(super) fn has_equals_sign(&mut self, file: FileId, commit: CommitId) -> Result<bool> {
        let name = format!("{}:{}", self.id(commit), self.name(file));
        let content = self.objects.read(&name)?.and_then(|object| object.content);
        Ok(content.is_some_and(|content| content.contains(&b'=')))
    }

    /// The id of the content that a file has in a commit. The same content has the same id.
    pub(super) fn content_id(&mut self, file: FileId, commit: CommitId) -> Result<Option<String>> {
        if let Some(known) = self.content_ids.get(&(file, commit)) {
            return Ok(known.clone());
        }
        let name = format!("{}:{}", self.id(commit), self.name(file));
        let object = self.objects.read(&name)?;
        let id = object
            .filter(|object| object.kind == ObjectKind::File)
            .map(|object| object.id);
        self.content_ids.insert((file, commit), id.clone());
        Ok(id)
    }

    /// True if a commit has the file.
    pub(super) fn has_file(&mut self, file: FileId, commit: CommitId) -> Result<bool> {
        Ok(self.content_id(file, commit)?.is_some())
    }

    /// Reads a file as it was in a commit.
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
        let name = format!("{}:{}", self.id(commit), self.name(file));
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
        Ok(self.read_version(object.id, object.content, names, reading))
    }

    fn read_version(&mut self, id: String, content: Option<Vec<u8>>, names: &mut Names, reading: Reading) -> Version {
        if let Some(known) = self.snapshots.get(&id).and_then(Weak::upgrade) {
            return Version::Readable(known);
        }
        let Some(content) = content else {
            return Version::Unreadable("the file is larger than 64 MB".into());
        };
        let version = read_content(content, names, reading);
        if let Version::Readable(snapshot) = &version {
            self.snapshots.insert(id, Rc::downgrade(snapshot));
            self.recent.push_back(Rc::clone(snapshot));
            if self.recent.len() > MOST_RECENT {
                self.recent.pop_front();
            }
        }
        version
    }

    /// Reads a file by its id, if it has one of these texts. Reading the bytes is far quicker than reading the YAML.
    pub(super) fn version_with(
        &mut self,
        id: &str,
        texts: &Texts,
        names: &mut Names,
        reading: Reading,
    ) -> Result<Version> {
        if let Some(known) = self.snapshots.get(id).and_then(Weak::upgrade) {
            return Ok(Version::Readable(known));
        }
        match self.objects.read(id)? {
            Some(object) if object.content.as_ref().is_some_and(|content| !texts.is_any_in(content)) => {
                Ok(Version::Unreadable("it has none of the values".into()))
            }
            Some(object) => Ok(self.read_version(object.id, object.content, names, reading)),
            None => Ok(Version::Missing),
        }
    }

    /// Reads a file by its id.
    pub(super) fn version_of(&mut self, id: &str, names: &mut Names, reading: Reading) -> Result<Version> {
        match self.objects.read(id)? {
            Some(object) => Ok(self.read_version(object.id, object.content, names, reading)),
            None => Ok(Version::Missing),
        }
    }

    /// The id of a file in a commit, also if its content is missing.
    fn find_in_commit(&mut self, commit: CommitId, file: FileId) -> Result<Option<String>> {
        let mut tree = format!("{}^{{tree}}", self.id(commit));
        let name = self.name(file).to_string();
        let mut steps = name.split('/').peekable();
        while let Some(step) = steps.next() {
            let mut items = self.read_folder(&tree)?.into_iter();
            let Some(item) = items.find(|item| item.name == step) else {
                return Ok(None);
            };
            if steps.peek().is_none() {
                return Ok(item.is_file().then_some(item.id));
            }
            tree = item.id;
        }
        Ok(None)
    }

    /// Tree and parents of a commit as they are stored.
    pub(super) fn raw_commit(&mut self, commit: CommitId) -> Result<RawCommit> {
        if commit == NOT_COMMITTED {
            return Ok(RawCommit {
                tree: String::new(),
                parents: vec![self.head],
            });
        }
        let id = self.id(commit).to_string();
        let content = self
            .objects
            .read(&id)?
            .and_then(|object| object.content)
            .unwrap_or_default();
        let text = String::from_utf8_lossy(&content);
        let mut raw = RawCommit::default();
        for line in text.lines().take_while(|line| !line.is_empty()) {
            if let Some(tree) = line.strip_prefix("tree ") {
                raw.tree = tree.to_string();
            } else if let Some(parent) = line.strip_prefix("parent ") {
                raw.parents.push(self.add_commit(parent));
            }
        }
        if self.ends.contains(&commit) {
            raw.parents.clear();
        }
        Ok(raw)
    }

    fn read_folder(&mut self, id: &str) -> Result<Vec<FolderItem>> {
        let object = self
            .objects
            .read(id)?
            .filter(|object| object.kind == ObjectKind::Folder);
        let id_length = object.as_ref().map_or(0, |object| object.id.len() / 2);
        let content = object.and_then(|object| object.content).unwrap_or_default();
        Ok(read_items(&content, id_length))
    }

    /// All files that are different between two commits.
    pub(super) fn changed_files(&mut self, old: CommitId, new: CommitId) -> Result<Rc<[ChangedFile]>> {
        if let Some((known_old, known_new, files)) = &self.changed
            && (*known_old, *known_new) == (old, new)
        {
            return Ok(Rc::clone(files));
        }
        let files: Rc<[_]> = self.compare_commits(old, new)?.into();
        self.changed = Some((old, new, Rc::clone(&files)));
        Ok(files)
    }

    fn compare_commits(&mut self, old: CommitId, new: CommitId) -> Result<Vec<ChangedFile>> {
        const MOST_FOLDERS: usize = 20_000;
        let mut found = Vec::new();
        if new == NOT_COMMITTED {
            return Ok(found);
        }
        let (old, new) = (self.raw_commit(old)?.tree, self.raw_commit(new)?.tree);
        let mut open = vec![(String::new(), Some(old), Some(new))];
        let mut count = 0;
        while let Some((folder, old, new)) = open.pop() {
            count += 1;
            if count > MOST_FOLDERS {
                break;
            }
            let mut read = |id: Option<String>| id.map_or(Ok(Vec::new()), |id| self.read_folder(&id));
            let (old, new) = (read(old)?, read(new)?);
            let mut pairs: HashMap<String, [Option<FolderItem>; 2]> = HashMap::new();
            for item in old {
                let name = item.name.clone();
                pairs.entry(name).or_default()[0] = Some(item);
            }
            for item in new {
                let name = item.name.clone();
                pairs.entry(name).or_default()[1] = Some(item);
            }
            for (name, [old, new]) in pairs {
                let ids = [&old, &new].map(|item| item.as_ref().map(|item| &item.id));
                if ids[0] == ids[1] {
                    continue;
                }
                let name = format!("{folder}{name}");
                let only = |items: [&Option<FolderItem>; 2], is_wanted: fn(&FolderItem) -> bool| {
                    items.map(|item| item.as_ref().filter(|item| is_wanted(item)).map(|item| item.id.clone()))
                };
                let [old_file, new_file] = only([&old, &new], FolderItem::is_file);
                let [old_folder, new_folder] = only([&old, &new], FolderItem::is_folder);
                if old_folder.is_some() || new_folder.is_some() {
                    open.push((format!("{name}/"), old_folder, new_folder));
                }
                if old_file.is_some() || new_file.is_some() {
                    found.push(ChangedFile {
                        name,
                        old: old_file,
                        new: new_file,
                    });
                }
            }
        }
        found.sort_by(|one, two| one.name.cmp(&two.name));
        Ok(found)
    }

    /// Files of the last commit that have this name in another folder or with the other ending of YAML, the nearest ones first.
    pub(super) fn files_called(&mut self, wanted: &str) -> Result<Vec<String>> {
        const MOST_FOLDERS: usize = 20_000;
        const MOST: usize = 3;
        let name_of = |file: &str| {
            let name = file.rsplit('/').next().unwrap_or_default().to_lowercase();
            let stem = name.strip_suffix(".yaml").or_else(|| name.strip_suffix(".yml"));
            stem.map_or(name.clone(), |stem| format!("{stem}.yml"))
        };
        let wanted_name = name_of(wanted);
        let mut open = vec![(String::new(), format!("{}^{{tree}}", self.id(self.head)))];
        let (mut found, mut folders) = (Vec::new(), 0);
        while let Some((folder, id)) = open.pop().filter(|_| folders < MOST_FOLDERS) {
            folders += 1;
            for item in self.read_folder(&id)? {
                let path = format!("{folder}{}", item.name);
                if item.is_folder() {
                    open.push((format!("{path}/"), item.id));
                } else if item.is_file() && name_of(&path) == wanted_name {
                    found.push(path);
                }
            }
        }
        found.sort_by_cached_key(|file| (distance(file, wanted), file.clone()));
        found.truncate(MOST);
        Ok(found)
    }

    /// The files next to a file, above it and below its folder, as they are in a commit.
    pub(super) fn files_near(&mut self, commit: CommitId, file: FileId, most: usize) -> Result<Vec<(String, String)>> {
        let name = self.name(file).to_string();
        let own_folder = name.rsplit_once('/').map_or("", |(folder, _)| folder).to_string();
        let mut tree = format!("{}^{{tree}}", self.id(commit));
        let mut path = String::new();
        let mut above = Vec::new();
        let mut open = Vec::new();
        let mut steps = own_folder.split('/').filter(|step| !step.is_empty());
        loop {
            let items = self.read_folder(&tree)?;
            let next = steps.next();
            let is_last = next.is_none();
            let mut inner = None;
            for item in items {
                if item.is_file() {
                    above.push((format!("{path}{}", item.name), item.id));
                } else if item.is_folder() && next == Some(item.name.as_str()) {
                    inner = Some(item.id);
                } else if item.is_folder() && is_last {
                    open.push((format!("{path}{}/", item.name), item.id));
                }
            }
            match (next, inner) {
                (Some(step), Some(id)) => {
                    path.push_str(step);
                    path.push('/');
                    tree = id;
                }
                _ => break,
            }
        }
        // the nearest folder was read last
        above.reverse();
        let mut found = above;
        let mut folders = 0;
        while let Some((folder, id)) = open.pop() {
            folders += 1;
            if found.len() >= most || folders > most {
                break;
            }
            for item in self.read_folder(&id)? {
                let name = format!("{folder}{}", item.name);
                if item.is_file() {
                    found.push((name, item.id));
                } else if item.is_folder() {
                    open.push((format!("{name}/"), item.id));
                }
            }
        }
        found.retain(|(other, _)| *other != name);
        Ok(found)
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

/// Reads the content of a file that is no YAML as a reason.
pub(super) fn read_content(content: Vec<u8>, names: &mut Names, reading: Reading) -> Version {
    match Snapshot::read(content, names, reading) {
        Ok(snapshot) => Version::Readable(Rc::new(snapshot)),
        Err(problem) => Version::Unreadable(problem.to_string()),
    }
}

/// How far two files are apart, counted in folders that they do not share.
pub(super) fn distance(one: &str, two: &str) -> usize {
    let folders = |name: &str| -> Vec<String> {
        let mut parts: Vec<_> = name.split('/').map(str::to_string).collect();
        parts.pop();
        parts
    };
    let (one, two) = (folders(one), folders(two));
    let shared = one.iter().zip(&two).take_while(|(one, two)| one == two).count();
    one.len() + two.len() - 2 * shared
}

/// The short form of an id.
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

/// True for a text that names a day and no time. Git would take the time of the clock for it, so the same question would have
/// another answer in the evening than in the morning.
fn is_day(text: &str) -> bool {
    let times = ["ago", "now", "noon", "midnight", "tea", "am", "pm"];
    let text = text.trim().to_ascii_lowercase();
    let mut words = text.split(|character: char| !character.is_ascii_alphabetic());
    let is_number = text.bytes().all(|byte| byte.is_ascii_digit() || byte == b'@');
    !text.contains(':') && !is_number && !words.any(|word| times.contains(&word))
}

/// A file or a folder in a folder.
#[derive(Clone, Debug)]
struct FolderItem {
    mode: u32,
    name: String,
    id: String,
}

impl FolderItem {
    /// Symbolic links are no files here.
    fn is_file(&self) -> bool {
        self.mode & 0o170_000 == 0o100_000
    }

    fn is_folder(&self) -> bool {
        self.mode & 0o170_000 == 0o040_000
    }
}

/// Reads the stored form of a folder: `MODE NAME`, a zero byte and the bytes of the id.
fn read_items(content: &[u8], id_length: usize) -> Vec<FolderItem> {
    let mut items = Vec::new();
    let mut rest = content;
    while let Some(end) = rest.iter().position(|byte| *byte == 0) {
        let (head, after) = rest.split_at(end);
        let Some((id, after)) = after.get(1..).and_then(|after| after.split_at_checked(id_length)) else {
            break;
        };
        rest = after;
        let Some((mode, name)) = std::str::from_utf8(head).ok().and_then(|head| head.split_once(' ')) else {
            continue;
        };
        let Ok(mode) = u32::from_str_radix(mode, 8) else {
            continue;
        };
        items.push(FolderItem {
            mode,
            name: name.to_string(),
            id: id.iter().map(|byte| format!("{byte:02x}")).collect(),
        });
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_read_as_git_stores_it() {
        let mut content = Vec::new();
        for (mode, name) in [("100644", "a b.yml"), ("40000", "folder"), ("120000", "link")] {
            content.extend(format!("{mode} {name}\0").bytes());
            content.extend([0xAB; 20]);
        }
        let items = read_items(&content, 20);
        let found: Vec<_> = items
            .iter()
            .map(|item| (item.name.as_str(), item.is_file(), item.is_folder()))
            .collect();
        assert_eq!(
            found,
            [
                ("a b.yml", true, false),
                ("folder", false, true),
                ("link", false, false)
            ]
        );
        assert_eq!(items[0].id, "ab".repeat(20));
        assert_eq!(read_items(&content[..60], 20).len(), 1, "a damaged folder ends early");
        assert!(read_items(b"100644 x", 20).is_empty());
    }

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
