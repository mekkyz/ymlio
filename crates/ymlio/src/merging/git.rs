//! Questions to git about its settings and its attributes.

use super::setup::Place;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};
use ymlio_core::{Problem, Result};

fn file_problem(file: &Path, error: &std::io::Error) -> Problem {
    Problem::new("file-access", format!("{}: {error}", file.display()), "")
}

/// Bytes from git as a path.
pub(super) fn to_path(bytes: &[u8]) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(OsStr::from_bytes(bytes))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
    }
}

/// An empty repository that only answers questions. It goes at the end.
#[derive(Debug)]
pub(super) struct Probe(PathBuf);

impl Probe {
    pub(super) fn new() -> Result<Probe> {
        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let name = format!("ymlio-{}-{}", std::process::id(), time.as_nanos());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir(&folder).map_err(|error| file_problem(&folder, &error))?;
        let probe = Probe(folder);
        for part in ["objects", "refs", "info", "work"] {
            let part = probe.0.join(part);
            fs::create_dir(&part).map_err(|error| file_problem(&part, &error))?;
        }
        probe.write("HEAD", b"ref: refs/heads/main\n")?;
        Ok(probe)
    }

    fn write(&self, name: &str, content: &[u8]) -> Result<PathBuf> {
        let file = self.0.join(name);
        fs::write(&file, content).map_err(|error| file_problem(&file, &error))?;
        Ok(file)
    }

    /// A folder without any file.
    pub(super) fn empty_folder(&self) -> PathBuf {
        self.0.join("work")
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        // what stays is in the folder for temporary files
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) struct Git<'a> {
    pub(super) place: &'a Place,
    pub(super) probe: &'a Probe,
}

impl Git<'_> {
    /// Starts git in the repository, or in the empty one.
    fn command(&self) -> Command {
        let mut command = Command::new("git");
        match self.place {
            Place::Repository(folder) => command.arg("-C").arg(folder),
            Place::Everywhere => command.arg("--git-dir").arg(&self.probe.0),
        };
        command.args(["-c", "core.fsmonitor=false"]);
        command
    }

    /// What git prints, `None` if it ends with this code.
    fn run(mut command: Command, nothing: Option<i32>) -> Result<Option<Vec<u8>>> {
        let output = command.env("LC_ALL", "C").output().map_err(|error| {
            let message = format!("git could not be started: {error}");
            Problem::new("no-git", message, "install git first")
        })?;
        if output.status.success() {
            return Ok(Some(output.stdout));
        }
        if nothing.is_some() && output.status.code() == nothing {
            return Ok(None);
        }
        let reason = String::from_utf8_lossy(&output.stderr);
        let reason = reason.trim().trim_start_matches("fatal: ");
        if reason.starts_with("not a git repository") {
            let hint = "go into a repository, or use --global for all repositories";
            let message = "this folder is in no git repository";
            return Err(Problem::new("no-repository", message, hint));
        }
        Err(Problem::new("git", format!("git said: {reason}"), ""))
    }

    pub(super) fn ask(&self, arguments: &[&str], nothing: Option<i32>) -> Result<Option<Vec<u8>>> {
        let mut command = self.command();
        command.args(arguments).stdin(Stdio::null());
        Git::run(command, nothing)
    }

    fn line(&self, arguments: &[&str], nothing: Option<i32>) -> Result<Option<Vec<u8>>> {
        let answer = self.ask(arguments, nothing)?;
        Ok(answer.map(|answer| answer.strip_suffix(b"\n").unwrap_or(&answer).to_vec()))
    }

    /// How git merges some files of the repository, in the words of git.
    pub(super) fn merges_now(&self, top: &Path, names: &[&str]) -> Result<Vec<Vec<u8>>> {
        let mut command = Command::new("git");
        command.arg("-C").arg(top).args(["-c", "core.fsmonitor=false"]);
        command
            .args(["check-attr", "-z", "merge", "--"])
            .args(names)
            .stdin(Stdio::null());
        let answer = Git::run(command, None)?.unwrap_or_default();
        let fields: Vec<&[u8]> = answer.split(|byte| *byte == 0).collect();
        Ok(fields
            .as_chunks::<3>()
            .0
            .iter()
            .map(|[_, _, value]| value.to_vec())
            .collect())
    }

    pub(super) fn scope(&self) -> &'static str {
        match self.place {
            Place::Repository(_) => "--local",
            Place::Everywhere => "--global",
        }
    }

    /// The values of a setting in the file that ymlio changes.
    pub(super) fn own_values(&self, key: &str) -> Result<Vec<String>> {
        let answer = self.ask(&["config", self.scope(), "-z", "--get-all", key], Some(1))?;
        let answer = answer.unwrap_or_default();
        let values = answer.split(|byte| *byte == 0).filter(|value| !value.is_empty());
        Ok(values
            .map(|value| String::from_utf8_lossy(value).into_owned())
            .collect())
    }

    /// The value that counts, wherever it comes from.
    pub(super) fn value(&self, key: &str) -> Result<Option<String>> {
        let answer = self.line(&["config", "--includes", "--get", key], Some(1))?;
        Ok(answer.map(|answer| String::from_utf8_lossy(&answer).into_owned()))
    }

    /// The file with the settings, as git finds it.
    pub(super) fn settings_file(&self) -> Result<PathBuf> {
        match self.place {
            Place::Repository(_) => Ok(self.folder()?.join("config")),
            Place::Everywhere => {
                let listed = self.ask(&["config", "--global", "--list", "--show-origin", "-z"], Some(128))?;
                let first = listed.iter().flat_map(|list| list.split(|byte| *byte == 0)).next();
                match first.and_then(|first| first.strip_prefix(b"file:")) {
                    Some(file) => Ok(to_path(file)),
                    None => Ok(home()?.join(".gitconfig")),
                }
            }
        }
    }

    /// The folder `.git`, the common one for several working folders.
    fn folder(&self) -> Result<PathBuf> {
        let answer = self.line(&["rev-parse", "--git-common-dir"], None)?.unwrap_or_default();
        let around = match self.place {
            Place::Repository(folder) => folder.clone(),
            Place::Everywhere => PathBuf::new(),
        };
        Ok(around.join(to_path(&answer)))
    }

    /// The top of the working folder, `None` in a repository without one.
    pub(super) fn top(&self) -> Result<Option<PathBuf>> {
        if *self.place == Place::Everywhere {
            return Ok(None);
        }
        let top = self.line(&["rev-parse", "--show-toplevel"], Some(128))?;
        Ok(top.map(|top| to_path(&top)))
    }

    /// The file for all repositories of this person, as every setting together names it. `None` if git reads none.
    pub(super) fn personal_attributes(&self) -> Result<Option<PathBuf>> {
        let given = self.line(
            &["config", "--includes", "--type=path", "--get", "core.attributesFile"],
            Some(1),
        )?;
        if let Some(given) = given {
            return Ok((!given.is_empty()).then(|| to_path(&given)));
        }
        let folder = match std::env::var_os("XDG_CONFIG_HOME").filter(|folder| !folder.is_empty()) {
            Some(folder) => PathBuf::from(folder),
            None => home()?.join(".config"),
        };
        Ok(Some(folder.join("git").join("attributes")))
    }

    /// The file that ymlio changes.
    pub(super) fn attributes_file(&self) -> Result<PathBuf> {
        match self.place {
            Place::Repository(_) => Ok(self.folder()?.join("info").join("attributes")),
            Place::Everywhere => self.personal_attributes()?.ok_or_else(|| {
                let message =
                    "the setting core.attributesFile of git is empty, so git reads no attributes for all repositories";
                Problem::new("git", message, "take it out, or name a file there")
            }),
        }
    }

    /// Names of files that git knows, with zeros between them.
    pub(super) fn files(top: &Path, patterns: &[&str]) -> Result<Vec<Vec<u8>>> {
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(top)
            .args(["-c", "core.fsmonitor=false", "ls-files", "-z", "--"]);
        let answer = Git::run(
            {
                command.args(patterns).stdin(Stdio::null());
                command
            },
            None,
        )?;
        let answer = answer.unwrap_or_default();
        let names = answer.split(|byte| *byte == 0).filter(|name| !name.is_empty());
        Ok(names.map(<[u8]>::to_vec).collect())
    }

    /// How git would merge some files of a folder, if the strongest and the weakest file with attributes had this content.
    pub(super) fn merges_of(
        &self,
        top: &Path,
        strongest: &[u8],
        weakest: &[u8],
        names: &[Vec<u8>],
    ) -> Result<Vec<Vec<u8>>> {
        self.probe.write("info/attributes", strongest)?;
        let mut asked = Vec::new();
        for name in names {
            asked.extend_from_slice(name);
            asked.push(0);
        }
        let asked = self.probe.write("names", &asked)?;
        let asked = fs::File::open(&asked).map_err(|error| file_problem(&asked, &error))?;
        let weakest = self.probe.write("weakest", weakest)?;
        let mut setting = std::ffi::OsString::from("core.attributesFile=");
        setting.push(weakest);
        let mut command = Command::new("git");
        command.arg("-C").arg(top).arg("--git-dir").arg(&self.probe.0);
        command.arg("--work-tree").arg(top).arg("-c").arg(setting);
        command.args(["check-attr", "-z", "--stdin", "merge"]).stdin(asked);
        let answer = Git::run(command, None)?.unwrap_or_default();
        let fields: Vec<&[u8]> = answer.split(|byte| *byte == 0).collect();
        let values = fields.as_chunks::<3>().0.iter().map(|[_, _, value]| match *value {
            b"unspecified" => b"!merge".to_vec(),
            b"set" => b"merge".to_vec(),
            b"unset" => b"-merge".to_vec(),
            value => [b"merge=", value].concat(),
        });
        Ok(values.collect())
    }
}

fn home() -> Result<PathBuf> {
    std::env::home_dir().ok_or_else(|| Problem::new("no-home", "there is no home folder", "set the variable HOME"))
}

/// The first program with this name in the path.
pub(super) fn in_path(name: &str) -> Option<PathBuf> {
    let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|folder| folder.join(&name))
        .find(|file| is_program(file))
}

#[cfg(unix)]
fn is_program(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(file).is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_program(file: &Path) -> bool {
    file.is_file()
}
