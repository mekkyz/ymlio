//! Finds runs that were stopped in the middle, for somebody who reads or changes a single file.

use super::check::in_folder;
use super::control::{Control, Look};
use super::folder::Folder;
use super::journal::{Journal, Left, State};
use super::name::CONTROL_FILE;
use super::run::is_done;
use super::{Options, Problems, repair};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use ymlio_core::Note;

/// The stopped runs around some files. Every folder is looked at only once.
#[derive(Default)]
pub struct StoppedRuns {
    folders: BTreeMap<PathBuf, Option<StoppedRun>>,
}

struct StoppedRun {
    journal: Journal,
    is_own: bool,
    /// Some files have their new content, and others the old one.
    is_mixed: bool,
    is_said: bool,
}

impl StoppedRuns {
    /// An empty one, nothing is looked at yet.
    pub const fn new() -> StoppedRuns {
        StoppedRuns {
            folders: BTreeMap::new(),
        }
    }

    /// What somebody who only reads this file should know. Every run is named once.
    pub fn notes(&mut self, file: &Path) -> Vec<Note> {
        let folders = self.around(file).into_iter();
        folders.filter_map(|folder| self.note(&folder)).collect()
    }

    /// The same for somebody who reads everything in a folder.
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
                "a run of ymlio was stopped in the middle of writing into {}, so some files there are new and others are \
                 old. The next change there takes the new ones back",
                in_folder(&place, "")
            )
        } else {
            let control = in_folder(&place, CONTROL_FILE);
            format!("{control} tells of a stopped run of ymlio, but you did not write it on this computer")
        }))
    }

    /// Takes back what stopped runs did to this file, before somebody reads it to change it.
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

    /// The folders with the notes of a run that has this file.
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

/// The path from the current folder if the place is in it, so that it is as short as the names that people type.
fn from_here(folder: &Path) -> PathBuf {
    let here = fs::canonicalize(".").ok();
    match here.and_then(|here| Some(folder.strip_prefix(here).ok()?.to_path_buf())) {
        Some(short) if short.as_os_str().is_empty() => PathBuf::from("."),
        Some(short) => short,
        None => folder.into(),
    }
}
