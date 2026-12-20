//! The command `merge`: two changed files with the one that both come from, by hand, for a new version of somebody else,
//! or called by git.

mod list;
mod setup;

pub use setup::{Place as SetupPlace, Report as SetupReport, install, uninstall};

use crate::files::{Options, Problems, read_file, write_file};
use std::io::Read;
use std::path::{Path, PathBuf};
use ymlio_core::text::{decode, visible};
use ymlio_core::three_way::{Labels, Merged, Origin, Way, merge};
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

fn read(file: &Path) -> Result<String> {
    let bytes = if file == Path::new(INPUT) {
        let mut bytes = Vec::new();
        let read = std::io::stdin().lock().read_to_end(&mut bytes);
        read.map_err(|error| Problem::new("file-access", format!("standard input cannot be read: {error}"), ""))?;
        bytes
    } else {
        read_file(file)?
    };
    let text = decode(&bytes).map_err(|problem| Problem {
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
    let mut notes = notes(&merged, &our_name, &their_name);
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

/// The notes of the core speak of ours and theirs, people know the names of their files.
fn notes(merged: &Merged, ours: &str, theirs: &str) -> Vec<Note> {
    let named = |note: &Note| {
        let words = note.message.split(' ').map(|word| match word {
            "ours" => ours,
            "theirs" => theirs,
            word => word,
        });
        Note {
            message: words.collect::<Vec<_>>().join(" "),
            ..note.clone()
        }
    };
    merged.notes.iter().map(named).collect()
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
}

/// Writes the result beside the file and puts it in its place at once. If ymlio is stopped before, git still has our
/// whole version.
fn replace(file: &Path, text: &str) -> std::io::Result<()> {
    let mut beside = file.as_os_str().to_owned();
    beside.push(".ymlio");
    let written = std::fs::write(&beside, text).and_then(|()| std::fs::rename(&beside, file));
    if written.is_err() {
        // there may be nothing to remove
        let _ = std::fs::remove_file(&beside);
    }
    written
}

/// Merges a file for git and returns the lines for people. The result has a conflict if the second value is true.
pub fn merge_for_git(call: &FromGit) -> Result<(Vec<String>, bool)> {
    let (base, ours, theirs) = (read(&call.base)?, read(&call.ours)?, read(&call.theirs)?);
    let merged = merge(&base, &ours, &theirs);
    let label = |given: &str, name: &str| {
        let is_given = !given.is_empty() && !given.starts_with('%');
        if is_given { given.to_string() } else { name.to_string() }
    };
    let labels = Labels {
        ours: label(&call.our_label, "ours"),
        theirs: label(&call.their_label, "theirs"),
        size: call.size.max(1),
    };
    replace(&call.ours, &merged.text(&labels)).map_err(|error| {
        let message = format!("{} cannot be written: {error}", call.ours.display());
        Problem::new("file-access", message, "check the rights and the free space")
    })?;
    let name = visible(&call.name).into_owned();
    let mut lines: Vec<String> = merged
        .notes
        .iter()
        .map(|note| format!("ymlio: {name}: {note}"))
        .collect();
    let conflicts = merged.conflicts();
    if conflicts > 0 {
        let changes = merged.changes().filter(|_| merged.way != Way::Nothing);
        let undecided = changes.iter().flat_map(|changes| &changes.list);
        let undecided = undecided.filter(|change| change.origin == Origin::Undecided);
        let paths: Vec<_> = undecided.map(|change| change.path.as_str()).collect();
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
        lines.push(format!("ymlio: {name}: {number}{places}"));
    }
    Ok((lines, conflicts > 0))
}
