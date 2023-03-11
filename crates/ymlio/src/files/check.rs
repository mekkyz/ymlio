//! Everything that can be known about a plan before the first write.

use super::folder::{self, Folder, Found, Kind};
use super::name::{clean, folded, halves, is_git, parents, shown};
use super::{Action, Expected, Outcome, Planned, Problems, Written, explain};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use ymlio_core::{Note, Problem};

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum What {
    File(Vec<u8>),
    Folder,
    Nothing,
}

/// One planned file and what was found under its name.
#[derive(Debug)]
pub(super) struct Entry {
    pub(super) name: String,
    pub(super) what: What,
    pub(super) mode: Option<u32>,
    pub(super) new_mode: u32,
    pub(super) action: Action,
    /// The old file, if it changes.
    pub(super) before: Option<Before>,
    expected: Expected,
}

#[derive(Debug)]
pub(super) struct Before {
    pub(super) content: Vec<u8>,
    pub(super) found: Found,
}

impl Entry {
    /// The new content, `None` for a file that goes.
    pub(super) fn content(&self) -> Option<&[u8]> {
        match &self.what {
            What::File(content) => Some(content),
            What::Folder | What::Nothing => None,
        }
    }

    /// True for a file that gets another content, is new or goes.
    pub(super) fn is_changed_file(&self) -> bool {
        self.action != Action::Unchanged && self.what != What::Folder
    }
}

/// Checks the names alone.
pub(super) fn names(planned: Vec<Planned>, new_mode: u32, windows: bool) -> Result<Vec<Entry>, Problems> {
    let mut problems = Vec::new();
    let mut known: BTreeMap<String, String> = BTreeMap::new();
    let mut entries = Vec::new();
    for file in planned {
        let name = match name_of(&file, windows) {
            Ok(name) => name,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        if file.mode.is_some_and(|mode| mode & !0o777 != 0) {
            let message = format!("the mode of {} has more than permissions", shown(&name));
            problems.push(Problem::new("mode", message, "use a mode such as 644"));
            continue;
        }
        if let Some(other) = known.insert(folded(&name), name.clone()) {
            problems.push(same_file(&other, &name));
            continue;
        }
        let Planned {
            what, mode, expected, ..
        } = file;
        entries.push(Entry {
            name,
            what,
            mode,
            new_mode,
            action: Action::Create,
            before: None,
            expected,
        });
    }
    let mut folders: BTreeMap<String, &str> = BTreeMap::new();
    for entry in &entries {
        for parent in parents(&entry.name) {
            folders.insert(folded(parent), &entry.name);
        }
    }
    for entry in entries.iter().filter(|entry| entry.what != What::Folder) {
        if let Some(below) = folders.get(&folded(&entry.name)) {
            let message = format!(
                "{} is a file and also the folder of {}",
                shown(&entry.name),
                shown(below)
            );
            problems.push(Problem::new("same-file", message, "rename one of them"));
        }
    }
    if problems.is_empty() {
        Ok(entries)
    } else {
        Err(Problems(problems))
    }
}

fn name_of(file: &Planned, windows: bool) -> Result<String, Problem> {
    if file.is_named && !windows && !is_git(&file.name) {
        return Ok(file.name.clone());
    }
    match (&file.what, file.name.strip_suffix('/')) {
        (What::Folder, Some(name)) => clean(name, windows),
        _ => clean(&file.name, windows),
    }
}

fn same_file(first: &str, second: &str) -> Problem {
    let message = if first == second {
        format!("{} is there twice", shown(first))
    } else if first.to_lowercase() == second.to_lowercase() {
        format!(
            "{} and {} are the same file on Windows and macOS",
            shown(first),
            shown(second)
        )
    } else {
        // they can look the same, so the difference has to be said
        format!(
            "{} and {} differ only in the form of a letter and are the same file on macOS",
            shown(first),
            shown(second)
        )
    };
    Problem::new("same-file", message, "rename one of them")
}

/// The highest folder that is missing, `None` if the target folder is there.
pub(super) fn folder(path: &Path) -> Result<Option<&Path>, Problem> {
    let mut missing = None;
    for folder in path.ancestors() {
        let folder = if folder.as_os_str().is_empty() {
            Path::new(".")
        } else {
            folder
        };
        let name = folder.to_string_lossy();
        let other = "choose another target folder";
        match fs::metadata(folder) {
            Ok(found) if !found.is_dir() => {
                return Err(Problem::new(
                    "file",
                    format!("{} is a file, not a folder", shown(&name)),
                    other,
                ));
            }
            Ok(_) if missing.is_none() => return Ok(None),
            Ok(_) => {
                return match folder::check_writable(folder) {
                    Ok(()) => Ok(missing),
                    // another run has removed it just now
                    Err(error) if error.kind() == ErrorKind::NotFound => self::folder(path),
                    Err(error) => Err(not_writable(&name, error)),
                };
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                match fs::symlink_metadata(folder) {
                    Ok(found) if found.file_type().is_symlink() => {
                        let message = format!("{} is a symbolic link that leads to nothing", shown(&name));
                        return Err(Problem::new(
                            "link",
                            message,
                            "remove the link or choose another target folder",
                        ));
                    }
                    // another run has created it just now
                    Ok(_) => return self::folder(path),
                    Err(_) => {}
                }
                missing = Some(folder);
            }
            Err(error) if error.kind() == ErrorKind::NotADirectory => {}
            Err(error) => return Err(explain(&name, error)),
        }
    }
    Ok(missing)
}

pub(super) fn not_writable(folder: &str, error: std::io::Error) -> Problem {
    if error.kind() != ErrorKind::PermissionDenied {
        return explain(folder, error);
    }
    let message = format!("no permission to write in the folder {}", shown(folder));
    Problem::new(
        "file-access",
        message,
        "change its permissions or choose another target folder",
    )
}

/// Looks at every name in the folder and decides what happens to it.
pub(super) fn entries(folder: &Folder, path: &Path, entries: &mut [Entry], force: bool) -> Result<(), Problems> {
    let mut problems = Vec::new();
    let mut checked = BTreeSet::new();
    for entry in entries.iter_mut() {
        match entry.check(folder, path, force) {
            Err(problem) => problems.push(problem),
            Ok((lowest, action, before)) => {
                if action != Action::Unchanged && checked.insert(lowest.to_owned()) {
                    let name = in_folder(path, lowest);
                    problems.extend(
                        folder
                            .check_writable(lowest)
                            .err()
                            .map(|error| not_writable(&name, error)),
                    );
                }
                (entry.action, entry.before) = (action, before);
            }
        }
    }
    let is_there = |name: &str| folder.look(name).is_ok_and(|found| found.is_some());
    problems.extend(makes_repository(entries, path, is_there));
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Problems(problems))
    }
}

/// Git takes a folder with these names for a repository, and runs programs that its settings name.
fn makes_repository(entries: &[Entry], path: &Path, is_there: impl Fn(&str) -> bool) -> Option<Problem> {
    const NAMES: [&str; 5] = ["HEAD", "config", "objects", "refs", "commondir"];
    let joined = |folder: &str, name: &str| match folder {
        "" => name.to_string(),
        _ => format!("{folder}/{name}"),
    };
    let planned: BTreeSet<String> = entries
        .iter()
        .flat_map(|entry| parents(&entry.name).chain([entry.name.as_str()]))
        .map(str::to_ascii_lowercase)
        .collect();
    let mut folders = BTreeSet::new();
    for entry in entries.iter().filter(|entry| entry.action != Action::Unchanged) {
        for name in parents(&entry.name).chain([entry.name.as_str()]) {
            let (folder, last) = halves(name);
            if NAMES.iter().any(|known| known.eq_ignore_ascii_case(last)) {
                folders.insert(folder);
            }
        }
    }
    let is_repository = |folder: &&str| {
        let has = |name: &str| {
            let name = joined(folder, name);
            planned.contains(&name.to_ascii_lowercase()) || is_there(&name)
        };
        has("HEAD") && (has("objects") && has("refs") || has("commondir"))
    };
    let folder = folders.into_iter().find(is_repository)?;
    let message = format!(
        "{} together with the files beside it would be a repository of git, and git can run programs from there",
        in_folder(path, &joined(folder, "HEAD"))
    );
    Some(Problem::new("file-name", message, "choose other names"))
}

/// The same for a target folder that does not exist yet.
pub(super) fn entries_without_folder(path: &Path, entries: &mut [Entry]) -> Result<(), Problems> {
    let mut problems = Vec::new();
    for entry in entries.iter_mut() {
        match entry.check_missing(&in_folder(path, &entry.name)) {
            Ok(action) => entry.action = action,
            Err(problem) => problems.push(problem),
        }
    }
    problems.extend(makes_repository(entries, path, |_| false));
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Problems(problems))
    }
}

type Checked<'name> = (&'name str, Action, Option<Before>);

impl Entry {
    /// Gives the lowest folder that is already there, what happens to the file, and the old file if it changes.
    fn check(&self, folder: &Folder, path: &Path, force: bool) -> Result<Checked<'_>, Problem> {
        let mut lowest = "";
        let mut is_folder_missing = false;
        for parent in parents(&self.name) {
            let place = in_folder(path, parent);
            match folder
                .look(parent)
                .map_err(|error| explain(&place, error))?
                .map(|found| found.kind)
            {
                None => {
                    is_folder_missing = true;
                    break;
                }
                Some(Kind::Folder) => lowest = parent,
                Some(Kind::Link) => return Err(is_link(&place)),
                Some(_) => {
                    let name = shown(&self.name);
                    let message = format!("{place} is a file, so {name} cannot be written below it");
                    return Err(Problem::new("file", message, "rename one of them"));
                }
            }
        }
        let place = in_folder(path, &self.name);
        let found = match is_folder_missing {
            true => None,
            false => folder.look(&self.name).map_err(|error| explain(&place, error))?,
        };
        let (action, before) = match found {
            None => (self.check_missing(&place)?, None),
            Some(found) => self.check_existing(folder, &place, found, force)?,
        };
        Ok((lowest, action, before))
    }

    fn check_missing(&self, place: &str) -> Result<Action, Problem> {
        match (&self.what, &self.expected) {
            (What::Nothing, _) => Ok(Action::Unchanged),
            (_, Expected::Content(_)) => Err(changed(place, "removed")),
            _ => Ok(Action::Create),
        }
    }

    fn check_existing(
        &self,
        folder: &Folder,
        place: &str,
        found: Found,
        force: bool,
    ) -> Result<(Action, Option<Before>), Problem> {
        let problem = |message: String, hint: &str| Err(Problem::new("file", message, hint));
        match (found.kind, &self.what) {
            (Kind::Link, _) => return Err(is_link(place)),
            (Kind::Folder, What::Folder) => return Ok((Action::Unchanged, None)),
            (_, What::Folder) => {
                return problem(
                    format!("{place} is a file, so no folder can have this name"),
                    "rename one of them",
                );
            }
            (Kind::Folder, _) => {
                return problem(
                    format!("{place} is a folder, so no file can have this name"),
                    "rename one of them",
                );
            }
            (Kind::Other, _) => {
                return problem(
                    format!("{place} is a device or a pipe and not a normal file"),
                    "choose another name",
                );
            }
            (Kind::File, _) => {}
        }
        let content = folder.read(&self.name).map_err(|error| explain(place, error))?;
        if self.content() == Some(content.as_slice()) {
            return Ok((Action::Unchanged, None));
        }
        match &self.expected {
            Expected::Content(expected) if *expected != content => return Err(changed(place, "changed")),
            Expected::Anything if !force => {
                let message = format!("{place} exists already with other content");
                return Err(Problem::new("exists", message, "use --force to overwrite it"));
            }
            _ => {}
        }
        if found.is_read_only {
            return problem(format!("{place} is read-only"), "allow writing to it");
        }
        folder
            .check_file_writable(&self.name)
            .map_err(|error| explain(place, error))?;
        let action = if self.what == What::Nothing {
            Action::Remove
        } else {
            Action::Overwrite
        };
        Ok((action, Some(Before { content, found })))
    }
}

fn is_link(place: &str) -> Problem {
    let message = format!("{place} is a symbolic link, and ymlio does not write through links that nobody named");
    Problem::new("link", message, "remove the link or choose another target folder")
}

/// Somebody else did something to a file while or after ymlio looked at it.
pub(super) fn changed(place: &str, what: &str) -> Problem {
    Problem::new(
        "changed",
        format!("{place} was {what} in the meantime"),
        "look at it and run the command again",
    )
}

/// The name for messages, with the target folder in front.
pub(super) fn in_folder(path: &Path, name: &str) -> String {
    if name.is_empty() {
        return shown(&path.to_string_lossy());
    }
    if path == Path::new(".") {
        return shown(name);
    }
    shown(&path.join(name).to_string_lossy())
}

pub(super) fn notes(path: &Path, entries: &[Entry]) -> Vec<Note> {
    let has_other_names = |entry: &&Entry| entry.before.as_ref().is_some_and(|before| before.found.has_other_names);
    let note = |entry: &Entry| {
        let place = in_folder(path, &entry.name);
        Note::new(format!(
            "{place} has a second name (a hard link) that keeps the old content"
        ))
    };
    entries.iter().filter(has_other_names).map(note).collect()
}

pub(super) fn outcome(entries: &[Entry], notes: Vec<Note>) -> Outcome {
    let written = |entry: &Entry| {
        let end = if entry.what == What::Folder { "/" } else { "" };
        Written {
            name: format!("{}{end}", entry.name),
            action: entry.action,
        }
    };
    Outcome {
        files: entries.iter().map(written).collect(),
        notes,
    }
}
