//! A git before 2.44 joins files only with another algorithm than `git merge`. Its `git diff` can use the right one.

use super::git::{self, Git};
use std::path::PathBuf;
use ymlio_core::Result;

/// The lines `first..last` of the base become `new`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Change<'side> {
    first: usize,
    last: usize,
    new: &'side [&'side [u8]],
}

/// Joins the changes of both sides. `None` if two of them touch each other.
pub(super) fn join(git: &Git, files: &[PathBuf], contents: [&[u8]; 3]) -> Result<Option<Vec<u8>>> {
    let [base, ours, theirs] =
        contents.map(|content| content.split_inclusive(|byte| *byte == b'\n').collect::<Vec<_>>());
    let [Some(old), Some(one), Some(two)] = [0, 1, 2].map(|place| files.get(place)) else {
        return Ok(None);
    };
    let mut all = Vec::new();
    for (file, side) in [(one, &ours), (two, &theirs)] {
        let mut command = git.command();
        command.args([
            "diff",
            "--no-index",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--text",
            "-U0",
        ]);
        command.args(["--no-indent-heuristic", "--diff-algorithm=histogram", "--"]);
        command.args([old, file]);
        let output = git::output_of(command)?;
        let lines = output.stdout.split(|byte| *byte == b'\n');
        let changes = lines.filter(|line| line.starts_with(b"@@ -"));
        let changes: Option<Vec<_>> = changes.map(|line| read(&String::from_utf8_lossy(line), side)).collect();
        // settings about line ends can hide a change from git
        let Some(changes) = changes.filter(|changes| put_in(&base, changes).as_ref() == Some(&side.concat())) else {
            return Ok(None);
        };
        all.extend(changes);
    }
    all.sort();
    all.dedup();
    let is_apart = all.array_windows().all(|[one, two]| one.last < two.first);
    Ok(put_in(&base, &all).filter(|_| is_apart))
}

/// Reads a line such as `@@ -3,2 +3 @@`. Without lines, the number is the one of the line above.
fn read<'side>(header: &str, side: &'side [&'side [u8]]) -> Option<Change<'side>> {
    let mut parts = header.split(' ').skip(1).map(|part| {
        let (line, count) = part.get(1..)?.split_once(',').unwrap_or((part.get(1..)?, "1"));
        let (line, count): (usize, usize) = (line.parse().ok()?, count.parse().ok()?);
        let first = if count == 0 { line } else { line.checked_sub(1)? };
        Some((first, first + count))
    });
    let ((first, last), (new, end)) = (parts.next()??, parts.next()??);
    Some(Change {
        first,
        last,
        new: side.get(new..end)?,
    })
}

fn put_in(base: &[&[u8]], changes: &[Change]) -> Option<Vec<u8>> {
    let mut lines: Vec<&[u8]> = Vec::new();
    let mut at = 0;
    for change in changes {
        lines.extend(base.get(at..change.first)?);
        lines.extend(change.new);
        at = change.last;
    }
    lines.extend(base.get(at..)?);
    Some(lines.concat())
}
