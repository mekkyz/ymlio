//! The command `merge`: two changed files with the one that both come from, by hand, for a new version of somebody else,
//! or called by git.

mod attributes;
mod git;
mod list;
mod setup;

pub use setup::{Installed, Place as SetupPlace, Report as SetupReport, install, uninstall};

use crate::files::{Options, Problems, read_file, write_file};
use std::io::Read;
use std::path::{Path, PathBuf};
use ymlio_core::text::{decode, visible};
use ymlio_core::three_way::{Labels, Origin, Way, merge};
use ymlio_core::{Note, Problem, Result};

/// The three files, and where the result goes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Request {
    /// The version that both others come from.
    pub base: PathBuf,
    /// The own file. Its order and its comments stay.
    pub ours: PathBuf,
    /// The other file.
    pub theirs: PathBuf,
    /// Where the result is written. Without it, the caller prints it.
    pub output: Option<PathBuf>,
    /// Overwrite a file that is none of the three.
    pub force: bool,
    /// Write nothing.
    pub dry_run: bool,
}

/// What a merge found.
#[derive(Clone, PartialEq, Debug)]
pub struct Answer {
    /// The whole result, with marks around each conflict.
    pub text: String,
    /// The number of conflicts. The exit code is 1 if there is one.
    pub conflicts: usize,
    /// What came from which file, for people.
    pub list: String,
    /// What is worth knowing.
    pub notes: Vec<Note>,
}

/// The name of standard input.
const INPUT: &str = "-";

fn read_bytes(file: &Path) -> Result<Vec<u8>> {
    if file != Path::new(INPUT) {
        return read_file(file);
    }
    let mut bytes = Vec::new();
    let read = std::io::stdin().lock().read_to_end(&mut bytes);
    read.map_err(|error| Problem::new("file-access", format!("standard input cannot be read: {error}"), ""))?;
    Ok(bytes)
}

/// git takes a file with a zero byte as data that has no lines.
fn is_binary(bytes: &[u8]) -> bool {
    bytes.contains(&0)
}

fn read(file: &Path) -> Result<String> {
    let bytes = read_bytes(file)?;
    let text = decode(&bytes).and_then(|text| {
        let binary = || {
            Problem::new(
                "binary",
                "this is binary data, it cannot be merged",
                "take one of the two files",
            )
        };
        if is_binary(&bytes) { Err(binary()) } else { Ok(text) }
    });
    let text = text.map_err(|problem| Problem {
        message: format!("{}: {}", file.display(), problem.message),
        ..problem
    })?;
    Ok(text.to_string())
}

/// Merges three files and writes the result, if it has a place.
pub fn merge_files(request: &Request) -> Result<Answer, Problems> {
    let (base, ours, theirs) = (read(&request.base)?, read(&request.ours)?, read(&request.theirs)?);
    let merged = merge(&base, &ours, &theirs);
    let (our_name, their_name) = (shown(&request.ours), shown(&request.theirs));
    let labels = Labels {
        ours: our_name.clone(),
        theirs: their_name.clone(),
        ..Labels::default()
    };
    let text = merged.text(&labels);
    let mut notes = merged.notes_for(&our_name, &their_name);
    if let Some(output) = &request.output {
        let options = Options {
            force: request.force,
            dry_run: request.dry_run,
            ..Options::default()
        };
        let inputs = [
            (&request.ours, &ours),
            (&request.theirs, &theirs),
            (&request.base, &base),
        ];
        let own = inputs.into_iter().find(|(file, _)| is_same_file(file, output));
        let made_from = own.map(|(_, content)| content.clone().into_bytes());
        let outcome = write_file(output, text.clone().into_bytes(), made_from, &options)?;
        notes.extend(outcome.notes);
    }
    Ok(Answer {
        conflicts: merged.conflicts(),
        list: if base == ours && base == theirs {
            "the three files are the same\n".into()
        } else {
            list::show(&merged, &our_name, &their_name)
        },
        text,
        notes,
    })
}

/// What helps if the first file is not there.
pub const NO_BASE: &str = "the first file is the version that both others come from, without it nobody can tell who \
                           changed what: 'git show COMMIT:FILE' prints an old version, and for a chart 'helm show \
                           values CHART --version OLD'";

fn shown(file: &Path) -> String {
    if file == Path::new(INPUT) {
        return "standard input".into();
    }
    visible(&file.to_string_lossy()).into_owned()
}

fn is_same_file(one: &Path, two: &Path) -> bool {
    one == two
        || one
            .canonicalize()
            .is_ok_and(|one| two.canonicalize().is_ok_and(|two| one == two))
}

/// What git hands over when it merges a file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FromGit {
    /// The version that both sides come from, empty if there is none.
    pub base: PathBuf,
    /// Our version. The result goes there.
    pub ours: PathBuf,
    /// Their version.
    pub theirs: PathBuf,
    /// The length of the marks around a conflict.
    pub size: usize,
    /// The name of the file in the repository.
    pub name: String,
    /// What git calls our version. Old versions of git do not say it.
    pub our_label: String,
    /// What git calls their version.
    pub their_label: String,
    /// Where the result goes. Without it, it takes the place of our version.
    pub output: Option<PathBuf>,
}

/// How a merge for git ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ForGit {
    /// The result is written.
    Merged,
    /// The result is written, and a person has to decide something in it.
    Conflict,
    /// Nothing is written, so git merges the file itself.
    LeftToGit,
}

/// git merges two common versions first if the branches were merged with each other before. Nobody has to know about the
/// conflicts between them.
fn is_inner_merge(call: &FromGit) -> bool {
    let labels = [&call.our_label, &call.their_label];
    let is_known = |label: &&String| !label.is_empty() && !label.starts_with('%');
    if labels.iter().any(is_known) {
        return labels.iter().all(|label| label.starts_with("Temporary merge branch"));
    }
    // an old git does not say the names, but the marks get longer by two each time
    call.size > 7 && call.size % 2 == 1 && call.size < 20
}

/// A long path without its middle.
fn short_path(path: &str) -> String {
    const LONGEST: usize = 100;
    let length = path.chars().count();
    if length <= LONGEST {
        return path.to_string();
    }
    let start: String = path.chars().take(LONGEST / 2).collect();
    let end: String = path.chars().skip(length - LONGEST / 2).collect();
    format!("{start} … {end}")
}

/// Writes the result beside the file and puts it in its place at once. If ymlio is stopped before, git still has our
/// whole version.
fn replace(file: &Path, content: &[u8]) -> std::io::Result<()> {
    let mut beside = file.as_os_str().to_owned();
    beside.push(".ymlio");
    let written = std::fs::write(&beside, content).and_then(|()| std::fs::rename(&beside, file));
    if written.is_err() {
        // there may be nothing to remove
        let _ = std::fs::remove_file(&beside);
    }
    written
}

/// Merges a file for git and returns the lines for people.
pub fn merge_for_git(call: &FromGit) -> (Vec<String>, ForGit) {
    let is_inner = is_inner_merge(call);
    // a name may hold a line break, which would start a line of its own
    let line = |text: String| {
        visible(&format!("ymlio: {}: {text}", call.name))
            .replace('\n', "\\n")
            .replace('\t', "\\t")
    };
    let (lines, answer) = match try_for_git(call) {
        Ok(found) => found,
        Err(problem) => {
            let place = problem
                .place
                .map(|place| format!(" (line {}, column {})", place.line, place.column));
            let reason = format!("{}{}", problem.message, place.unwrap_or_default());
            let line = format!("{reason}, so git merges it line by line");
            (vec![line], ForGit::LeftToGit)
        }
    };
    let lines = if is_inner {
        Vec::new()
    } else {
        lines.into_iter().map(line).collect()
    };
    (lines, answer)
}

fn try_for_git(call: &FromGit) -> Result<(Vec<String>, ForGit)> {
    let load = |file: &Path, name: &str| {
        // the files have names that only git knows
        read_bytes(file).map_err(|_| Problem::new("file-access", format!("{name} cannot be read"), ""))
    };
    let base = load(&call.base, "the base")?;
    let (ours, theirs) = (load(&call.ours, "ours")?, load(&call.theirs, "theirs")?);
    let store = |content: &[u8]| {
        let stored = match &call.output {
            Some(output) => std::fs::write(output, content),
            None => replace(&call.ours, content),
        };
        stored.map_err(|error| Problem::new("file-access", format!("the result cannot be written ({error})"), ""))
    };
    if ours == theirs || theirs == base {
        store(&ours)?;
        return Ok((Vec::new(), ForGit::Merged));
    }
    if ours == base {
        store(&theirs)?;
        return Ok((Vec::new(), ForGit::Merged));
    }
    if [&base, &ours, &theirs].into_iter().any(|bytes| is_binary(bytes)) {
        store(&ours)?;
        let line = "this is binary data, so nothing was merged and the file is the one of ours";
        return Ok((vec![line.into()], ForGit::Conflict));
    }
    let merged = merge(decode(&base)?, decode(&ours)?, decode(&theirs)?);
    let label = |given: &str, name: &str| {
        let is_given = !given.is_empty() && !given.starts_with('%');
        if is_given { given.to_string() } else { name.to_string() }
    };
    let labels = Labels {
        ours: label(&call.our_label, "ours"),
        theirs: label(&call.their_label, "theirs"),
        size: call.size.max(1),
    };
    store(merged.text(&labels).as_bytes())?;
    let mut lines: Vec<String> = merged.notes.iter().map(ToString::to_string).collect();
    let conflicts = merged.conflicts();
    if conflicts == 0 {
        return Ok((lines, ForGit::Merged));
    }
    let changes = merged.changes().filter(|_| merged.way != Way::Nothing);
    let undecided = changes.iter().flat_map(|changes| &changes.list);
    let undecided = undecided.filter(|change| change.origin == Origin::Undecided);
    let paths: Vec<_> = undecided.map(|change| short_path(&change.path)).collect();
    let places = match paths.as_slice() {
        [] => String::new(),
        [one] => format!(" at {one}"),
        [one, two] => format!(" at {one} and {two}"),
        [one, two, rest @ ..] => format!(" at {one}, {two} and {} more places", rest.len()),
    };
    let number = if conflicts == 1 {
        "a conflict".into()
    } else {
        format!("{conflicts} conflicts")
    };
    lines.push(format!("{number}{places}"));
    Ok((lines, ForGit::Conflict))
}
