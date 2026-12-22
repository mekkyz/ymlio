//! The folders of a commit, and which files are different in another one.

use super::{CommitId, FileId, NOT_COMMITTED, Repository};
use crate::history::git::ObjectKind;
use std::collections::HashMap;
use std::rc::Rc;
use ymlio_core::Result;

/// Larger repositories are not searched to their end.
const MOST_FOLDERS: usize = 20_000;

#[derive(Clone, Debug)]
pub(crate) struct ChangedFile {
    pub(crate) name: String,
    pub(crate) old: Option<String>,
    pub(crate) new: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RawCommit {
    tree: String,
    pub(crate) parents: Vec<CommitId>,
}

#[derive(Clone, Debug)]
struct FolderItem {
    mode: u32,
    name: String,
    id: String,
}

impl FolderItem {
    /// Symbolic links do not count as files here.
    fn is_file(&self) -> bool {
        self.mode & 0o170_000 == 0o100_000
    }

    fn is_folder(&self) -> bool {
        self.mode & 0o170_000 == 0o040_000
    }
}

impl Repository {
    /// Also if its content is missing.
    pub(super) fn find_in_commit(&mut self, commit: CommitId, file: FileId) -> Result<Option<String>> {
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

    /// As stored, not as git simplifies the history of a file.
    pub(crate) fn raw_commit(&mut self, commit: CommitId) -> Result<RawCommit> {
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

    pub(crate) fn changed_files(&mut self, old: CommitId, new: CommitId) -> Result<Rc<[ChangedFile]>> {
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

    /// Files of the last commit with this name in any folder, also with the other ending of YAML, the nearest first.
    pub(crate) fn files_called(&mut self, wanted: &str) -> Result<Vec<String>> {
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
    pub(crate) fn files_near(&mut self, commit: CommitId, file: FileId, most: usize) -> Result<Vec<(String, String)>> {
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

/// The number of folders that they do not share.
pub(crate) fn distance(one: &str, two: &str) -> usize {
    let (one, two) = (folders(one), folders(two));
    let shared = one.iter().zip(&two).take_while(|(one, two)| one == two).count();
    one.len() + two.len() - 2 * shared
}

fn folders(name: &str) -> Vec<&str> {
    let mut parts: Vec<_> = name.split('/').collect();
    parts.pop();
    parts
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
}
