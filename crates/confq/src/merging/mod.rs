//! Merges three versions of a file. git answers first, and confq solves and checks what it can prove.

mod choices;
mod git;
mod old_git;
mod setup;
mod unmerged;

pub(crate) use choices::{Choices, Solved, merge_with_choices, shown_place};
pub(crate) use setup::{Report, Scope, file_with_lines, install, is_installed, uninstall};
pub(crate) use unmerged::{State, state_of, unmerged_versions};

use crate::editor::PrivateFile;
use crate::input::language_of;
use crate::output::one_line;
use confq_core::program::PROGRAM;
use confq_core::text::decode;
use confq_core::three_way::{Change, Finding, Side, judge_as, merge_as};
use confq_core::{Json, Problem, Result};
use git::Git;
use old_git::{Joined, Marks};
use std::path::PathBuf;

/// One of the three versions.
pub(crate) struct Version {
    pub(crate) content: Vec<u8>,
    /// Where git can read it once more, `None` for a pipe.
    pub(crate) file: Option<PathBuf>,
    /// Its name behind the marks of a conflict.
    pub(crate) label: String,
}

pub(crate) struct Merged {
    pub(crate) content: Vec<u8>,
    pub(crate) outcome: Outcome,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Outcome {
    /// At most one side changed the file, or both did the same.
    OneSide(Option<Side>),
    /// git has a conflict, and the entries fit together.
    Entries(Vec<Change>),
    /// Somebody chose a side for each place that both sides changed.
    Chosen {
        chosen: Vec<Change>,
        others: Vec<Change>,
    },
    /// git joined the lines.
    Lines,
    /// git joined the lines, and both sides changed this place.
    Look(String),
    /// git joined the lines, and nothing is wrong outside of a map that could not be checked for this reason.
    NotAll(String),
    /// git joined the lines, and they could not be checked for this reason.
    Unchecked(String),
    /// git joined the lines into something that neither side wrote.
    Mistake(String),
    /// The marks of git are in the text, for this reason.
    Conflict(String),
    Binary,
}

impl Outcome {
    pub(crate) fn is_fine(&self) -> bool {
        !matches!(self, Outcome::Mistake(_) | Outcome::Conflict(_) | Outcome::Binary)
    }
}

/// How the content of a file is read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Reading {
    As(Json),
    /// The lines of git are enough, for this reason.
    NotAtAll(&'static str),
}

/// True for the files in which npm and NuGet write down what they have installed.
pub(crate) fn is_written_again(name: &str) -> bool {
    const WRITTEN: [&str; 3] = ["package-lock.json", "npm-shrinkwrap.json", "packages.lock.json"];
    WRITTEN.contains(&name.rsplit(['/', '\\']).next().unwrap_or(name))
}

impl Reading {
    pub(crate) fn of(name: &str) -> Reading {
        if is_written_again(name) {
            Reading::NotAtAll(WRITTEN)
        } else {
            Reading::As(language_of(name).json())
        }
    }
}

/// Merges `[base, ours, theirs]`. `size` is the length of the marks around a conflict.
pub(crate) fn merge_versions(versions: &[Version; 3], size: Option<usize>, reading: Reading) -> Result<Merged> {
    let [base, ours, theirs] = versions;
    let one_side = |version: &Version, side| {
        Ok(Merged {
            content: version.content.clone(),
            outcome: Outcome::OneSide(side),
        })
    };
    match (ours.content == base.content, theirs.content == base.content) {
        (true, true) => return one_side(ours, None),
        (true, false) => return one_side(theirs, Some(Side::Theirs)),
        (false, true) => return one_side(ours, Some(Side::Ours)),
        (false, false) if ours.content == theirs.content => return one_side(ours, Some(Side::Both)),
        (false, false) => {}
    }
    let Some(joined) = join_lines(versions, size)? else {
        return Ok(Merged {
            content: ours.content.clone(),
            outcome: Outcome::Binary,
        });
    };
    if joined.content.is_empty() && !ours.content.is_empty() && !theirs.content.is_empty() {
        return Err(Problem::new("git-failed", "git gave back an empty file", ""));
    }
    let unchecked = |outcome: fn(String) -> Outcome, reason: String| {
        if joined.is_unsure {
            Outcome::Mistake(format!(
                "a git before 2.44 can be wrong here, and {PROGRAM} could not check it: {reason}"
            ))
        } else {
            outcome(reason)
        }
    };
    let json = match reading {
        Reading::As(json) => json,
        Reading::NotAtAll(reason) => {
            let outcome = if joined.has_conflict {
                Outcome::Conflict(reason.into())
            } else {
                unchecked(Outcome::Unchecked, reason.into())
            };
            return Ok(Merged {
                content: joined.content,
                outcome,
            });
        }
    };
    let texts = read_texts([&base.content, &ours.content, &theirs.content, &joined.content]);
    let outcome = match texts {
        Ok([base, ours, theirs, _]) if joined.has_conflict => match merge_as(base, ours, theirs, json) {
            Ok(merged) => {
                return Ok(Merged {
                    content: merged.text.into_bytes(),
                    outcome: Outcome::Entries(merged.changes),
                });
            }
            Err(problem) => Outcome::Conflict(problem.message),
        },
        Ok([base, ours, theirs, text]) => match judge_as(base, ours, theirs, text, json) {
            Ok(None) => Outcome::Lines,
            Ok(Some(Finding::Look(place))) => Outcome::Look(place),
            Ok(Some(Finding::Mistake(mistake))) => Outcome::Mistake(mistake),
            Ok(Some(Finding::NotAll(reason))) => unchecked(Outcome::NotAll, reason),
            Err(problem) => unchecked(Outcome::Unchecked, problem.message),
        },
        Err(_) if joined.has_conflict => Outcome::Conflict(NOT_UTF8.into()),
        Err(_) => unchecked(Outcome::Unchecked, NOT_UTF8.into()),
    };
    Ok(Merged {
        content: joined.content,
        outcome,
    })
}

const NOT_UTF8: &str = "it is not UTF-8 text";
const WRITTEN: &str = "a program writes this file, so let it do that again";
pub(crate) const TOML: &str = "this is TOML, and merge does not know it yet";

fn read_texts(contents: [&Vec<u8>; 4]) -> Result<[&str; 4]> {
    let [base, ours, theirs, joined] = contents;
    Ok([decode(base)?, decode(ours)?, decode(theirs)?, decode(joined)?])
}

struct Lines {
    content: Vec<u8>,
    has_conflict: bool,
    /// `git merge` could have a conflict here.
    is_unsure: bool,
}

/// The merge of git itself. `None` if git finds no lines in it.
fn join_lines(versions: &[Version; 3], size: Option<usize>) -> Result<Option<Lines>> {
    const WRONG_USE: i32 = 129;
    /// Higher ones are errors.
    const MOST_CONFLICTS: i32 = 127;
    let git = Git::new()?;
    let mut copies = Vec::new();
    let mut files = Vec::new();
    for version in versions {
        if let Some(file) = &version.file {
            files.push(file.clone());
            continue;
        }
        let copy = PrivateFile::new("version.yml", &version.content)
            .map_err(|error| Problem::new("file-access", format!("no temporary file can be written: {error}"), ""))?;
        files.push(copy.path().to_path_buf());
        copies.push(copy);
    }
    let run = |options: &[&str]| {
        let mut command = git.command();
        command.args(["merge-file", "-p"]).args(options);
        if let Some(size) = size {
            command.arg(format!("--marker-size={size}"));
        }
        // git wants ours first
        for place in [1, 0, 2] {
            command
                .arg("-L")
                .args(versions.get(place).map(|version| &version.label));
        }
        command.arg("--");
        command.args([1, 0, 2].into_iter().filter_map(|place| files.get(place)));
        git::output_of(command)
    };
    let is_binary = versions.iter().any(|version| is_binary(&version.content));
    let algorithm = algorithm(&git)?;
    let mut output = match &algorithm {
        Some(name) => run(&[&format!("--diff-algorithm={name}")])?,
        None => run(&[])?,
    };
    // only since 2.44, `git merge-file` can be told so
    let is_old = algorithm.is_some() && output.status.code() == Some(WRONG_USE);
    if is_old {
        output = run(&[])?;
        let style = git.ask_list(&["config", "-z", "--get", "merge.conflictStyle"])?;
        let marks = Marks {
            size: size.unwrap_or(7),
            labels: versions.each_ref().map(|version| version.label.as_str()),
            with_base: style.first().is_some_and(|style| style.ends_with("diff3")),
        };
        let contents = versions.each_ref().map(|version| version.content.as_slice());
        let joined = if is_binary {
            Joined::Unknown
        } else {
            old_git::join(&git, &files, contents, &marks)?
        };
        match joined {
            Joined::Lines(content) => {
                return Ok(Some(Lines {
                    content,
                    has_conflict: false,
                    is_unsure: false,
                }));
            }
            // git writes its own marks if it has a conflict too
            Joined::Conflict(content) if output.status.success() => {
                return Ok(Some(Lines {
                    content,
                    has_conflict: true,
                    is_unsure: false,
                }));
            }
            Joined::Conflict(_) | Joined::Unknown => {}
        }
    }
    match output.status.code() {
        Some(code @ 0..=MOST_CONFLICTS) => Ok(Some(Lines {
            content: output.stdout,
            has_conflict: code > 0,
            is_unsure: is_old && code == 0,
        })),
        _ if is_binary => Ok(None),
        _ => Err(git::explain(&output)),
    }
}

/// How `git merge` compares the lines. `None` stands for the usual way of `git merge-file`.
fn algorithm(git: &Git) -> Result<Option<String>> {
    const FIRST_WITH_HISTOGRAM: [u32; 2] = [2, 34];
    const FIRST_WITH_SETTING: [u32; 2] = [2, 50];
    let version = git.version()?;
    if version.is_some_and(|version| version < FIRST_WITH_HISTOGRAM) {
        return Ok(None);
    }
    let mut set = Vec::new();
    if version.is_some_and(|version| version >= FIRST_WITH_SETTING) {
        set = git.ask_list(&["config", "-z", "--get", "diff.algorithm"])?;
    }
    Ok(Some(set.pop().unwrap_or_else(|| "histogram".into())))
}

/// As git sees it.
fn is_binary(content: &[u8]) -> bool {
    const LOOKED_AT: usize = 8000;
    content.iter().take(LOOKED_AT).any(|byte| *byte == 0)
}

/// Such as `image.tag (theirs), replicas (ours) and 3 more`. What both sides changed is always named.
pub(crate) fn show_changes(changes: &[Change]) -> String {
    const MOST: usize = 6;
    const LONGEST: usize = 100;
    let by_both = changes.iter().filter(|change| change.by == Side::Both).count();
    let mut left = MOST.saturating_sub(by_both);
    let hidden = (changes.len() - by_both).saturating_sub(left);
    if hidden == 1 {
        left += 1;
    }
    let mut names = Vec::new();
    for change in changes {
        let side = match change.by {
            Side::Both => "both",
            _ if left == 0 => continue,
            Side::Ours => "ours",
            Side::Theirs => "theirs",
        };
        if change.by != Side::Both {
            left -= 1;
        }
        names.push(format!("{} ({side})", one_line(&change.place, LONGEST)));
    }
    let names = names.join(", ");
    if hidden > 1 {
        format!("{names} and {hidden} more")
    } else {
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_changes_are_cut_but_not_those_of_both() {
        let change = |place: usize| Change {
            place: format!("k{place}"),
            by: if place == 8 { Side::Both } else { Side::Ours },
        };
        let changes: Vec<Change> = (1..=9).map(change).collect();
        let shown = |changes: &[Change]| show_changes(changes);
        assert_eq!(shown(&changes[..2]), "k1 (ours), k2 (ours)");
        assert_eq!(
            shown(&changes[..7]),
            "k1 (ours), k2 (ours), k3 (ours), k4 (ours), k5 (ours), k6 (ours), k7 (ours)"
        );
        assert_eq!(
            shown(&changes),
            "k1 (ours), k2 (ours), k3 (ours), k4 (ours), k5 (ours), k8 (both) and 3 more"
        );
    }
}
