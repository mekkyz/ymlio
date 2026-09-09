//! Questions to git, and its settings.

use crate::history::{find_program, git_stopped};
use confq_core::program::PROGRAM;
use confq_core::{Problem, Result};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

pub(super) struct Git {
    program: PathBuf,
}

pub(super) fn output_of(mut command: Command) -> Result<Output> {
    let output = command.output();
    output.map_err(|error| Problem::new("no-git", format!("git cannot be started: {error}"), ""))
}

pub(super) fn explain(output: &Output) -> Problem {
    let message = String::from_utf8_lossy(&output.stderr);
    if message.contains("not a git repository") {
        return Problem::new(
            "no-repository",
            "this folder is in no git repository",
            "go into one, or use --global for all of yours",
        );
    }
    let first = message.lines().find(|line| !line.trim().is_empty()).unwrap_or_default();
    let first = first.trim_start_matches("fatal: ").trim_start_matches("error: ");
    git_stopped(first, output.status)
}

/// A path as git prints it.
fn to_path(bytes: &[u8]) -> PathBuf {
    #[cfg(unix)]
    return PathBuf::from(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(bytes));
    #[cfg(not(unix))]
    return PathBuf::from(String::from_utf8_lossy(bytes).into_owned());
}

impl Git {
    pub(super) fn new() -> Result<Git> {
        let search = std::env::var_os("PATH").unwrap_or_default();
        let program = find_program(&search).ok_or_else(|| {
            Problem::new(
                "no-git",
                "the program git is not installed",
                format!("{PROGRAM} merge starts from the merge of git, so install it first"),
            )
        })?;
        Ok(Git { program })
    }

    pub(super) fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.env("LC_ALL", "C").stdin(Stdio::null());
        command
    }

    /// What git prints. `None` if it ends with 1, which means that there is no such thing.
    pub(super) fn ask(&self, arguments: &[&str]) -> Result<Option<Vec<u8>>> {
        let mut command = self.command();
        command.args(arguments);
        Git::answer_of(command)
    }

    fn answer_of(command: Command) -> Result<Option<Vec<u8>>> {
        let output = output_of(command)?;
        match output.status.code() {
            Some(0) => Ok(Some(output.stdout)),
            Some(1) => Ok(None),
            _ => Err(explain(&output)),
        }
    }

    /// Such as `[2, 43]`, `None` if it is not clear.
    pub(super) fn version(&self) -> Result<Option<[u32; 2]>> {
        let answer = self.ask(&["version"])?.unwrap_or_default();
        let text = String::from_utf8_lossy(&answer);
        let numbers = text.split_whitespace().nth(2).unwrap_or_default().split('.');
        let numbers: Vec<_> = numbers.map_while(|number| number.parse().ok()).collect();
        Ok(numbers.first_chunk().copied())
    }

    /// Several answers of `-z`.
    pub(super) fn ask_list(&self, arguments: &[&str]) -> Result<Vec<String>> {
        let answer = self.ask(arguments)?.unwrap_or_default();
        let text = String::from_utf8_lossy(&answer);
        Ok(text.split_terminator('\0').map(str::to_string).collect())
    }

    pub(super) fn ask_path(&self, arguments: &[&str]) -> Result<Option<PathBuf>> {
        let answer = self.ask(arguments)?;
        Ok(answer.map(|answer| to_path(answer.trim_ascii_end())))
    }

    /// The file with the attributes of this person, as the settings name it. `None` if git reads none.
    pub(super) fn attributes_file(&self, in_repository: bool) -> Result<Option<PathBuf>> {
        let mut command = self.command();
        if !in_repository {
            // nothing can be below a file, so git finds no repository there
            command.arg("--git-dir").arg(self.program.join("none"));
        }
        command.args(["config", "--type=path", "--get", "core.attributesFile"]);
        if let Some(given) = Git::answer_of(command)? {
            let given = given.trim_ascii_end();
            return Ok((!given.is_empty()).then(|| to_path(given)));
        }
        self.own_folder().map(|folder| Some(folder.join("attributes")))
    }

    /// The folder `~/.config/git`.
    fn own_folder(&self) -> Result<PathBuf> {
        match std::env::var_os("XDG_CONFIG_HOME").filter(|folder| !folder.is_empty()) {
            Some(folder) => Ok(PathBuf::from(folder).join("git")),
            None => self.at_home("~/.config/git"),
        }
    }

    /// git knows best where home is.
    fn at_home(&self, place: &str) -> Result<PathBuf> {
        let setting = format!("confq.place={place}");
        let found = self.ask_path(&["-c", &setting, "config", "--type=path", "--get", "confq.place"])?;
        found.ok_or_else(|| Problem::new("no-home", "there is no home folder", "set the variable HOME"))
    }

    /// The file that `git config --global` changes.
    pub(super) fn personal_settings(&self) -> Result<PathBuf> {
        if let Some(file) = std::env::var_os("GIT_CONFIG_GLOBAL").filter(|file| !file.is_empty()) {
            return Ok(file.into());
        }
        let usual = self.at_home("~/.gitconfig")?;
        let other = self.own_folder()?.join("config");
        Ok(if !usual.exists() && other.exists() {
            other
        } else {
            usual
        })
    }
}
