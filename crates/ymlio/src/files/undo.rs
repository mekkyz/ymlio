//! Keeps the old content of each write in a private folder, so that it can be taken back later.

use super::check::{Entry, What};
use super::folder::{create_private_file, create_private_folder, is_mine};
use super::journal::{Fingerprint, not_dash, or_dash, safe};
use super::name::{escape, random, unescape};
use super::run::Trace;
use super::{Expected, Options, Outcome, Planned, Problems, explain, secret, write_with_trace};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, ErrorKind, Read, Result as IoResult, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use ymlio_core::{Note, Problem};

const FIRST_LINE: &str = "ymlio undo 1";
const ENDING: &str = "undo";
const UNFINISHED_ENDING: &str = "new";
const CONTENTS: &str = "contents";

/// How much is kept. The oldest writes go first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Limits {
    /// All kept writes together in bytes.
    pub size: u64,
    /// The age of the oldest one.
    pub age: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            size: 64 << 20,
            age: Duration::from_secs(30 * 24 * 60 * 60),
        }
    }
}

/// The private folder with the old contents, one file for each write.
#[derive(Clone, Debug)]
pub struct Store {
    folder: PathBuf,
    limits: Limits,
    keeps_secrets: bool,
}

/// What a kept write did.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    /// It wrote something new.
    #[default]
    Write,
    /// It took a write back, so taking this one back does the write again.
    Undo,
}

/// One write that can be taken back.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Record {
    file: PathBuf,
    kind: Kind,
    time: u64,
    folder: PathBuf,
    /// So many levels of the folder itself were created.
    levels: usize,
    folders: Vec<String>,
    files: Vec<Kept>,
    contents_start: u64,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct Kept {
    name: String,
    before: Option<Fingerprint>,
    mode: u32,
    after: Option<Fingerprint>,
}

impl Store {
    /// The store in the place that the system has for the state of programs, `None` without a home folder.
    pub fn of_user() -> Option<Store> {
        state_folder(std::env::consts::OS, |name| std::env::var_os(name)).map(|folder| Store::at(folder.join("undo")))
    }

    /// A store in this folder, which is created at the first write.
    pub fn at(folder: impl Into<PathBuf>) -> Store {
        Store {
            folder: folder.into(),
            limits: Limits::default(),
            keeps_secrets: false,
        }
    }

    /// The same store with other limits.
    pub fn with_limits(mut self, limits: Limits) -> Store {
        self.limits = limits;
        self
    }

    /// The same store, also for files that look like they hold secrets.
    pub fn with_secrets(mut self) -> Store {
        self.keeps_secrets = true;
        self
    }

    /// Where the old contents are.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Keeps a write that is just done. If that is not possible the note says why, the write itself is fine.
    pub(super) fn keep(
        &self,
        kind: Kind,
        path: &Path,
        (folders, levels): (&[String], usize),
        entries: &[Entry],
    ) -> Result<(), Note> {
        let cannot = |reason: String| Note::new(format!("this write cannot be taken back later: {reason}"));
        let path = fs::canonicalize(path).map_err(|error| cannot(error.to_string()))?;
        let Some(folder) = path.to_str() else {
            return Err(cannot("the name of the folder is not UTF-8 text".into()));
        };
        let changed: Vec<&Entry> = entries.iter().filter(|entry| entry.is_changed_file()).collect();
        for entry in &changed {
            let Some(before) = entry.before.as_ref().filter(|_| !self.keeps_secrets) else {
                continue;
            };
            if let Some(reason) = secret::reason(&path.join(&entry.name), &before.content, before.found.mode) {
                let reason = format!(
                    "{} looks like it holds a secret, {reason}",
                    super::name::shown(&entry.name)
                );
                return Err(cannot(reason));
            }
        }
        let size: u64 = changed
            .iter()
            .filter_map(|entry| Some(entry.before.as_ref()?.content.len() as u64))
            .sum();
        if size > self.limits.size {
            return Err(cannot(format!(
                "the old files are larger than {} MB",
                self.limits.size >> 20
            )));
        }
        let mut head = format!(
            "{FIRST_LINE}\nkind {}\nfolder {}\nlevels {levels}\n",
            match kind {
                Kind::Write => "write",
                Kind::Undo => "undo",
            },
            escape(folder)
        );
        for folder in folders {
            head.push_str(&format!("folder\t{}\n", escape(folder)));
        }
        for entry in &changed {
            let before = entry.before.as_ref().map(|before| Fingerprint::of(&before.content));
            let mode = entry.before.as_ref().map_or(0, |before| before.found.mode);
            let after = entry.content().map(Fingerprint::of);
            let (before, after) = (or_dash(&before), or_dash(&after));
            head.push_str(&format!("file\t{before}\t{mode:o}\t{after}\t{}\n", escape(&entry.name)));
        }
        head.push_str(&format!("{CONTENTS}\n"));
        let contents = changed
            .iter()
            .filter_map(|entry| Some(entry.before.as_ref()?.content.as_slice()));
        self.add(&head, contents)
            .map_err(|error| cannot(explain(&self.folder.to_string_lossy(), error).message))
    }

    fn add<'content>(&self, head: &str, contents: impl Iterator<Item = &'content [u8]>) -> IoResult<()> {
        let existing = self.folder.ancestors().find(|folder| folder.exists());
        if !existing.is_some_and(is_mine) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        create_private_folder(&self.folder)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let newest = self.files().first().map_or(0, |(time, _)| *time);
        // the clock may have been turned back
        let time = u64::try_from(now).unwrap_or(u64::MAX).max(newest.saturating_add(1));
        let file = self.folder.join(format!("{time:020}-{}.{UNFINISHED_ENDING}", random()));
        let result = write_parts(&file, head, contents).and_then(|()| fs::rename(&file, file.with_extension(ENDING)));
        if result.is_err() {
            let _ = fs::remove_file(&file);
        }
        self.remove_old(time);
        result
    }

    /// Removes what is too old or too much. Another run may do the same at the same time.
    fn remove_old(&self, now: u64) {
        let oldest = now.saturating_sub(u64::try_from(self.limits.age.as_nanos()).unwrap_or(u64::MAX));
        let mut size = 0_u64;
        for (time, file) in self.files() {
            size = size.saturating_add(fs::metadata(&file).map_or(0, |found| found.len()));
            if time < oldest || size > self.limits.size {
                let _ = fs::remove_file(file);
            }
        }
        for (time, file) in self.files_with(UNFINISHED_ENDING) {
            const ONE_DAY: u64 = 24 * 60 * 60 * 1_000_000_000;
            if time < now.saturating_sub(ONE_DAY) {
                let _ = fs::remove_file(file);
            }
        }
    }

    fn files(&self) -> Vec<(u64, PathBuf)> {
        self.files_with(ENDING)
    }

    /// The newest one first.
    fn files_with(&self, ending: &str) -> Vec<(u64, PathBuf)> {
        let Ok(found) = fs::read_dir(&self.folder) else {
            return Vec::new();
        };
        let time_of = |file: &Path| file.file_stem()?.to_str()?.split_once('-')?.0.parse().ok();
        let files = found.filter_map(|file| Some(file.ok()?.path()));
        let mut files: Vec<(u64, PathBuf)> = files
            .filter(|file| file.extension().is_some_and(|extension| extension == ending))
            .filter_map(|file| Some((time_of(&file)?, file)))
            .collect();
        files.sort_by(|first, second| second.cmp(first));
        files
    }

    /// All writes that can be taken back, the newest one first. Damaged files are left out.
    pub fn records(&self) -> impl Iterator<Item = Record> {
        self.files()
            .into_iter()
            .filter_map(|(time, file)| Record::read(time, file))
    }

    /// The last write of this kind that changed the file, or something below the folder.
    pub fn last(&self, place: &Path, kind: Kind) -> Option<Record> {
        let place = real_place(place);
        self.records()
            .find(|record| record.kind == kind && record.places().any(|file| file.starts_with(&place)))
    }

    /// Brings back what was there before this write: all files or none. Files that somebody changed since are only
    /// replaced by force. What was there until now is kept, so taking back can be taken back too.
    pub fn take_back(&self, record: &Record, options: &Options) -> Result<Outcome, Problems> {
        let contents = record.contents()?;
        let mut planned: Vec<Planned> = record
            .files
            .iter()
            .zip(contents)
            .map(|(file, content)| Planned {
                name: file.name.clone(),
                what: content.map_or(What::Nothing, What::File),
                mode: file.before.map(|_| file.mode),
                expected: if options.force {
                    Expected::Anything
                } else {
                    Expected::Print(file.after)
                },
                is_named: true,
            })
            .collect();
        let trace = match record.kind {
            Kind::Write => Trace {
                kind: Kind::Undo,
                folders: record.folders.clone(),
                levels: record.levels,
                ..Trace::default()
            },
            Kind::Undo => {
                planned.extend(record.folders.iter().map(Planned::folder));
                Trace::default()
            }
        };
        let options = Options {
            undo: Some(self),
            ..*options
        };
        let outcome = write_with_trace(&record.folder, planned, &options, trace)?;
        if !options.dry_run {
            // if it stays, taking it back again changes nothing
            let _ = fs::remove_file(&record.file);
        }
        Ok(outcome)
    }

    /// Forgets all old contents and says how many writes they came from.
    pub fn clear(&self) -> Result<usize, Problem> {
        let files = self.files();
        for (_, file) in files.iter().chain(&self.files_with(UNFINISHED_ENDING)) {
            match fs::remove_file(file) {
                Err(error) if error.kind() != ErrorKind::NotFound => {
                    return Err(explain(&file.to_string_lossy(), error));
                }
                _ => {}
            }
        }
        Ok(files.len())
    }
}

impl Record {
    /// What the write did.
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// When it was.
    pub fn time(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_nanos(self.time)
    }

    /// The target folder with its whole path.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// All files that changed, with their whole paths.
    pub fn places(&self) -> impl Iterator<Item = PathBuf> {
        self.files.iter().map(|file| self.folder.join(&file.name))
    }

    /// The old content of each file in the order of [`Record::places`], `None` if it did not exist.
    pub fn contents(&self) -> Result<Vec<Option<Vec<u8>>>, Problem> {
        let read = || {
            let mut file = File::open(&self.file)?;
            file.seek(SeekFrom::Start(self.contents_start))?;
            let mut contents = Vec::new();
            for kept in &self.files {
                let Some(print) = kept.before else {
                    contents.push(None);
                    continue;
                };
                let mut content = Vec::new();
                Read::by_ref(&mut file).take(print.length).read_to_end(&mut content)?;
                if Fingerprint::of(&content) != print {
                    return Err(std::io::Error::new(ErrorKind::InvalidData, "it is damaged"));
                }
                contents.push(Some(content));
            }
            Ok(contents)
        };
        read().map_err(|error| explain(&self.file.to_string_lossy(), error))
    }

    fn read(time: u64, file: PathBuf) -> Option<Record> {
        let mut reader = BufReader::new(File::open(&file).ok()?);
        let mut contents_start = 0;
        let mut next = || {
            let mut line = String::new();
            contents_start += reader.read_line(&mut line).ok()? as u64;
            line.strip_suffix('\n').map(str::to_owned)
        };
        if next()? != FIRST_LINE {
            return None;
        }
        let kind = match next()?.as_str() {
            "kind write" => Kind::Write,
            "kind undo" => Kind::Undo,
            _ => return None,
        };
        let folder = PathBuf::from(unescape(next()?.strip_prefix("folder ")?)?);
        let levels = next()?.strip_prefix("levels ")?.parse().ok()?;
        let (mut folders, mut files) = (Vec::new(), Vec::new());
        loop {
            let line = next()?;
            let fields: Vec<&str> = line.split('\t').collect();
            match fields.as_slice() {
                [CONTENTS] => break,
                ["folder", name] => folders.push(safe(name)?),
                ["file", before, mode, after, name] => files.push(Kept {
                    name: safe(name)?,
                    before: not_dash(before)?,
                    mode: u32::from_str_radix(mode, 8).ok()? & 0o777,
                    after: not_dash(after)?,
                }),
                _ => return None,
            }
        }
        folder.is_absolute().then_some(Record {
            file,
            kind,
            time,
            folder,
            levels,
            folders,
            files,
            contents_start,
        })
    }
}

fn write_parts<'content>(file: &Path, head: &str, contents: impl Iterator<Item = &'content [u8]>) -> IoResult<()> {
    let mut file = create_private_file(file)?;
    file.write_all(head.as_bytes())?;
    for content in contents {
        file.write_all(content)?;
    }
    file.sync_all()
}

/// The folder for the state of this program: the XDG rules on Linux, and the own places of macOS and Windows.
fn state_folder(system: &str, variable: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let absolute = |name| variable(name).map(PathBuf::from).filter(|folder| folder.is_absolute());
    let parent = match system {
        "windows" => absolute("LOCALAPPDATA"),
        "macos" => absolute("HOME").map(|home| home.join("Library").join("Application Support")),
        _ => absolute("XDG_STATE_HOME").or_else(|| Some(absolute("HOME")?.join(".local").join("state"))),
    };
    Some(parent?.join("ymlio"))
}

/// The real path, also for something that does not exist any more.
fn real_place(place: &Path) -> PathBuf {
    let place = std::path::absolute(place).unwrap_or_else(|_| place.into());
    for folder in place.ancestors() {
        if let (Ok(real), Ok(rest)) = (fs::canonicalize(folder), place.strip_prefix(folder)) {
            return if rest.as_os_str().is_empty() {
                real
            } else {
                real.join(rest)
            };
        }
    }
    place
}

// the examples are paths of Unix
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn each_system_has_its_own_place() {
        let find = |system, variables: &[(&str, &str)]| {
            let get = |name: &str| {
                variables
                    .iter()
                    .find(|(known, _)| *known == name)
                    .map(|(_, value)| value.into())
            };
            state_folder(system, get).map(|folder| folder.to_string_lossy().into_owned())
        };
        let home = ("HOME", "/home/a");
        for (system, variables, expected) in [
            ("linux", vec![home], Some("/home/a/.local/state/ymlio")),
            ("linux", vec![home, ("XDG_STATE_HOME", "/state")], Some("/state/ymlio")),
            (
                "linux",
                vec![home, ("XDG_STATE_HOME", "state")],
                Some("/home/a/.local/state/ymlio"),
            ),
            (
                "linux",
                vec![home, ("XDG_STATE_HOME", "")],
                Some("/home/a/.local/state/ymlio"),
            ),
            ("linux", vec![], None),
            (
                "macos",
                vec![home, ("XDG_STATE_HOME", "/state")],
                Some("/home/a/Library/Application Support/ymlio"),
            ),
            ("windows", vec![home, ("LOCALAPPDATA", "/local")], Some("/local/ymlio")),
            ("windows", vec![home], None),
        ] {
            assert_eq!(find(system, &variables).as_deref(), expected, "{system} {variables:?}");
        }
    }
}
