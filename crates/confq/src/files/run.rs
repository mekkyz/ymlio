//! One run in a folder: takes the lock, repairs what a killed run left, and writes everything or nothing.

use super::check::{self, Entry, What, changed, in_folder, not_writable};
use super::control::{Control, Refused};
use super::folder::{Folder, Found, Kind as FileKind, is_in_the_way, set_owner_and_mode};
use super::journal::{Change, Fingerprint, Journal, Left, State};
use super::name::{CONTROL_FILE, halves, new_copy, old_copy, parents, random};
use super::refusal::{Advice, Patience, Refusal, Step};
use super::{Action, Options, Outcome, Problems, explain, stopped};
use crate::output::some_of;
use confq_core::program::PROGRAM;
use confq_core::{Note, Problem};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Result as IoResult, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Open files that are not safely on the disk yet. macOS allows 256 open files in all.
const MOST_UNSYNCED: usize = 64;

/// What a test does after so many files have their new content.
pub(super) type Interruption<'a> = (usize, &'a mut dyn FnMut());

/// A folder that belongs to this run until it is dropped.
pub(super) struct Session<'a> {
    path: PathBuf,
    folder: Folder,
    control: Result<Control, Error>,
    /// New levels of the target folder, they are removed if nothing was written. The outer ones first.
    temporary: Vec<PathBuf>,
    is_unfinished: bool,
    notes: Vec<Note>,
    options: &'a Options<'a>,
}

impl<'a> Session<'a> {
    /// Waits for the other runs and creates the folder if it is missing.
    pub(super) fn open(path: &Path, options: &'a Options<'a>) -> Result<Session<'a>, Problem> {
        let start = Instant::now();
        let mut patience = Patience::new(options.wait);
        loop {
            // another run that fails may remove the folder that it has created
            let may_be_gone = start.elapsed() < options.wait;
            let temporary = match create_missing(path)? {
                Ok(created) => created,
                Err(error) if may_be_gone && is_vanishing(path, Step::Create, &error, &mut patience) => continue,
                Err(error) => return Err(explain(&path.to_string_lossy(), error)),
            };
            let folder = match Folder::open(path) {
                Ok(folder) => folder,
                Err(error) if may_be_gone && is_vanishing(path, Step::Open, &error, &mut patience) => continue,
                Err(error) => return Err(explain(&path.to_string_lossy(), error)),
            };
            patience.renew();
            let taken = Control::take(&folder, path, options);
            let mut session = Session {
                path: path.into(),
                folder,
                control: Err(ErrorKind::PermissionDenied.into()),
                temporary,
                is_unfinished: false,
                notes: Vec::new(),
                options,
            };
            match taken {
                Ok(control) => session.control = Ok(control),
                // Windows removes a folder only when everybody has closed it, this run too
                Err(Refused::NotWritable(_)) if cfg!(windows) && may_be_gone && fs::metadata(path).is_err() => continue,
                Err(Refused::NotWritable(error)) => {
                    // perhaps nothing has to be written
                    session.control = Err(error);
                    return Ok(session);
                }
                Err(Refused::Gone) if may_be_gone => continue,
                Err(Refused::Gone) => return Err(explain(&path.to_string_lossy(), ErrorKind::NotFound.into())),
                Err(Refused::Problem(problem)) => return Err(problem),
            }
            if session.folder.is_at(path) && session.repair()? {
                return Ok(session);
            }
            if !may_be_gone {
                let message = format!("the folder {} is replaced again and again", in_folder(path, ""));
                return Err(Problem::new("changed", message, "find out which program does that"));
            }
        }
    }

    pub(super) fn into_notes(mut self) -> Vec<Note> {
        std::mem::take(&mut self.notes)
    }

    pub(super) fn write(
        mut self,
        mut entries: Vec<Entry>,
        interruption: Option<Interruption>,
    ) -> Result<Outcome, Problems> {
        check::entries(&self.folder, &self.path, &mut entries, self.options.force)?;
        if entries.iter().any(|entry| entry.action != Action::Unchanged) {
            self.write_changes(&entries, interruption)?;
        }
        Ok(check::outcome(&entries, self.into_notes()))
    }

    fn write_changes(&mut self, entries: &[Entry], interruption: Option<Interruption>) -> Result<(), Problems> {
        self.notes.extend(check::notes(&self.path, entries));
        let control = match &mut self.control {
            Ok(control) => control,
            Err(error) => {
                let error = std::mem::replace(error, ErrorKind::PermissionDenied.into());
                return Err(not_writable(&self.path.to_string_lossy(), error).into());
            }
        };
        let journal = plan(&self.folder, entries).map_err(|error| explain(&self.path.to_string_lossy(), error))?;
        let mut run = Run {
            folder: &self.folder,
            path: &self.path,
            control,
            journal,
            options: self.options,
            notes: Vec::new(),
        };
        if let Err(problem) = run.prepare(entries).and_then(|()| run.commit(entries, interruption)) {
            let rest = run.take_back();
            self.is_unfinished = !rest.is_empty();
            return Err(with_rest(problem, rest));
        }
        // from here on everything is written, so a problem is only worth a note
        let _ = run.control.set_state(State::Done);
        let problems = remove_copies(&self.folder, &self.path, &run.journal);
        self.notes.append(&mut run.notes);
        self.is_unfinished = !problems.is_empty();
        self.notes
            .extend(problems.into_iter().map(|problem| Note::new(problem.message)));
        self.temporary.clear();
        Ok(())
    }

    /// Repairs what a killed run left. False if the lock has to be taken again.
    fn repair(&mut self) -> Result<bool, Problem> {
        let Ok(control) = &mut self.control else {
            return Ok(true);
        };
        let name = in_folder(&self.path, CONTROL_FILE);
        let wrong = |error| explain(&name, error);
        let left = Journal::read(&control.read().map_err(wrong)?);
        let is_mine = control.is_mine(&self.folder).map_err(wrong)?;
        let mut journal = match left {
            Left::Nothing if is_mine => return Ok(true),
            Left::Nothing => {
                self.is_unfinished = true;
                return self.folder.remove_file(CONTROL_FILE).map(|()| false).map_err(wrong);
            }
            Left::Run(journal) if is_mine => journal,
            Left::Run(_) => {
                self.is_unfinished = true;
                return Err(of_another_user(&name));
            }
            Left::Foreign(_) => {
                self.is_unfinished = true;
                let message =
                    format!("{name} tells of a stopped run of {PROGRAM}, but you did not write it on this computer");
                let hint = "nothing is undone, look at it, then remove it and all files that start with .confq- there";
                return Err(Problem::new("unfinished", message, hint));
            }
            Left::Unknown => {
                self.is_unfinished = true;
                let message = format!("{name} is not from this version of {PROGRAM}");
                let hint = "run the version that wrote it, or remove it if you do not need it";
                return Err(Problem::new("unfinished", message, hint));
            }
        };
        let path = in_folder(&self.path, "");
        let is_done = is_done(&self.folder, &journal).map_err(wrong)?;
        let left = format!("a run of {PROGRAM} was stopped in {path}, what it left behind is removed");
        let problems = if is_done {
            self.notes.push(Note::new(left));
            remove_copies(&self.folder, &self.path, &journal)
        } else {
            if journal.state == State::Ready {
                journal.state = State::Back;
                control
                    .set_state(State::Back)
                    .and_then(|()| control.sync())
                    .map_err(wrong)?;
            }
            let Taken { problems, notes, names } = take_back(&self.folder, &self.path, &journal, true);
            self.notes.push(Note::new(if names.is_empty() {
                left
            } else {
                let names = some_of(&names, 10);
                format!(
                    "a run of {PROGRAM} was stopped in the middle of writing into {path}, its changes are undone: {names}"
                )
            }));
            self.notes.extend(notes);
            problems
        };
        if !problems.is_empty() {
            self.is_unfinished = true;
            let message = format!("a run of {PROGRAM} was stopped in {path}, and its changes cannot be undone yet");
            let hint = "solve the other problem and run the command again";
            let problem = Problem::new("unfinished", message, hint);
            return Err(with_rest(problem, problems).0.swap_remove(0));
        }
        control.write("").map_err(wrong)?;
        Ok(true)
    }
}

#[cfg(test)]
impl Session<'_> {
    /// Stops in this state after so many steps, like a killed run.
    pub(super) fn die(mut self, mut entries: Vec<Entry>, state: State, steps: usize) {
        check::entries(&self.folder, &self.path, &mut entries, true).unwrap();
        self.is_unfinished = true;
        let journal = plan(&self.folder, &entries).unwrap();
        let control = self.control.as_mut().unwrap();
        let mut run = Run {
            folder: &self.folder,
            path: &self.path,
            control,
            journal,
            options: self.options,
            notes: Vec::new(),
        };
        match state {
            State::Writing => run.control.write(&run.journal.text()).unwrap(),
            State::Planned => {
                run.begin().unwrap();
                changed_files(&entries)
                    .take(steps)
                    .for_each(|entry| run.copy(entry, &mut Vec::new()).unwrap());
            }
            State::Ready => {
                run.prepare(&entries).unwrap();
                changed_files(&entries)
                    .take(steps)
                    .for_each(|entry| run.commit_one(entry).unwrap());
            }
            State::Back | State::Done => {
                run.prepare(&entries).unwrap();
                changed_files(&entries).for_each(|entry| run.commit_one(entry).unwrap());
                run.set_state(state).unwrap();
                for change in run
                    .journal
                    .changes
                    .iter()
                    .rev()
                    .take(if state == State::Back { steps } else { 0 })
                {
                    take_back_one(run.folder, run.path, &run.journal, change, false).unwrap();
                }
            }
        }
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        if self.is_unfinished {
            return;
        }
        let control = std::mem::replace(&mut self.control, Err(ErrorKind::Other.into()));
        if let Ok(control) = control {
            control.release(&self.folder);
        }
        self.folder.close();
        for folder in self.temporary.iter().rev() {
            // a folder that holds something stays
            let _ = fs::remove_dir(folder);
        }
    }
}

/// True if the folder is gone or the system is still removing it.
pub(super) fn is_vanishing(path: &Path, step: Step, error: &Error, patience: &mut Patience) -> bool {
    if error.kind() == ErrorKind::NotFound {
        patience.renew();
        return true;
    }
    let is_vanishing = match (patience.after(step, Refusal::of(error), Instant::now()), step) {
        (Advice::TryAgain, _) => true,
        (Advice::LookForReason, Step::Create) => match check::folder(path) {
            Ok(Some(missing)) => is_other_name_allowed(missing),
            // the next try finds the folder or says the problem
            _ => true,
        },
        (Advice::LookForReason, Step::Open) => !is_there_to_stay(path),
        (Advice::Believe, _) => false,
    };
    if is_vanishing {
        std::thread::sleep(Duration::from_millis(1));
    }
    is_vanishing
}

/// False if the system refuses every new folder there and not only this one.
pub(super) fn is_other_name_allowed(folder: &Path) -> bool {
    let other = folder.with_file_name(new_copy("", &random(), 0));
    match fs::create_dir(&other).and_then(|()| fs::remove_dir(&other)) {
        Ok(()) => true,
        Err(error) => error.kind() == ErrorKind::NotFound,
    }
}

/// Nobody can create a folder that is there, but the system has another answer while it removes one.
fn is_there_to_stay(folder: &Path) -> bool {
    match fs::create_dir(folder) {
        Ok(()) => {
            let _ = fs::remove_dir(folder);
            false
        }
        Err(error) => error.kind() == ErrorKind::AlreadyExists,
    }
}

/// Creates the target folder. The result has all new levels, the outer ones first.
fn create_missing(path: &Path) -> Result<IoResult<Vec<PathBuf>>, Problem> {
    let Some(highest) = check::folder(path)? else {
        return Ok(Ok(Vec::new()));
    };
    let mut missing: Vec<&Path> = Vec::new();
    for folder in path.ancestors() {
        missing.push(folder);
        if folder == highest {
            break;
        }
    }
    let mut created: Vec<PathBuf> = Vec::new();
    for folder in missing.into_iter().rev() {
        match fs::create_dir(folder) {
            Ok(()) => created.push(folder.into()),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => {
                for folder in created.iter().rev() {
                    let _ = fs::remove_dir(folder);
                }
                return Ok(Err(error));
            }
        }
    }
    Ok(Ok(created))
}

fn plan(folder: &Folder, entries: &[Entry]) -> IoResult<Journal> {
    let mut known = BTreeSet::new();
    let mut folders = Vec::new();
    for entry in entries.iter().filter(|entry| matches!(entry.action, Action::Create)) {
        let own = (entry.what == What::Folder).then_some(entry.name.as_str());
        for name in parents(&entry.name).chain(own) {
            if known.insert(name) && folder.look(name)?.is_none() {
                folders.push(name.to_owned());
            }
        }
    }
    let change = |(number, entry): (usize, &Entry)| {
        Some(Change {
            number,
            name: entry.name.clone(),
            before: entry.before.as_ref().map(|before| Fingerprint::of(&before.content)),
            after: Fingerprint::of(entry.content()?),
        })
    };
    let changes = changed_files(entries).filter_map(change).collect();
    Ok(Journal {
        run: random(),
        state: State::Writing,
        folders,
        changes,
    })
}

struct Run<'a> {
    folder: &'a Folder,
    path: &'a Path,
    control: &'a mut Control,
    journal: Journal,
    options: &'a Options<'a>,
    notes: Vec<Note>,
}

impl Run<'_> {
    /// Writes copies of the new and the old contents beside the files.
    fn prepare(&mut self, entries: &[Entry]) -> Result<(), Problem> {
        self.begin()?;
        let mut written = Vec::new();
        for entry in changed_files(entries) {
            if self.options.is_stopped() {
                return Err(stopped());
            }
            self.copy(entry, &mut written)
                .map_err(|error| self.explain(&entry.1.name, error))?;
            if written.len() >= MOST_UNSYNCED {
                sync(&mut written).map_err(|error| self.explain("", error))?;
            }
        }
        sync(&mut written).map_err(|error| self.explain("", error))?;
        self.set_state(State::Ready)?;
        self.control.sync().map_err(|error| self.explain(CONTROL_FILE, error))
    }

    /// Writes the notes first, then creates the folders that they name.
    fn begin(&mut self) -> Result<(), Problem> {
        self.control
            .write(&self.journal.text())
            .map_err(|error| self.explain(CONTROL_FILE, error))?;
        self.set_state(State::Planned)?;
        for folder in &self.journal.folders {
            match self.folder.create_folder(folder) {
                Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(self.explain(folder, error)),
                _ => {}
            }
        }
        Ok(())
    }

    /// Leaves the copies open in `written`, because they are not safely on the disk yet.
    fn copy(&mut self, (number, entry): (usize, &Entry), written: &mut Vec<File>) -> IoResult<()> {
        let run = self.journal.run.clone();
        if let Some(content) = entry.content() {
            let copy = new_copy(&entry.name, &run, number);
            written.push(match &entry.before {
                None => {
                    let mut file = self.folder.create(&copy, self.options.new_mode)?;
                    file.write_all(content)?;
                    file
                }
                Some(before) => {
                    let file = self.replacement(&copy, content, before.found)?;
                    let lost = self.folder.copy_attributes(&entry.name, &file);
                    if !lost.is_empty() {
                        let (place, lost) = (in_folder(self.path, &entry.name), lost.join(", "));
                        let message = format!("{place} loses extended attributes that cannot be set here: {lost}");
                        self.notes.push(Note::new(message));
                    }
                    file
                }
            });
        }
        let Some(before) = &entry.before else { return Ok(()) };
        let copy = old_copy(&entry.name, &run, number);
        // not every disk knows hard links
        if self.is_stuck(entry, number, before.found) || self.folder.link(&entry.name, &copy).is_err() {
            let file = self.replacement(&copy, &before.content, before.found)?;
            self.folder.copy_attributes(&entry.name, &file);
            written.push(file);
        }
        Ok(())
    }

    /// In a folder such as `/tmp`, nobody can remove a hard link to a file of another user again.
    fn is_stuck(&self, entry: &Entry, number: usize, old: Found) -> bool {
        let new = self.folder.look(&new_copy(&entry.name, &self.journal.run, number));
        let is_of_another_user = new.is_ok_and(|new| new.is_some_and(|new| new.owner.user != old.owner.user));
        is_of_another_user && self.folder.protects_files(halves(&entry.name).0)
    }

    fn replacement(&self, name: &str, content: &[u8], old: Found) -> IoResult<File> {
        let file = write_private(self.folder, name, content)?;
        set_owner_and_mode(&file, old.owner, old.mode)?;
        Ok(file)
    }

    fn commit(&mut self, entries: &[Entry], mut interruption: Option<Interruption>) -> Result<(), Problem> {
        for (step, entry) in changed_files(entries).enumerate() {
            if let Some((_, action)) = interruption.as_mut().filter(|(steps, _)| *steps == step) {
                action();
            }
            if self.options.is_stopped() {
                return Err(stopped());
            }
            self.commit_one(entry)?;
        }
        Ok(())
    }

    fn commit_one(&self, (number, entry): (usize, &Entry)) -> Result<(), Problem> {
        self.check_still_same(entry)?;
        let copy = new_copy(&entry.name, &self.journal.run, number);
        let result = match entry.action {
            Action::Create => match self.folder.link(&copy, &entry.name) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => return Err(self.created(entry)),
                // not every disk knows hard links
                Err(_) => self.folder.rename(&copy, &entry.name),
                Ok(()) => Ok(()),
            },
            Action::Overwrite | Action::Unchanged => self.folder.rename(&copy, &entry.name),
        };
        result.map_err(|error| self.explain(&entry.name, error))
    }

    fn check_still_same(&self, entry: &Entry) -> Result<(), Problem> {
        let place = in_folder(self.path, &entry.name);
        let folder = halves(&entry.name).0;
        if !self.folder.is_still_there(folder) {
            return Err(changed(&in_folder(self.path, folder), "replaced"));
        }
        let wrong = |error| explain(&place, error);
        match (self.folder.look(&entry.name).map_err(wrong)?, &entry.before) {
            (None, None) => Ok(()),
            (None, Some(_)) => Err(changed(&place, "removed")),
            (Some(_), None) => Err(self.created(entry)),
            (Some(found), Some(before)) => {
                let is_same =
                    found.kind == FileKind::File && self.folder.read(&entry.name).map_err(wrong)? == before.content;
                if is_same {
                    Ok(())
                } else {
                    Err(changed(&place, "changed"))
                }
            }
        }
    }

    fn created(&self, entry: &Entry) -> Problem {
        let place = in_folder(self.path, &entry.name);
        let message = format!("{place} was created in the meantime, or two names are the same file here");
        Problem::new("changed", message, "check the names and run the command again")
    }

    /// Takes everything back after a problem. The result is what could not be restored.
    fn take_back(&mut self) -> Vec<Problem> {
        if self.journal.state == State::Ready {
            self.journal.state = State::Back;
            // if this fails, only a kill at this very moment would be a problem
            let _ = self.control.set_state(State::Back).and_then(|()| self.control.sync());
        }
        take_back(self.folder, self.path, &self.journal, false).problems
    }

    fn set_state(&mut self, state: State) -> Result<(), Problem> {
        self.control
            .set_state(state)
            .map_err(|error| explain(&in_folder(self.path, CONTROL_FILE), error))?;
        self.journal.state = state;
        Ok(())
    }

    fn explain(&self, name: &str, error: Error) -> Problem {
        explain(&in_folder(self.path, name), error)
    }
}

fn changed_files(entries: &[Entry]) -> impl Iterator<Item = (usize, &Entry)> {
    entries.iter().enumerate().filter(|(_, entry)| entry.is_changed_file())
}

/// Nobody else can read the file before it has the owner and the mode of the old one.
pub(super) fn write_private(folder: &Folder, name: &str, content: &[u8]) -> IoResult<File> {
    let mut file = folder.create(name, 0o600)?;
    file.write_all(content)?;
    Ok(file)
}

/// Waits until all files are on the disk, which is much faster for several at once.
fn sync(written: &mut Vec<File>) -> IoResult<()> {
    const THREADS: usize = 16;
    let share = written.len().div_ceil(THREADS).max(1);
    let sync_all = |files: &[File]| files.iter().try_for_each(File::sync_all);
    let result = match written.as_slice() {
        files if files.len() < 4 => sync_all(files),
        files => std::thread::scope(|scope| {
            let threads: Vec<_> = files
                .chunks(share)
                .map(|files| scope.spawn(move || sync_all(files)))
                .collect();
            let wait = |thread: std::thread::ScopedJoinHandle<_>| thread.join().unwrap_or(Err(ErrorKind::Other.into()));
            threads.into_iter().map(wait).fold(Ok(()), IoResult::and)
        }),
    };
    written.clear();
    result
}

/// True if all files were written, because old copies are only removed after that.
pub(super) fn is_done(folder: &Folder, journal: &Journal) -> IoResult<bool> {
    if journal.state != State::Ready {
        return Ok(journal.state == State::Done);
    }
    let mut is_everything_new = true;
    for change in &journal.changes {
        let old = old_copy(&change.name, &journal.run, change.number);
        if change.before.is_some() && folder.look(&old)?.is_none() {
            return Ok(true);
        }
        is_everything_new &= now(folder, &change.name)? == Now::File(change.after);
    }
    Ok(is_everything_new)
}

fn remove_copies(folder: &Folder, path: &Path, journal: &Journal) -> Vec<Problem> {
    let mut problems = Vec::new();
    for change in &journal.changes {
        for copy in [new_copy, old_copy] {
            let copy = copy(&change.name, &journal.run, change.number);
            if let Err(error) = remove_if_there(folder, &copy) {
                let place = in_folder(path, &copy);
                let message = format!("all files are written, but the copy {place} is still there: {error}");
                problems.push(Problem::new("rest", message, "the next run removes it"));
            }
        }
    }
    problems
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Now {
    Missing,
    File(Fingerprint),
    Other,
}

impl Now {
    fn of(print: Option<Fingerprint>) -> Now {
        print.map_or(Now::Missing, Now::File)
    }
}

fn now(folder: &Folder, name: &str) -> IoResult<Now> {
    let found = match folder.look(name) {
        Ok(found) => found,
        // something else is in the place of its folder now
        Err(error) if is_in_the_way(&error) => {
            return Ok(Now::Other);
        }
        Err(error) => return Err(error),
    };
    match found.map(|found| found.kind) {
        None => Ok(Now::Missing),
        Some(FileKind::File) => Ok(Now::File(Fingerprint::of(&folder.read(name)?))),
        Some(_) => Ok(Now::Other),
    }
}

#[derive(Default)]
struct Taken {
    problems: Vec<Problem>,
    notes: Vec<Note>,
    /// The files that are as they were before the run.
    names: Vec<String>,
}

/// Restores all files that nobody else has changed since, and removes the copies.
fn take_back(folder: &Folder, path: &Path, journal: &Journal, is_dead: bool) -> Taken {
    let mut taken = Taken::default();
    for change in journal.changes.iter().rev() {
        match take_back_one(folder, path, journal, change, is_dead) {
            Ok((is_back, note)) => {
                taken.names.extend(is_back.then(|| in_folder(path, &change.name)));
                taken.notes.extend(note);
            }
            Err(error) => taken.problems.push(explain(&in_folder(path, &change.name), error)),
        }
    }
    if taken.problems.is_empty() {
        for name in journal.folders.iter().rev() {
            // a folder that holds something else stays
            let _ = folder.remove_folder(name);
        }
    }
    taken.notes.reverse();
    taken.names.reverse();
    taken
}

/// True if the file got its old state back.
fn take_back_one(
    folder: &Folder,
    path: &Path,
    journal: &Journal,
    change: &Change,
    is_dead: bool,
) -> IoResult<(bool, Option<Note>)> {
    let (new, old) = (
        new_copy(&change.name, &journal.run, change.number),
        old_copy(&change.name, &journal.run, change.number),
    );
    let place = in_folder(path, &change.name);
    let now_there = now(folder, &change.name)?;
    let old_there = now(folder, &old)?;
    // a new copy that is still there was never moved into its place
    let has_new_copy = now(folder, &new)? != Now::Missing;
    let is_untouched = journal.state != State::Back || has_new_copy;
    // somebody else may have written the same content, and that has to stay
    let is_from_this_run = journal.state == State::Back
        && now_there == Now::File(change.after)
        && (!has_new_copy || folder.is_same_file(&new, &change.name)?);
    let mut note = None;
    let mut is_old_kept = false;
    if is_from_this_run {
        match change.before {
            None => folder.remove_file(&change.name)?,
            Some(_) => folder.rename(&old, &change.name)?,
        }
    } else if change.before.is_some() && now_there == Now::Missing && (is_dead || !is_untouched) {
        // the copy may be the last one left, but only a complete one is of use
        if old_there == Now::of(change.before) {
            folder.rename(&old, &change.name)?;
            note = Some(Note::new(format!(
                "{place} was missing and is back with its old content"
            )));
        }
    } else if change.before.is_some()
        && !is_untouched
        && now_there != Now::of(change.before)
        && old_there != Now::Missing
    {
        is_old_kept = true;
        let copy = in_folder(path, &old);
        note = Some(Note::new(format!(
            "{place} was changed since, so it stays as it is, and its old content is in {copy}"
        )));
    }
    remove_if_there(folder, &new)?;
    if !is_old_kept {
        remove_if_there(folder, &old)?;
    }
    Ok((is_from_this_run, note))
}

fn remove_if_there(folder: &Folder, name: &str) -> IoResult<()> {
    match folder.remove_file(name) {
        // its folder may be gone, or something else is in its place
        Err(error) if error.kind() == ErrorKind::NotFound || is_in_the_way(&error) => Ok(()),
        result => result,
    }
}

pub(super) fn of_another_user(control: &str) -> Problem {
    let message = format!("a run of another user works here or was stopped in the middle of writing, see {control}");
    let hint =
        format!("run {PROGRAM} once as this user, or remove this file and all others that start with .confq- there");
    Problem::new("unfinished", message, hint)
}

fn with_rest(mut problem: Problem, rest: Vec<Problem>) -> Problems {
    if rest.is_empty() {
        problem.message.push_str(" (nothing was changed)");
        return problem.into();
    }
    let causes: Vec<String> = rest.iter().map(|problem| problem.message.clone()).collect();
    problem.message.push_str(&format!(
        "\nthe old state could not be restored completely: {}\nthe old files are named .confq-*.old, the next run there tries it again",
        causes.join(", ")
    ));
    problem.into()
}
