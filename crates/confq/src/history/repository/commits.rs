//! Which commits git lists for a file, and how they belong together.

use super::{Commit, CommitId, FileId, Node, Order, Repository};
use crate::history::graph::{Kept, Listed, simplify};
use confq_core::Result;
use std::collections::{BinaryHeap, HashMap};
use std::rc::Rc;

/// A commit as `rev-list` gives it.
pub(super) struct ListedCommit {
    pub(super) number: CommitId,
    pub(super) commit: Rc<Commit>,
    pub(super) parents: Vec<CommitId>,
}

impl Repository {
    /// The parent of the merge that leads to this side.
    pub(crate) fn real_parent(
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

    /// Also commits of branches that a merge took nothing from, children before their parents.
    pub(crate) fn all_commits(&mut self, file: FileId, start: CommitId) -> Result<Vec<(CommitId, Vec<CommitId>)>> {
        let options = ["--topo-order", "--parents", "--full-history", "--simplify-merges"];
        self.list_ids(file, start, &options)
    }

    /// Each commit is compared with its first parent.
    pub(crate) fn main_commits(&mut self, file: FileId, start: CommitId) -> Result<Vec<CommitId>> {
        let commits = self.list_ids(file, start, &["--topo-order", "--first-parent"])?;
        Ok(commits.into_iter().map(|(commit, _)| commit).collect())
    }

    fn list_ids(&mut self, file: FileId, start: CommitId, options: &[&str]) -> Result<Vec<(CommitId, Vec<CommitId>)>> {
        let place = self.pathspec(file);
        let start = self.id(start).to_string();
        let mut arguments = vec!["rev-list"];
        arguments.extend(options);
        arguments.extend([start.as_str(), "--", &place]);
        let answer = self.git.run(&arguments)?;
        let mut found = Vec::new();
        for line in answer.lines() {
            let mut ids = line.split(' ').map(|id| self.add_commit(id));
            found.extend(ids.next().map(|commit| (commit, ids.collect())));
        }
        Ok(found)
    }

    /// The last commits of a file that two others have in common, several ones after crosswise merges.
    pub(crate) fn common_versions(&self, file: FileId, one: CommitId, two: CommitId) -> Vec<CommitId> {
        const ONE: u8 = 1;
        const TWO: u8 = 2;
        const BOTH: u8 = ONE | TWO;
        const OLD: u8 = 4;
        let mut marks: HashMap<CommitId, u8> = HashMap::new();
        let mut queue = BinaryHeap::new();
        // how many entries of the queue can still lead to a new one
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

    pub(crate) fn is_on_main_line(&mut self, commit: CommitId) -> Result<bool> {
        let line = match self.main_line.take() {
            Some(line) => line,
            None => {
                let head = self.id(self.head).to_string();
                let answer = self.git.run(&["rev-list", "--first-parent", &head])?;
                answer.lines().map(|id| self.add_commit(id)).collect()
            }
        };
        let is_there = line.contains(&commit);
        self.main_line = Some(line);
        Ok(is_there)
    }

    pub(crate) fn common_commits(&mut self, one: CommitId, two: CommitId) -> Result<Vec<CommitId>> {
        let range = format!("{}...{}", self.id(one), self.id(two));
        let answer = self.git.run(&["rev-parse", &range])?;
        let ids = answer.lines().filter_map(|line| line.strip_prefix('^'));
        Ok(ids.map(|id| self.add_commit(id)).collect())
    }

    pub(super) fn list_commits(&mut self, file: FileId, start: CommitId) -> Result<Vec<(CommitId, Node)>> {
        let start = self.id(start).to_string();
        let place = self.pathspec(file);
        let options = ["--topo-order", "--parents", "--full-history"];
        let commits = self.read_commits(&[&options[..], &[&start, "--", &place]].concat())?;
        let mut known = HashMap::new();
        let mut listed = Vec::new();
        for found in commits {
            known.insert(found.number, found.commit);
            listed.push((found.number, found.parents));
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

    pub(super) fn read_commits(&mut self, options: &[&str]) -> Result<Vec<ListedCommit>> {
        const FORMAT: &str = "--format=%x00%ct%x00%aI%x00%cI%x00%cd%x00%aN%x00%aE%x00%s";
        const LOCAL: &str = "--date=format-local:%Y-%m-%d %H:%M";
        let mut arguments = vec!["rev-list", "--encoding=UTF-8", LOCAL, FORMAT];
        arguments.extend(options);
        let answer = self.git.run(&arguments)?;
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
            found.push(ListedCommit {
                number,
                commit: Rc::new(commit),
                parents,
            });
        }
        Ok(found)
    }
}
