//! A file in which git has left a conflict.

use super::git::Git;
use super::{Version, join_lines};
use std::path::Path;
use ymlio_core::{Problem, Result};

/// The versions that git still knows: the base, ours and theirs.
pub(crate) fn unmerged_versions(file: &str) -> Result<[Version; 3]> {
    let git = Git::new()?;
    let path = Path::new(file);
    let folder = path.parent().and_then(Path::to_str).filter(|folder| !folder.is_empty());
    let folder = folder.unwrap_or(".");
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or(file);
    let found = git.ask_list(&[
        "--literal-pathspecs",
        "-C",
        folder,
        "ls-files",
        "--unmerged",
        "--full-name",
        "-z",
        "--",
        name,
    ])?;
    if found.is_empty() {
        let message = format!("git has no conflict in {file}");
        let hint = "in the middle of a merge, 'git status' names the files with one";
        return Err(Problem::new("no-conflict", message, hint));
    }
    // such as `100644 1a2b 1<TAB>k8s/web.yml`
    let version = |wanted: &str, label: &str| {
        let mut known = found.iter().filter_map(|line| {
            let (about, name) = line.split_once('\t')?;
            let mut words = about.split(' ');
            let (_, object, number) = (words.next()?, words.next()?, words.next()?);
            (number == wanted).then_some((object, name))
        });
        let (object, name) = known.next_back().ok_or_else(|| {
            let message = match wanted {
                "1" => format!("both sides added {file}, so there is no version before that"),
                "2" => format!("{file} is gone in ours"),
                _ => format!("{file} is gone in theirs"),
            };
            Problem::new(
                "no-version",
                message,
                "git rm takes it out, and git add keeps it as it is now",
            )
        })?;
        let path = format!("--path={name}");
        let content = git.ask(&["-C", folder, "cat-file", "--filters", &path, object])?;
        Ok(Version {
            content: content.unwrap_or_default(),
            file: None,
            label: label.into(),
        })
    };
    Ok([version("1", "base")?, version("2", "ours")?, version("3", "theirs")?])
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum State {
    AsGitLeftIt,
    /// Somebody has changed something in it.
    Changed,
    /// And no mark of a conflict is left.
    Repaired,
}

pub(crate) fn state_of(versions: &[Version; 3], content: &[u8]) -> Result<State> {
    let joined = join_lines(versions, None)?;
    let is_same = joined.is_some_and(|joined| without_labels(&joined.content).eq(without_labels(content)));
    Ok(match is_same {
        true => State::AsGitLeftIt,
        false if without_labels(content).any(|line| line == b"<" || line == b">") => State::Changed,
        false => State::Repaired,
    })
}

/// The names behind the marks are the ones of the branches, and the marks can be longer.
fn without_labels(content: &[u8]) -> impl Iterator<Item = &[u8]> {
    const SHORTEST: usize = 7;
    content.split(|byte| *byte == b'\n').map(|line| {
        let first = line.first().filter(|first| b"<|=>".contains(first));
        let count = line.iter().take_while(|byte| Some(*byte) == first).count();
        if count >= SHORTEST {
            line.get(..1).unwrap_or(line)
        } else {
            line
        }
    })
}
