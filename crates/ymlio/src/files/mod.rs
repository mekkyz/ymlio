//! Safe file access. A plan of writes is checked as a whole, then all of it is written or nothing.
//!
//! - Names below the target folder never lead out of it, not by `..`, not by a link, and not if somebody puts a link
//!   there meanwhile. A file that the person named is different: there a link is followed.
//! - One run after the other works in a folder. The lock ends with its process, also if that is killed.
//! - A killed run leaves notes and copies. The next run in this folder takes its changes back and removes the rests.
//!   Notes of somebody else change nothing, they could come from a repository.

mod check;
mod control;
mod folder;
mod journal;
mod key;
mod name;
mod run;
mod stopped;
#[cfg(test)]
mod tests;

pub use name::{folded, is_own};
pub use stopped::StoppedRuns;

use check::{Entry, What};
use control::{Control, Look};
use folder::{Folder, is_in_the_way};
use journal::{Journal, Left};
use run::{Interruption, Session};
use std::fmt;
use std::fs;
use std::io::{Error, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use ymlio_core::{Note, Problem};

/// One file or folder that is planned below the target folder.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Planned {
    name: String,
    what: What,
    mode: Option<u32>,
    expected: Expected,
    /// The person gave this name, so it may be an unusual one.
    is_named: bool,
}

/// What has to be there before.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Expected {
    /// Something else is only overwritten by force.
    Anything,
    Content(Vec<u8>),
}

impl Planned {
    /// A file with its whole content. The name is relative to the target folder, with `/` between folders.
    pub fn file(name: impl Into<String>, content: impl Into<Vec<u8>>) -> Planned {
        Planned::new(name.into(), What::File(content.into()))
    }

    /// A folder, even if no file comes into it.
    pub fn folder(name: impl Into<String>) -> Planned {
        Planned::new(name.into(), What::Folder)
    }

    /// A file that goes.
    pub fn removal(name: impl Into<String>) -> Planned {
        Planned::new(name.into(), What::Nothing)
    }

    fn new(name: String, what: What) -> Planned {
        Planned {
            name,
            what,
            mode: None,
            expected: Expected::Anything,
            is_named: false,
        }
    }

    /// Gives the file these rights. Without them an old file keeps its own and a new one gets [`Options::new_mode`].
    pub fn with_mode(mut self, mode: u32) -> Planned {
        self.mode = Some(mode);
        self
    }

    /// The new content was made from this old one. The file is only replaced if it still holds it, and then without force.
    pub fn made_from(mut self, content: impl Into<Vec<u8>>) -> Planned {
        self.expected = Expected::Content(content.into());
        self
    }
}

/// How a plan is written.
#[derive(Clone, Copy, Debug)]
pub struct Options<'a> {
    /// Overwrite files that hold something else.
    pub force: bool,
    /// Check everything and write nothing.
    pub dry_run: bool,
    /// The rights of new files, less what the umask takes away.
    pub new_mode: u32,
    /// How long to wait for another run in the same folder.
    pub wait: Duration,
    /// Becomes true if the person wants to stop, then everything is as it was before.
    pub stop: Option<&'a AtomicBool>,
}

impl Default for Options<'_> {
    fn default() -> Self {
        let wait = Duration::from_secs(30);
        Options {
            force: false,
            dry_run: false,
            new_mode: 0o644,
            wait,
            stop: None,
        }
    }
}

impl Options<'_> {
    fn is_stopped(&self) -> bool {
        self.stop.is_some_and(|stop| stop.load(Ordering::Relaxed))
    }
}

/// What happens to one file or folder.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// It is new.
    Create,
    /// It gets another content.
    Overwrite,
    /// It goes.
    Remove,
    /// It is already as it should be and is not touched.
    Unchanged,
}

/// What happened to one planned file or folder. The name of a folder ends with `/`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Written {
    /// The cleaned name below the target folder.
    pub name: String,
    /// What happened.
    pub action: Action,
}

/// The result of a plan, in the order of the plan.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Outcome {
    /// Every planned file and folder.
    pub files: Vec<Written>,
    /// What is worth knowing.
    pub notes: Vec<Note>,
}

impl Outcome {
    /// True if everything was already as planned.
    pub fn is_unchanged(&self) -> bool {
        self.files.iter().all(|file| file.action == Action::Unchanged)
    }
}

/// Everything that is wrong with a plan. Nothing was written then.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Problems(pub Vec<Problem>);

impl From<Problem> for Problems {
    fn from(problem: Problem) -> Self {
        Problems(vec![problem])
    }
}

impl fmt::Display for Problems {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        const MOST_SHOWN: usize = 10;
        for (number, problem) in self.0.iter().take(MOST_SHOWN).enumerate() {
            let line_break = if number == 0 { "" } else { "\n" };
            write!(formatter, "{line_break}{problem}: {}", problem.hint)?;
        }
        match self.0.len().saturating_sub(MOST_SHOWN) {
            0 => Ok(()),
            hidden => write!(formatter, "\nand {hidden} more problems"),
        }
    }
}

impl std::error::Error for Problems {}

/// Checks all planned files and then writes them below the folder. After a problem the folder is as it was before.
pub fn write(folder: &Path, planned: Vec<Planned>, options: &Options) -> Result<Outcome, Problems> {
    write_or_interrupt(folder, planned, options, None)
}

fn write_or_interrupt(
    folder: &Path,
    planned: Vec<Planned>,
    options: &Options,
    interruption: Option<Interruption>,
) -> Result<Outcome, Problems> {
    let folder = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    let mut entries = check::names(planned, options.new_mode, cfg!(windows))?;
    if entries.is_empty() {
        return Ok(Outcome::default());
    }
    if options.dry_run {
        return dry_run(folder, entries, options);
    }
    if let Some(outcome) = unchanged(folder, &mut entries, options) {
        return Ok(outcome);
    }
    Session::open(folder, options)?.write(entries, interruption)
}

/// Finds out without any trace in the folder if there is nothing to write.
fn unchanged(path: &Path, entries: &mut [Entry], options: &Options) -> Option<Outcome> {
    let folder = Folder::open(path).ok()?;
    if folder.look(name::CONTROL_FILE).ok()?.is_some() {
        return None;
    }
    check::entries(&folder, path, entries, options.force).ok()?;
    Some(check::outcome(entries, Vec::new())).filter(Outcome::is_unchanged)
}

fn dry_run(path: &Path, mut entries: Vec<Entry>, options: &Options) -> Result<Outcome, Problems> {
    if check::folder(path)?.is_some() {
        check::entries_without_folder(path, &mut entries)?;
        return Ok(check::outcome(&entries, Vec::new()));
    }
    let folder = Folder::open(path).map_err(|error| explain(&path.to_string_lossy(), error))?;
    check::entries(&folder, path, &mut entries, options.force)?;
    let mut notes: Vec<Note> = unfinished_in(&folder, path).into_iter().collect();
    notes.extend(check::notes(path, &entries));
    Ok(check::outcome(&entries, notes))
}

/// Writes one file that the person named. A link is followed, so the real file changes and the link stays.
/// `made_from` is the old content that the new one was made from, if the caller has read it.
pub fn write_file(
    file: &Path,
    content: Vec<u8>,
    made_from: Option<Vec<u8>>,
    options: &Options,
) -> Result<Outcome, Problems> {
    let (folder, name) = resolve(file)?;
    write(&folder, vec![named(name, content, made_from)], options)
}

/// Changes one file that the person named. Nobody else can write between reading and writing,
/// so several runs can change the same file at the same time and no change is lost.
pub fn change_file(
    file: &Path,
    options: &Options,
    change: impl FnOnce(&[u8]) -> Result<Vec<u8>, Problem>,
) -> Result<Outcome, Problems> {
    let (folder, name) = resolve(file)?;
    if options.dry_run {
        let old = read_file(file)?;
        return write(&folder, vec![named(name, change(&old)?, Some(old))], options);
    }
    read_file(file)?;
    let session = Session::open(&folder, options)?;
    let old = session
        .read(&name)
        .map_err(|error| explain(&file.to_string_lossy(), error))?;
    let entries = check::names(
        vec![named(name, change(&old)?, Some(old))],
        options.new_mode,
        cfg!(windows),
    )?;
    session.write(entries, None)
}

fn named(name: String, content: Vec<u8>, made_from: Option<Vec<u8>>) -> Planned {
    let expected = made_from.map_or(Expected::Anything, Expected::Content);
    Planned {
        expected,
        is_named: true,
        ..Planned::file(name, content)
    }
}

/// Reads a file or a pipe such as `<(command)`, but no device, because many of them never end.
pub fn read_content(place: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = fs::File::open(place)?;
    let mut content = Vec::new();
    if is_device(&file.metadata()?) {
        // git names /dev/null for a file that is not there
        return match file.read(&mut [0])? {
            0 => Ok(content),
            _ => Err(Error::other("this is a device and no file")),
        };
    }
    file.read_to_end(&mut content)?;
    Ok(content)
}

#[cfg(unix)]
fn is_device(found: &fs::Metadata) -> bool {
    use std::os::unix::fs::FileTypeExt;
    found.file_type().is_char_device() || found.file_type().is_block_device()
}

#[cfg(not(unix))]
fn is_device(_found: &fs::Metadata) -> bool {
    false
}

/// Reads a file that the person named.
pub fn read_file(file: &Path) -> Result<Vec<u8>, Problem> {
    let shown = file.display();
    read_content(file).map_err(|error| match error.kind() {
        ErrorKind::NotFound => {
            let message = format!("there is no file {shown}");
            Problem::new("no-file", message, "check the name and the folder you are in")
        }
        _ if file.is_dir() => Problem::new("folder", format!("{shown} is a folder"), "name a file in it"),
        _ => explain(&file.to_string_lossy(), error),
    })
}

/// Says if a run works in this folder right now, or if one was killed there and its changes are not taken back yet.
/// Whoever reads all files of a folder should ask this first.
pub fn unfinished(folder: &Path) -> Option<Note> {
    unfinished_in(&Folder::open(folder).ok()?, folder)
}

fn unfinished_in(folder: &Folder, path: &Path) -> Option<Note> {
    let path = path.display();
    let message = match Control::look(folder) {
        Ok(Look::Working) => format!("another run of ymlio is writing into the folder {path}"),
        Ok(Look::Stopped(notes)) if Journal::read(&notes) != Left::Nothing => {
            format!("a run of ymlio was stopped in the middle of writing into {path}, the next change there repairs it")
        }
        _ => return None,
    };
    Some(Note::new(message))
}

/// Finishes or takes back what a killed run has begun in this folder, and removes its rests. Every write does this first.
pub fn repair(folder: &Path, options: &Options) -> Result<Vec<Note>, Problems> {
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    Ok(Session::open(folder, options)?.into_notes())
}

/// The folder and the name of a file that the person named. The last link is followed.
fn resolve(file: &Path) -> Result<(PathBuf, String), Problem> {
    let shown = file.display();
    let is_folder = || Problem::new("folder", format!("{shown} is a folder"), "add a file name");
    let text = file.as_os_str().as_encoded_bytes();
    if text.ends_with(b"/") || cfg!(windows) && text.ends_with(b"\\") {
        return Err(is_folder());
    }
    let is_link = fs::symlink_metadata(file).is_ok_and(|found| found.file_type().is_symlink());
    let real = match is_link.then(|| fs::canonicalize(file)) {
        Some(Err(_)) => {
            let message = format!("{shown} is a symbolic link that leads to nothing");
            return Err(Problem::new("link", message, "remove it or choose another name"));
        }
        Some(Ok(real)) => real,
        None => file.to_path_buf(),
    };
    let name = real.file_name().ok_or_else(is_folder)?;
    let Some(name) = name.to_str() else {
        return Err(Problem::new(
            "file-name",
            format!("the file name {shown} is not UTF-8 text"),
            "choose another name",
        ));
    };
    let folder = real.parent().filter(|folder| !folder.as_os_str().is_empty());
    Ok((folder.unwrap_or(Path::new(".")).to_path_buf(), name.into()))
}

fn stopped() -> Problem {
    Problem::new("stopped", "stopped", "run the command again to write the files")
}

/// What a message of the system means for a person.
fn explain(name: &str, error: Error) -> Problem {
    let name = name::shown(name);
    let (message, hint) = match error.kind() {
        ErrorKind::PermissionDenied => (
            format!("no permission for {name}"),
            "change its permissions or choose another place",
        ),
        ErrorKind::ReadOnlyFilesystem => (
            format!("{name} is on a disk that can only be read"),
            "choose another place",
        ),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => (
            format!("there is no space left for {name}"),
            "free some space and run the command again",
        ),
        ErrorKind::ResourceBusy => {
            let message = format!("{name} cannot be replaced, the system uses it as a place of its own");
            (
                message,
                "if it is mounted into a container, mount its folder and not the single file",
            )
        }
        _ if is_in_the_way(&error) => (
            format!("there is a symbolic link or a file on the way to {name}"),
            "remove it or choose another place",
        ),
        _ => {
            let text = error.to_string();
            let text = text.split(" (os error").next().unwrap_or_default().to_lowercase();
            (
                format!("{name} cannot be used: {text}"),
                "check the file and run the command again",
            )
        }
    };
    Problem::new("file-access", message, hint)
}
