//! The file that a run keeps open while it works: it is the lock, and it holds the notes for the next run.

use super::check::in_folder;
use super::folder::{Folder, has_same_owner};
use super::journal::State;
use super::name::{CONTROL_FILE, OWNER_TEST};
use super::run::of_another_user;
use super::{Options, explain, stopped};
use std::fs::{File, TryLockError};
use std::io::{Error, ErrorKind, Read, Result as IoResult, Seek, SeekFrom, Write};
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};
use ymlio_core::Problem;

const LONGEST_PAUSE: Duration = Duration::from_millis(20);
/// Windows says "access denied" for a moment while a file disappears.
const DISAPPEARING: Duration = Duration::from_secs(1);

pub(super) struct Control {
    file: File,
    is_new: bool,
}

pub(super) enum Refused {
    /// Nothing can be created in this folder.
    NotWritable(Error),
    /// The folder itself is gone.
    Gone,
    Problem(Problem),
}

impl Control {
    /// Waits until no other run works in this folder. The system gives the lock back when a process ends, however it ends.
    pub(super) fn take(folder: &Folder, path: &Path, options: &Options) -> Result<Control, Refused> {
        let start = Instant::now();
        let mut pause = Duration::from_millis(1);
        // only refusals in a row count, not the time spent waiting for others
        let mut refused_since = None;
        loop {
            if options.is_stopped() {
                return Err(Refused::Problem(stopped()));
            }
            match Control::try_to_take(folder) {
                Ok(Some(control)) => return Ok(control),
                Ok(None) => refused_since = None,
                Err(error) if is_passing(&error, refused_since.get_or_insert_with(Instant::now).elapsed()) => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem
                    ) =>
                {
                    return Err(match folder.look(CONTROL_FILE) {
                        Ok(Some(_)) => Refused::Problem(of_another_user(&in_folder(path, CONTROL_FILE))),
                        _ => Refused::NotWritable(error),
                    });
                }
                Err(error) if error.kind() == ErrorKind::NotFound => return Err(Refused::Gone),
                Err(error) => {
                    return Err(Refused::Problem(explain(&in_folder(path, CONTROL_FILE), error)));
                }
            }
            if start.elapsed() >= options.wait {
                return Err(Refused::Problem(busy(path, options.wait)));
            }
            sleep(pause);
            pause = LONGEST_PAUSE.min(pause * 2);
        }
    }

    /// True if a run works in this folder right now. The notes of a dead one are given back.
    pub(super) fn look(folder: &Folder) -> IoResult<Look> {
        let mut file = match folder.open_existing(CONTROL_FILE) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Look::Free),
            Err(error) if is_passing(&error, Duration::ZERO) => return Ok(Look::Working),
            Err(error) => return Err(error),
        };
        match file.try_lock() {
            Ok(()) => Ok(Look::Stopped(read(&mut file)?)),
            Err(_) => Ok(Look::Working),
        }
    }

    fn try_to_take(folder: &Folder) -> IoResult<Option<Control>> {
        let (file, is_new) = match folder.create(CONTROL_FILE, 0o644) {
            Ok(file) => (file, true),
            // what macOS says for a folder that was removed in the meantime
            Err(error) if cfg!(target_os = "macos") && error.kind() == ErrorKind::InvalidInput => {
                return Err(ErrorKind::NotFound.into());
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => match folder.open_existing(CONTROL_FILE) {
                Ok(file) => (file, false),
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error),
            },
            Err(error) => return Err(error),
        };
        if !file.metadata()?.is_file() {
            return Err(Error::new(ErrorKind::InvalidInput, "this is no normal file"));
        }
        let is_locked = match lock(&file) {
            Ok(()) => true,
            Err(TryLockError::WouldBlock) => false,
            // without locks the one who created the file works, as for git
            Err(TryLockError::Error(_)) => is_new,
        };
        // the run before may have removed the file while this one waited for it
        Ok((is_locked && folder.is_file_at(&file, CONTROL_FILE)?).then_some(Control { file, is_new }))
    }

    /// What the last run has left, nothing if it came to its end.
    pub(super) fn read(&mut self) -> IoResult<Vec<u8>> {
        if self.is_new {
            Ok(Vec::new())
        } else {
            read(&mut self.file)
        }
    }

    /// Some file systems give every file the same owner, so only a new file shows who this is here.
    pub(super) fn is_mine(&self, folder: &Folder) -> IoResult<bool> {
        if self.is_new {
            return Ok(true);
        }
        let own = match folder.create(OWNER_TEST, 0o600) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                // the run before was killed exactly here
                folder.remove_file(OWNER_TEST)?;
                folder.create(OWNER_TEST, 0o600)?
            }
            created => created?,
        };
        let is_mine = has_same_owner(&own, &self.file);
        #[cfg(test)]
        let is_mine = is_mine && !tests::OF_ANOTHER_USER.get();
        drop(own);
        folder.remove_file(OWNER_TEST)?;
        Ok(is_mine)
    }

    /// Replaces the notes. The state is written last, so half of the notes never count.
    pub(super) fn write(&mut self, notes: &str) -> IoResult<()> {
        self.file.set_len(0)?;
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(notes.as_bytes())
    }

    /// Says how far the run is. It replaces a few bytes and needs no new space on the disk.
    pub(super) fn set_state(&mut self, state: State) -> IoResult<()> {
        self.file.seek(SeekFrom::Start(State::PLACE))?;
        self.file.write_all(state.word().as_bytes())
    }

    /// Waits until the notes are on the disk.
    pub(super) fn sync(&self) -> IoResult<()> {
        self.file.sync_all()
    }

    /// Ends the run. The file goes first, so nobody can take a lock that is worth nothing.
    pub(super) fn release(self, folder: &Folder) {
        // if it stays, the next run finds a file without notes and takes it
        let _ = folder.remove_file(CONTROL_FILE);
    }
}

/// What can be seen without taking the lock.
pub(super) enum Look {
    Free,
    Working,
    Stopped(Vec<u8>),
}

fn lock(file: &File) -> Result<(), TryLockError> {
    #[cfg(test)]
    if let Some(action) = tests::BEFORE_LOCK.take() {
        action();
    }
    #[cfg(test)]
    if tests::WITHOUT_LOCKS.get() {
        return Err(TryLockError::Error(ErrorKind::Unsupported.into()));
    }
    file.try_lock()
}

fn read(file: &mut File) -> IoResult<Vec<u8>> {
    let mut content = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    file.read_to_end(&mut content)?;
    Ok(content)
}

pub(super) fn is_passing(error: &Error, waited: Duration) -> bool {
    const ACCESS_DENIED: i32 = 5;
    const USED_BY_ANOTHER_PROCESS: i32 = 32;
    // what macOS says for a folder that is being removed
    const INVALID_ARGUMENT: i32 = 22;
    match error.raw_os_error() {
        Some(USED_BY_ANOTHER_PROCESS) => cfg!(windows),
        Some(ACCESS_DENIED) => cfg!(windows) && waited < DISAPPEARING,
        Some(INVALID_ARGUMENT) => cfg!(target_os = "macos") && waited < DISAPPEARING,
        _ => false,
    }
}

fn busy(path: &Path, waited: Duration) -> Problem {
    let message = format!(
        "another run of ymlio works in the folder {} for more than {waited:?}",
        path.display()
    );
    let control = path.join(CONTROL_FILE);
    let hint = format!(
        "wait for its end and run the command again, or remove {} if no ymlio is running",
        control.display()
    );
    Problem::new("busy", message, hint)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{FORCE, TestFolder, expect, file, kill};
    use super::super::write;
    use super::*;

    thread_local! {
        /// Some network disks know no locks.
        pub(super) static WITHOUT_LOCKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    thread_local! {
        /// Happens once between opening the file and locking it.
        pub(super) static BEFORE_LOCK: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
    }

    /// On Windows nobody else can open the file before it is closed, so this cannot happen there.
    #[cfg(unix)]
    #[test]
    fn the_lock_of_a_file_that_is_gone_is_worth_nothing() {
        let folder = TestFolder::new();
        let control = folder.add(CONTROL_FILE, "");
        let (path, other) = (control.clone(), std::rc::Rc::new(std::cell::Cell::new(None)));
        let keep = other.clone();
        BEFORE_LOCK.set(Some(Box::new(move || {
            // the run before ends, and another one begins
            std::fs::remove_file(&path).unwrap();
            let file = File::create(&path).unwrap();
            file.try_lock().unwrap();
            keep.set(Some(file));
        })));
        let short = Options {
            wait: Duration::from_millis(30),
            ..FORCE
        };
        expect(
            write(&folder, vec![file("a.yml", "a")], &short),
            &["another run of ymlio works in the folder"],
        );
        assert_eq!(folder.names(), [CONTROL_FILE]);
        drop(other.take());
        write(&folder, vec![file("a.yml", "a")], &FORCE).unwrap();
        assert_eq!(folder.names(), ["a.yml"]);
    }

    thread_local! {
        /// A test cannot create files of another user.
        pub(super) static OF_ANOTHER_USER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    #[test]
    fn the_notes_of_another_user_are_left_alone() {
        OF_ANOTHER_USER.set(true);
        let folder = TestFolder::new();
        folder.add("a.yml", "old");
        kill(&folder, vec![file("a.yml", "new"), file("b.yml", "b")], State::Ready, 1);
        let before = folder.snapshot();
        expect(
            write(&folder, vec![file("c.yml", "c")], &FORCE),
            &["a run of another user", CONTROL_FILE],
        );
        assert_eq!(folder.snapshot(), before);
        OF_ANOTHER_USER.set(false);
        write(&folder, vec![file("c.yml", "c")], &FORCE).unwrap();
        assert_eq!(
            (folder.names(), folder.text("a.yml")),
            (vec!["a.yml".into(), "c.yml".into()], "old".into())
        );
    }

    #[test]
    fn an_empty_lock_file_of_another_user_is_replaced() {
        OF_ANOTHER_USER.set(true);
        let folder = TestFolder::new();
        folder.add(CONTROL_FILE, "");
        write(&folder, vec![file("a.yml", "a")], &FORCE).unwrap();
        assert_eq!(folder.names(), ["a.yml"]);
    }

    #[test]
    fn without_locks_the_first_one_works_and_the_others_wait() {
        WITHOUT_LOCKS.set(true);
        let folder = TestFolder::new();
        write(&folder, vec![file("a.yml", "a")], &FORCE).unwrap();
        assert_eq!(folder.names(), ["a.yml"]);
        folder.add(CONTROL_FILE, "");
        let short = Options {
            wait: Duration::from_millis(30),
            ..FORCE
        };
        expect(
            write(&folder, vec![file("a.yml", "b")], &short),
            &["another run", "or remove", CONTROL_FILE],
        );
        assert_eq!(folder.text("a.yml"), "a");
    }
}
