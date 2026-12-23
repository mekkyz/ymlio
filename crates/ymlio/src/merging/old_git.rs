//! A git before 2.44 joins files only with another algorithm than `git merge`. Its `git diff` can use the right one.

use super::git::{self, Git};
use std::path::PathBuf;
use ymlio_core::Result;

/// The lines `first..last` of the base become `new`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Change<'side> {
    first: usize,
    last: usize,
    new: Vec<&'side [u8]>,
}

/// Joins the changes of both sides. `None` if two of them touch each other.
pub(super) fn join(git: &Git, files: &[PathBuf], contents: [&[u8]; 3]) -> Result<Option<Vec<u8>>> {
    let [base, ours, theirs] =
        contents.map(|content| content.split_inclusive(|byte| *byte == b'\n').collect::<Vec<_>>());
    let [old, one, two] = files else {
        return Ok(None);
    };
    let mut all = Vec::new();
    for (file, side) in [(one, &ours), (two, &theirs)] {
        let mut command = git.command();
        // it counts more than -U
        command.env_remove("GIT_DIFF_OPTS");
        command.args([
            "diff",
            "--no-index",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--text",
        ]);
        // without lines around a change, git does not look at the end of the file
        command.args([
            "-U1",
            "--inter-hunk-context=0",
            "--no-indent-heuristic",
            "--diff-algorithm=histogram",
            "--",
        ]);
        command.args([old, file]);
        let output = git::output_of(command)?;
        // settings about line ends can hide a change from git
        let Some(changes) =
            read(&output.stdout, side).filter(|changes| put_in(&base, changes).as_ref() == Some(&side.concat()))
        else {
            return Ok(None);
        };
        all.extend(changes);
    }
    all.sort();
    all.dedup();
    let is_apart = all.array_windows().all(|[one, two]| one.last < two.first);
    Ok(put_in(&base, &all).filter(|_| is_apart))
}

fn read<'side>(diff: &[u8], side: &[&'side [u8]]) -> Option<Vec<Change<'side>>> {
    let mut changes: Vec<Change> = Vec::new();
    let (mut old, mut new) = (0, 0);
    let lines = diff
        .split(|byte| *byte == b'\n')
        .skip_while(|line| !line.starts_with(b"@@"));
    for line in lines {
        let sign = line.first();
        if sign == Some(&b'@') {
            (old, new) = starts(&String::from_utf8_lossy(line))?;
        } else if sign == Some(&b' ') {
            (old, new) = (old + 1, new + 1);
        } else if let Some(b'-' | b'+') = sign {
            if changes.last().is_none_or(|last| last.last != old) {
                changes.push(Change {
                    first: old,
                    last: old,
                    new: Vec::new(),
                });
            }
            let change = changes.last_mut()?;
            if sign == Some(&b'-') {
                old += 1;
                change.last = old;
            } else {
                change.new.push(side.get(new)?);
                new += 1;
            }
        }
    }
    Some(changes)
}

/// Reads a line such as `@@ -3,2 +3 @@`.
fn starts(header: &str) -> Option<(usize, usize)> {
    let mut numbers = header.split(' ').skip(1).map(|part| {
        let part = part.get(1..)?;
        let (line, count) = part.split_once(',').unwrap_or((part, "1"));
        line.parse::<usize>().ok()?.checked_sub(usize::from(count != "0"))
    });
    Some((numbers.next()??, numbers.next()??))
}

fn put_in(base: &[&[u8]], changes: &[Change]) -> Option<Vec<u8>> {
    let mut lines: Vec<&[u8]> = Vec::new();
    let mut at = 0;
    for change in changes {
        lines.extend(base.get(at..change.first)?);
        lines.extend(&change.new);
        at = change.last;
    }
    lines.extend(base.get(at..)?);
    Some(lines.concat())
}
