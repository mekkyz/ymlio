//! Finds stopped runs around a single file.

use super::check::in_folder;
use super::control::{Control, Look};
use super::folder::Folder;
use super::journal::{Journal, Left, State};
use super::name::CONTROL_FILE;
use super::run::is_done;
use super::{Options, Problems, repair};
use confq_core::Note;
use confq_core::program::PROGRAM;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Remembers the folders, so that each one is looked at only once.
#[derive(Default)]
pub struct StoppedRuns {
    folders: BTreeMap<PathBuf, Option<StoppedRun>>,
}

struct StoppedRun {
    journal: Journal,
    is_own: bool,
    /// Some files are new and others are old.
    is_mixed: bool,
    is_said: bool,
}

impl StoppedRuns {
    /// Looks at nothing yet.
    pub const fn new() -> StoppedRuns {
        StoppedRuns {
            folders: BTreeMap::new(),
        }
    }

    /// For somebody who only reads this file. Every run is named once.
    pub fn notes(&mut self, file: &Path) -> Vec<Note> {
        let folders = self.around(file).into_iter();
        folders.filter_map(|folder| self.note(&folder)).collect()
    }

    /// For somebody who reads everything in a folder.
    pub fn note_in(&mut self, folder: &Path) -> Option<Note> {
        let folder = fs::canonicalize(folder).ok()?;
        self.folders.entry(folder.clone()).or_insert_with(|| look(&folder));
        self.note(&folder)
    }

    fn note(&mut self, folder: &Path) -> Option<Note> {
        let run = self.folders.get_mut(folder)?.as_mut()?;
        if run.is_said || run.is_own && !run.is_mixed {
            return None;
        }
        run.is_said = true;
        let place = from_here(folder);
        Some(Note::new(if run.is_own {
            format!(
                "a run of {PROGRAM} was stopped in the middle of writing into {}, so some files there are new and others are \
                 old. The next change there undoes the new ones",
                in_folder(&place, "")
            )
        } else {
            let control = in_folder(&place, CONTROL_FILE);
            format!("{control} tells of a stopped run of {PROGRAM}, but you did not write it on this computer")
        }))
    }

    /// For somebody who is about to change this file: undoes what stopped runs did to it.
    pub fn take_back(&mut self, file: &Path, options: &Options) -> Result<Vec<Note>, Problems> {
        let mut notes = Vec::new();
        for folder in self.around(file) {
            if matches!(self.folders.get(&folder), Some(Some(run)) if run.is_own) {
                notes.extend(repair(&from_here(&folder), options)?);
                self.folders.insert(folder, None);
            }
        }
        Ok(notes)
    }

    /// The folders above with notes that name this file.
    fn around(&mut self, file: &Path) -> Vec<PathBuf> {
        let Ok(real) = fs::canonicalize(file) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for folder in real.ancestors().skip(1) {
            let run = self.folders.entry(folder.into()).or_insert_with(|| look(folder));
            let has_file = |run: &StoppedRun| {
                let mut changes = run.journal.changes.iter();
                changes.any(|change| folder.join(&change.name) == real)
            };
            if run.as_ref().is_some_and(has_file) {
                found.push(folder.into());
            }
        }
        found
    }
}

fn look(folder: &Path) -> Option<StoppedRun> {
    let folder = Folder::open(folder).ok()?;
    let Ok(Look::Stopped(notes)) = Control::look(&folder) else {
        return None;
    };
    let (journal, is_own) = match Journal::read(&notes) {
        Left::Run(journal) => (journal, true),
        Left::Foreign(journal) => (journal, false),
        Left::Nothing | Left::Unknown => return None,
    };
    let is_done = journal.state == State::Planned || is_done(&folder, &journal).unwrap_or(false);
    Some(StoppedRun {
        is_mixed: !is_done,
        is_own,
        journal,
        is_said: false,
    })
}

/// As short as a person would type it.
fn from_here(folder: &Path) -> PathBuf {
    let here = fs::canonicalize(".").ok();
    match here.and_then(|here| Some(folder.strip_prefix(here).ok()?.to_path_buf())) {
        Some(short) if short.as_os_str().is_empty() => PathBuf::from("."),
        Some(short) => short,
        None => folder.into(),
    }
}
