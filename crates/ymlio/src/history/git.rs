//! The program git, started so that nothing of a repository can run.
//!
//! The repository is foreign data. Only `rev-parse`, `rev-list`, `cat-file` and `hash-object` without the name of a file
//! are used: they know no hook, pager, filter or external diff. The one way left is a copy without all contents, where git
//! gets a missing one from a remote that the repository names. So every protocol is switched off too.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use ymlio_core::{Problem, Result};

const PROGRAM: &str = if cfg!(windows) { "git.exe" } else { "git" };

/// Larger files are skipped.
const LARGEST: u64 = 64 << 20;

/// Most versions of a file fit into it.
const BUFFER: usize = 64 << 10;

/// Set for every call. An empty value would count as not set on Windows.
const ENVIRONMENT: [(&str, &str); 6] = [
    ("GIT_ALLOW_PROTOCOL", "none"),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_PAGER", "cat"),
    ("LC_ALL", "C"),
];

/// They would change what a file name means.
const NOT_WANTED: [&str; 4] = [
    "GIT_LITERAL_PATHSPECS",
    "GIT_GLOB_PATHSPECS",
    "GIT_NOGLOB_PATHSPECS",
    "GIT_ICASE_PATHSPECS",
];

/// Settings that win over those of the repository.
const SETTINGS: [&str; 8] = [
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "log.showSignature=false",
    "-c",
    "protocol.allow=never",
];

/// The program git in one folder.
#[derive(Debug)]
pub(super) struct Git {
    program: PathBuf,
    folder: PathBuf,
}

impl Git {
    pub(super) fn new(folder: PathBuf) -> Result<Git> {
        let search = std::env::var_os("PATH").unwrap_or_default();
        match find_program(&search) {
            Some(program) => Ok(Git { program, folder }),
            None => Err(Problem::new(
                "no-git",
                "the program git is not installed",
                "the history is read with git, so install it first",
            )),
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(["--no-pager", "-C"]).arg(&self.folder).args(SETTINGS);
        command.envs(ENVIRONMENT);
        for name in NOT_WANTED {
            command.env_remove(name);
        }
        command.stdin(Stdio::null());
        command
    }

    /// Runs git to its end and returns what it printed.
    pub(super) fn run(&self, arguments: &[&OsStr]) -> Result<Vec<u8>> {
        let output = self.command().args(arguments).output().map_err(not_started)?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        Err(explain(&String::from_utf8_lossy(&output.stderr)))
    }

    /// The id that this content has in the repository. Nothing is stored.
    pub(super) fn id_of(&self, content: &[u8]) -> Result<String> {
        let mut child = self
            .command()
            .args(["hash-object", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(not_started)?;
        if let Some(mut input) = child.stdin.take() {
            // git reads everything before it answers, and if it stops early there is no id
            let _ = input.write_all(content);
        }
        let output = child.wait_with_output().map_err(not_started)?;
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    /// The ids behind many names such as `COMMIT:folder/file`.
    pub(super) fn ids_of(&self, names: &[String]) -> Result<Vec<Option<String>>> {
        let mut child = self
            .command()
            .args(["cat-file", "--batch-check=%(objectname)"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(not_started)?;
        let input = child.stdin.take();
        let output = std::thread::scope(|scope| {
            // git answers while it is still asked
            scope.spawn(move || {
                let mut input = input.map(std::io::BufWriter::new)?;
                let is_written = names.iter().all(|name| writeln!(input, "{name}").is_ok());
                is_written.then(|| input.flush().ok())?
            });
            child.wait_with_output()
        });
        let output = output.map_err(not_started)?;
        let text = String::from_utf8_lossy(&output.stdout);
        let is_id = |line: &&str| line.bytes().all(|byte| byte.is_ascii_hexdigit());
        let mut ids: Vec<_> = text
            .lines()
            .map(|line| Some(line).filter(is_id).map(str::to_string))
            .collect();
        ids.resize(names.len(), None);
        Ok(ids)
    }

    /// Starts one git that answers questions until the end.
    pub(super) fn objects(&self) -> Result<Objects> {
        let mut child = self
            .command()
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(not_started)?;
        let (input, output) = (
            child.stdin.take(),
            child
                .stdout
                .take()
                .map(|output| BufReader::with_capacity(BUFFER, output)),
        );
        Ok(Objects { child, input, output })
    }
}

/// Looks for git in the folders of PATH. Folders such as `.` are left out, they could lead into the repository.
fn find_program(search: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(search)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(PROGRAM))
        .find(|program| program.is_file())
}

fn not_started(error: std::io::Error) -> Problem {
    Problem::new("no-git", format!("git cannot be started: {error}"), "")
}

/// Says in plain words why git refused to work.
fn explain(message: &str) -> Problem {
    if message.contains("not a git repository") {
        return Problem::new(
            "no-repository",
            "the file is in no git repository",
            "the history of a value comes from git",
        );
    }
    if message.contains("dubious ownership") || message.contains("unsafe repository") {
        return Problem::new(
            "foreign-repository",
            "git does not read this repository, because it belongs to another user",
            "if you trust it: git config --global --add safe.directory FOLDER",
        );
    }
    let first = message.lines().find(|line| !line.trim().is_empty()).unwrap_or_default();
    let first = first.strip_prefix("fatal: ").unwrap_or(first);
    Problem::new("git-failed", format!("git stopped: {first}"), "")
}

/// What git knows under a name.
#[derive(Debug)]
pub(super) struct Object {
    pub(super) id: String,
    pub(super) kind: ObjectKind,
    /// `None` if it is too large.
    pub(super) content: Option<Vec<u8>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ObjectKind {
    File,
    Folder,
    Commit,
    Other,
}

/// A running `git cat-file --batch`.
#[derive(Debug)]
pub(super) struct Objects {
    child: Child,
    input: Option<ChildStdin>,
    output: Option<BufReader<ChildStdout>>,
}

impl Objects {
    /// Asks for an object by its id or a name such as `COMMIT:folder/file`. `None` if there is none.
    pub(super) fn read(&mut self, name: &str) -> Result<Option<Object>> {
        // a line break would be a second question
        if name.contains('\n') {
            return Ok(None);
        }
        self.ask(name)
            .map_err(|error| Problem::new("git-failed", format!("git stopped while it was read: {error}"), ""))
    }

    fn ask(&mut self, name: &str) -> std::io::Result<Option<Object>> {
        let (Some(input), Some(output)) = (self.input.as_mut(), self.output.as_mut()) else {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        };
        input.write_all(format!("{name}\n").as_bytes())?;
        input.flush()?;
        let mut header = Vec::new();
        output.read_until(b'\n', &mut header)?;
        if header.is_empty() {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        let header = String::from_utf8_lossy(&header);
        let Some((id, kind, length)) = read_header(&header) else {
            return Ok(None);
        };
        let content = if length > LARGEST {
            std::io::copy(&mut output.by_ref().take(length), &mut std::io::sink())?;
            None
        } else {
            let mut content = Vec::with_capacity(usize::try_from(length).unwrap_or_default());
            output.by_ref().take(length).read_to_end(&mut content)?;
            Some(content)
        };
        output.read_exact(&mut [0])?;
        Ok(Some(Object {
            id: id.to_string(),
            kind,
            content,
        }))
    }
}

impl Drop for Objects {
    fn drop(&mut self) {
        // git ends when its input ends
        self.input = None;
        self.output = None;
        let _ = self.child.wait();
    }
}

/// Reads `ID KIND LENGTH`. Everything else says that there is no such object.
fn read_header(header: &str) -> Option<(&str, ObjectKind, u64)> {
    let mut words = header.trim_end_matches('\n').split(' ');
    let (id, kind, length) = (words.next()?, words.next()?, words.next()?);
    let is_id = id.len() >= 40 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
    if !is_id || words.next().is_some() {
        return None;
    }
    let kind = match kind {
        "blob" => ObjectKind::File,
        "tree" => ObjectKind::Folder,
        "commit" => ObjectKind::Commit,
        _ => ObjectKind::Other,
    };
    Some((id, kind, length.parse().ok()?))
}

/// The nearest folder that still exists, because the file may be deleted.
pub(super) fn existing_folder(file: &Path) -> PathBuf {
    let parents = file.ancestors().skip(1);
    let exists = |folder: &&Path| folder.is_dir();
    match parents
        .map(|folder| {
            if folder.as_os_str().is_empty() {
                Path::new(".")
            } else {
                folder
            }
        })
        .find(exists)
    {
        Some(folder) => folder.to_path_buf(),
        None => PathBuf::from("."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_is_never_taken_from_a_relative_folder() {
        let search = std::env::join_paths(["", ".", "bin", "tools/bin"]).unwrap();
        assert_eq!(find_program(&search), None);
        let search = std::env::var_os("PATH").unwrap();
        assert!(find_program(&search).unwrap().is_absolute());
    }

    #[test]
    fn only_a_real_header_is_an_object() {
        let id = "a".repeat(40);
        assert_eq!(
            read_header(&format!("{id} blob 12\n")),
            Some((id.as_str(), ObjectKind::File, 12))
        );
        for header in [
            format!("{id}:x missing\n"),
            format!("{id}:x blob 3 missing\n"),
            "HEAD blob 3\n".into(),
            "\n".into(),
        ] {
            assert_eq!(read_header(&header), None, "{header}");
        }
    }

    #[test]
    fn what_git_says_is_explained() {
        let code = |message: &str| explain(message).code;
        assert_eq!(
            code("fatal: not a git repository (or any of the parent directories): .git"),
            "no-repository"
        );
        assert_eq!(
            code("fatal: detected dubious ownership in repository at '/x'"),
            "foreign-repository"
        );
        assert_eq!(explain("fatal: bad object\nmore").message, "git stopped: bad object");
    }
}
