//! A git before 2.44 joins files only with another algorithm than `git merge`. Its `git diff` can use the right one.

use super::git::{self, Git};
use std::ops::Range;
use std::path::{Path, PathBuf};
use ymlio_core::Result;

/// The lines `first..last` of the base become `new`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Change<'side> {
    first: usize,
    last: usize,
    new: Vec<&'side [u8]>,
}

/// What `git merge` makes of the lines.
pub(super) enum Joined {
    Lines(Vec<u8>),
    /// With the marks of its conflicts.
    Conflict(Vec<u8>),
    /// The changes cannot be read.
    Unknown,
}

/// The marks around a conflict.
pub(super) struct Marks<'label> {
    pub(super) size: usize,
    /// For the base, ours and theirs.
    pub(super) labels: [&'label str; 3],
    /// Shows the lines of the base too.
    pub(super) with_base: bool,
}

/// Joins the changes of both sides.
pub(super) fn join(git: &Git, files: &[PathBuf], contents: [&[u8]; 3], marks: &Marks) -> Result<Joined> {
    let [base, ours, theirs] =
        contents.map(|content| content.split_inclusive(|byte| *byte == b'\n').collect::<Vec<_>>());
    let [old, one, two] = files else {
        return Ok(Joined::Unknown);
    };
    let (ours, theirs) = (
        changes_of(git, [old, one], &base, &ours)?,
        changes_of(git, [old, two], &base, &theirs)?,
    );
    let (Some(ours), Some(theirs)) = (ours, theirs) else {
        return Ok(Joined::Unknown);
    };
    Ok(put_together(&base, &ours, &theirs, marks).unwrap_or(Joined::Unknown))
}

/// `None` if git does not show all of them.
fn changes_of<'side>(
    git: &Git,
    files: [&Path; 2],
    base: &[&[u8]],
    side: &[&'side [u8]],
) -> Result<Option<Vec<Change<'side>>>> {
    let mut command = git.command();
    // it counts more than -U
    command.env_remove("GIT_DIFF_OPTS");
    command.args(["-c", "diff.suppressBlankEmpty=false"]);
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
    command.args(files);
    let output = git::output_of(command)?;
    // settings about line ends can hide a change from git
    let changes = read(&output.stdout, side)
        .filter(|changes| put_in(base, 0..base.len(), changes).is_some_and(|lines| lines == side));
    Ok(changes)
}

/// Changes of both sides that touch each other are a conflict, except if they are the same.
fn put_together(base: &[&[u8]], ours: &[Change], theirs: &[Change], marks: &Marks) -> Option<Joined> {
    let mut all: Vec<_> = ours.iter().map(|change| (change, 0)).collect();
    all.extend(theirs.iter().map(|change| (change, 1)));
    all.sort();
    let mut places: Vec<(Range<usize>, Vec<_>)> = Vec::new();
    for (change, side) in all {
        match places.last_mut().filter(|(lines, _)| change.first <= lines.end) {
            Some((lines, changes)) => {
                lines.end = lines.end.max(change.last);
                changes.push((change, side));
            }
            None => places.push((change.first..change.last, vec![(change, side)])),
        }
    }
    let mut text = Vec::new();
    let mut has_conflict = false;
    let mut at = 0;
    for (lines, changes) in places {
        text.extend(base.get(at..lines.start)?.concat());
        at = lines.end;
        let of_side = |wanted: usize| {
            changes
                .iter()
                .filter(move |(_, side)| *side == wanted)
                .map(|(change, _)| *change)
        };
        let [ours, theirs] = [0, 1].map(|side| put_in(base, lines.clone(), of_side(side)));
        let (ours, theirs) = (ours?, theirs?);
        if ours == theirs || of_side(1).next().is_none() {
            text.extend(ours.concat());
        } else if of_side(0).next().is_none() {
            text.extend(theirs.concat());
        } else {
            has_conflict = true;
            marks.write([base.get(lines)?, &ours, &theirs], &mut text);
        }
    }
    text.extend(base.get(at..)?.concat());
    Some(if has_conflict {
        Joined::Conflict(text)
    } else {
        Joined::Lines(text)
    })
}

impl Marks<'_> {
    /// Writes a conflict as git does, without the lines that both sides start or end with.
    fn write(&self, [base, mut ours, mut theirs]: [&[&[u8]]; 3], text: &mut Vec<u8>) {
        let mut end = Vec::new();
        if !self.with_base {
            while let ([first, one @ ..], [other, two @ ..]) = (ours, theirs)
                && first == other
            {
                text.extend(*first);
                (ours, theirs) = (one, two);
            }
            while let ([one @ .., last], [two @ .., other]) = (ours, theirs)
                && last == other
            {
                end.push(*last);
                (ours, theirs) = (one, two);
            }
        }
        let has_returns = [ours, theirs, base]
            .into_iter()
            .flatten()
            .any(|line| line.ends_with(b"\r\n"));
        let line_break = if has_returns { "\r\n" } else { "\n" };
        let [base_label, ours_label, theirs_label] = self.labels;
        let mark = |sign: &str, label: &str| {
            let blank = if label.is_empty() { "" } else { " " };
            format!("{}{blank}{label}{line_break}", sign.repeat(self.size))
        };
        let mut part = |mark: String, lines: &[&[u8]]| {
            text.extend(mark.bytes());
            text.extend(lines.concat());
            // the last line of the file can be one of them
            if lines.last().is_some_and(|line| !line.ends_with(b"\n")) {
                text.extend(line_break.bytes());
            }
        };
        part(mark("<", ours_label), ours);
        if self.with_base {
            part(mark("|", base_label), base);
        }
        part(mark("=", ""), theirs);
        part(mark(">", theirs_label), &[]);
        text.extend(end.into_iter().rev().flatten());
    }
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

/// These lines of the base with the changes in them.
fn put_in<'text>(
    base: &[&'text [u8]],
    lines: Range<usize>,
    changes: impl IntoIterator<Item = &'text Change<'text>>,
) -> Option<Vec<&'text [u8]>> {
    let mut found = Vec::new();
    let mut at = lines.start;
    for change in changes {
        found.extend(base.get(at..change.first)?);
        found.extend(&change.new);
        at = change.last;
    }
    found.extend(base.get(at..lines.end)?);
    Some(found)
}
