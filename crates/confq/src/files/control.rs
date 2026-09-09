//! The file that is the lock of a run and holds its notes for the next one.

use super::check::in_folder;
use super::folder::{Folder, has_same_owner};
use super::journal::State;
use super::name::{CONTROL_FILE, OWNER_TEST, new_copy, random};
use super::refusal::{Advice, Patience, Refusal, Step};
use super::run::of_another_user;
use super::{Options, explain, stopped};
use confq_core::Problem;
use confq_core::program::PROGRAM;
use std::fs::{File, TryLockError};
use std::io::{Error, ErrorKind, Read, Result as IoResult, Seek, SeekFrom, Write};
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

const LONGEST_PAUSE: Duration = Duration::from_millis(20);

pub(super) struct Control {
    file: File,
    is_new: bool,
}

pub(super) enum Refused {
    NotWritable(Error),
    Gone,
    Problem(Problem),
}

impl Control {
    /// Waits for the lock. The system releases it when a process ends, also after a kill.
    pub(super) fn take(folder: &Folder, path: &Path, options: &Options) -> Result<Control, Refused> {
        let start = Instant::now();
        let mut pause = Duration::from_millis(1);
        let mut patience = Patience::new(options.wait);
        loop {
            if options.is_stopped() {
                return Err(Refused::Problem(stopped()));
            }
            match Control::try_to_take(folder) {
                Ok(Some(control)) => return Ok(control),
                Ok(None) => patience.renew(),
                Err((step, error)) => match patience.after(step, Refusal::of(&error), Instant::now()) {
                    Advice::TryAgain => {}
                    Advice::LookForReason if step == Step::Create => {
                        try_another_name(folder).map_err(|error| refused(step, error, path))?;
                    }
                    Advice::LookForReason | Advice::Believe => return Err(refused(step, error, path)),
                },
            }
            if start.elapsed() >= options.wait {
                return Err(Refused::Problem(busy(path, options.wait)));
            }
            sleep(pause);
            pause = LONGEST_PAUSE.min(pause * 2);
        }
    }

    /// Looks without taking the lock.
    pub(super) fn look(folder: &Folder) -> IoResult<Look> {
        let mut file = match folder.open_existing(CONTROL_FILE) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Look::Free),
            Err(error) if Refusal::of(&error) != Refusal::Meant => return Ok(Look::Working),
            Err(error) => return Err(error),
        };
        match file.try_lock() {
            Ok(()) => Ok(Look::Stopped(read(&mut file)?)),
            Err(_) => Ok(Look::Working),
        }
    }

    fn try_to_take(folder: &Folder) -> Result<Option<Control>, (Step, Error)> {
        #[cfg(test)]
        if let Some(refusal) = tests::refusal() {
            return Err(refusal);
        }
        let (file, is_new) = match folder.create(CONTROL_FILE, 0o644) {
            Ok(file) => (file, true),
            // what macOS says for a folder that was removed in the meantime
            Err(error) if cfg!(target_os = "macos") && error.kind() == ErrorKind::InvalidInput => {
                return Err((Step::Create, ErrorKind::NotFound.into()));
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => match folder.open_existing(CONTROL_FILE) {
                Ok(file) => (file, false),
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err((Step::Open, error)),
            },
            Err(error) => return Err((Step::Create, error)),
        };
        let is_taken = is_taken(folder, &file, is_new).map_err(|error| (Step::Open, error))?;
        Ok(is_taken.then_some(Control { file, is_new }))
    }

    /// The notes of the last run, empty if it came to its end.
    pub(super) fn read(&mut self) -> IoResult<Vec<u8>> {
        if self.is_new {
            Ok(Vec::new())
        } else {
            read(&mut self.file)
        }
    }

    /// Compares with a new file, because some file systems give every file the same owner.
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

    /// Replaces the notes. They only count after `set_state`.
    pub(super) fn write(&mut self, notes: &str) -> IoResult<()> {
        self.file.set_len(0)?;
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(notes.as_bytes())
    }

    /// Replaces a few bytes in the notes, so a full disk is no problem.
    pub(super) fn set_state(&mut self, state: State) -> IoResult<()> {
        self.file.seek(SeekFrom::Start(State::PLACE))?;
        self.file.write_all(state.word().as_bytes())
    }

    pub(super) fn sync(&self) -> IoResult<()> {
        self.file.sync_all()
    }

    /// Removes the file before the lock ends, so that nobody locks a file that is gone.
    pub(super) fn release(self, folder: &Folder) {
        // if it stays, the next run finds a file without notes and takes it
        let _ = folder.remove_file(CONTROL_FILE);
    }
}

pub(super) enum Look {
    Free,
    Working,
    Stopped(Vec<u8>),
}

fn is_taken(folder: &Folder, file: &File, is_new: bool) -> IoResult<bool> {
    if !file.metadata()?.is_file() {
        return Err(Error::new(ErrorKind::InvalidInput, "this is not a regular file"));
    }
    let is_locked = match lock(file) {
        Ok(()) => true,
        Err(TryLockError::WouldBlock) => false,
        // on a disk without locks, the run that created the file works
        Err(TryLockError::Error(_)) => is_new,
    };
    // the run before may have removed the file while this one waited for it
    Ok(is_locked && folder.is_file_at(file, CONTROL_FILE)?)
}

/// Fails if nobody may write in this folder. Only the lock file can be disappearing.
fn try_another_name(folder: &Folder) -> IoResult<()> {
    let name = new_copy("", &random(), 0);
    let _file = folder.create(&name, 0o600)?;
    folder.remove_file(&name)
}

fn refused(step: Step, error: Error, path: &Path) -> Refused {
    let control = in_folder(path, CONTROL_FILE);
    match (error.kind(), step) {
        (ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem, Step::Create) => Refused::NotWritable(error),
        (ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem, Step::Open) => {
            Refused::Problem(of_another_user(&control))
        }
        (ErrorKind::NotFound, _) => Refused::Gone,
        _ => Refused::Problem(explain(&control, error)),
    }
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

fn busy(path: &Path, waited: Duration) -> Problem {
    let message = format!(
        "another run of {PROGRAM} has been working in the folder {} for more than {waited:?}",
        path.display()
    );
    let control = path.join(CONTROL_FILE);
    let hint = format!(
        "wait until it is done and run the command again, or remove {} if no {PROGRAM} is running",
        control.display()
    );
    Problem::new("busy", message, hint)
}

#[cfg(test)]
mod tests {
    use super::super::refusal::tests::SYSTEM;
    use super::super::tests::{FORCE, TestFolder, expect, file, kill};
    use super::super::write;
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::fs;

    thread_local! {
        /// Some network disks have no locks.
        pub(super) static WITHOUT_LOCKS: Cell<bool> = const { Cell::new(false) };
        /// Runs once between opening the file and locking it.
        pub(super) static BEFORE_LOCK: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
        /// A test cannot create files of another user.
        pub(super) static OF_ANOTHER_USER: Cell<bool> = const { Cell::new(false) };
        /// What Windows answers before the first real try.
        static REFUSALS: RefCell<VecDeque<(Step, i32)>> = const { RefCell::new(VecDeque::new()) };
    }

    const DENIED: i32 = 5;
    const BUSY: i32 = 32;
    /// So many tries take longer than a file needs to disappear.
    const MANY: usize = 60;

    pub(super) fn refusal() -> Option<(Step, Error)> {
        let refused = REFUSALS.with_borrow_mut(VecDeque::pop_front);
        refused.map(|(step, code)| (step, Error::from_raw_os_error(code)))
    }

    /// Tries to take the lock on a Windows that first gives these answers.
    fn take_after(folder: &Path, wait: Duration, refusals: &[(Step, i32)]) -> Result<Control, Refused> {
        SYSTEM.set(Some("windows"));
        REFUSALS.set(refusals.iter().copied().collect());
        Control::take(&Folder::open(folder).unwrap(), folder, &Options { wait, ..FORCE })
    }

    #[test]
    fn one_refusal_after_a_long_time_of_waiting_is_not_believed() {
        let folder = TestFolder::new();
        let mut refusals = vec![(Step::Open, BUSY); MANY];
        refusals.extend([(Step::Create, DENIED), (Step::Open, DENIED)]);
        assert!(take_after(&folder, FORCE.wait, &refusals).is_ok());
        assert_eq!(folder.names(), [CONTROL_FILE]);
    }

    #[test]
    fn a_long_refusal_is_not_believed_if_another_file_can_be_written() {
        let folder = TestFolder::new();
        let refusals = [(Step::Create, DENIED); MANY];
        assert!(take_after(&folder, FORCE.wait, &refusals).is_ok());
        assert_eq!(folder.names(), [CONTROL_FILE]);
        // without an end it is a folder that others use
        fs::remove_file(folder.join(CONTROL_FILE)).unwrap();
        let taken = take_after(&folder, Duration::from_millis(50), &refusals);
        assert!(matches!(taken, Err(Refused::Problem(problem)) if problem.code == "busy"));
        assert!(folder.names().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_long_refusal_is_believed_if_no_file_can_be_written() {
        use std::os::unix::fs::PermissionsExt;
        if rustix::process::geteuid().is_root() {
            return;
        }
        let folder = TestFolder::new();
        let set_mode = |mode| fs::set_permissions(&*folder, fs::Permissions::from_mode(mode)).unwrap();
        set_mode(0o555);
        let taken = take_after(&folder, Duration::from_millis(50), &[(Step::Create, DENIED); MANY]);
        set_mode(0o755);
        let is_believed =
            matches!(taken, Err(Refused::NotWritable(error)) if error.kind() == ErrorKind::PermissionDenied);
        assert!(is_believed);
    }

    #[test]
    fn a_lock_file_that_can_never_be_opened_belongs_to_somebody() {
        let folder = TestFolder::new();
        let error = Error::from(ErrorKind::PermissionDenied);
        let refused = refused(Step::Open, error, &folder);
        assert!(matches!(refused, Refused::Problem(problem) if problem.message.contains("another user")));
        let taken = take_after(&folder, Duration::from_millis(50), &[(Step::Open, DENIED); MANY]);
        assert!(matches!(taken, Err(Refused::Problem(problem)) if problem.code != "busy"));
    }

    /// On Windows nobody else can open the file before it is closed, so this cannot happen there.
    #[cfg(unix)]
    #[test]
    fn the_lock_of_a_file_that_is_gone_is_worth_nothing() {
        let folder = TestFolder::new();
        let control = folder.add(CONTROL_FILE, "");
        let (path, other) = (control.clone(), std::rc::Rc::new(Cell::new(None)));
        let keep = other.clone();
        BEFORE_LOCK.set(Some(Box::new(move || {
            // the last run ends, and another one begins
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
            &["another run of confq has been working in the folder"],
        );
        assert_eq!(folder.names(), [CONTROL_FILE]);
        drop(other.take());
        write(&folder, vec![file("a.yml", "a")], &FORCE).unwrap();
        assert_eq!(folder.names(), ["a.yml"]);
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
