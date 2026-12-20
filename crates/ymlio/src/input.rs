//! Reading files, folders and standard input.

use crate::broken;
use crate::command_line::Call;
use crate::failure::{Failure, Result};
use crate::files::{Options, StoppedRuns, read_content, repair, unfinished};
use crate::output::say_note;
use std::fs;
use std::io::{Error, ErrorKind, IsTerminal, Read};
use std::path::{Component, Path};
use std::sync::{Mutex, MutexGuard, PoisonError};
use ymlio_core::suggest::closest;
use ymlio_core::{Tree, is_yaml_name, parse, text};

pub(crate) const STANDARD_INPUT: &str = "-";

/// The name of a file in messages.
pub(crate) fn shown_name(name: &str) -> &str {
    if name == STANDARD_INPUT { "standard input" } else { name }
}

static STOPPED_RUNS: Mutex<StoppedRuns> = Mutex::new(StoppedRuns::new());

/// The content of a file that the person named, or of standard input.
pub(crate) fn read(call: &Call, name: &str) -> Result<Vec<u8>> {
    if name != STANDARD_INPUT {
        note_stopped(name);
        return read_content(Path::new(name)).map_err(|error| explain(call, name, &error));
    }
    check_input(call)?;
    let mut content = Vec::new();
    std::io::stdin()
        .lock()
        .read_to_end(&mut content)
        .map_err(|error| Failure::new(format!("standard input cannot be read: {error}")))?;
    Ok(content)
}

/// Says if a run was stopped in the middle that has this file in its notes.
pub(crate) fn note_stopped(name: &str) {
    let notes = stopped_runs().notes(Path::new(name));
    notes.iter().for_each(|note| say_note(&note.message));
}

/// The same for a folder with parts.
pub(crate) fn note_stopped_in(folder: &str) {
    let note = stopped_runs().note_in(Path::new(folder));
    note.iter().for_each(|note| say_note(&note.message));
}

/// Takes back what a stopped run did to a file, before it is read to be changed. True if there was something.
pub(crate) fn settle(name: &str) -> Result<bool> {
    if name == STANDARD_INPUT {
        return Ok(false);
    }
    let notes = stopped_runs().take_back(Path::new(name), &Options::default())?;
    notes.iter().for_each(|note| say_note(&note.message));
    Ok(!notes.is_empty())
}

/// The same for everything in a folder.
pub(crate) fn settle_folder(folder: &str) -> Result<()> {
    if unfinished(Path::new(folder)).is_some() {
        let notes = repair(Path::new(folder), &Options::default())?;
        notes.iter().for_each(|note| say_note(&note.message));
    }
    Ok(())
}

fn stopped_runs() -> MutexGuard<'static, StoppedRuns> {
    STOPPED_RUNS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Nobody types a whole file, so without a pipe the program would only seem to hang.
pub(crate) fn check_input(call: &Call) -> Result<()> {
    if !std::io::stdin().is_terminal() {
        return Ok(());
    }
    let message = "nothing comes from standard input, so there is nothing to read";
    let command = call.command();
    Err(Failure::new(message).tip(format!("send a file to it: {} - < file.yml", command.trim_end())))
}

/// Why a file cannot be read, with the name that was probably meant.
pub(crate) fn explain(call: &Call, name: &str, error: &Error) -> Failure {
    if Path::new(name).is_dir() {
        return Failure::new(format!("{name} is a folder")).tip("name a file in it");
    }
    match error.kind() {
        ErrorKind::NotFound => {
            let failure = Failure::new(format!("there is no file {name}"));
            match similar_file(name) {
                Some(similar) => failure.tip(call.did_you_mean(name, &similar)),
                None => failure.tip("check the name and the folder you are in"),
            }
        }
        ErrorKind::PermissionDenied => Failure::new(format!("no permission to read {name}")),
        _ => Failure::new(format!("{name} cannot be read: {error}")),
    }
}

/// A file in the same folder whose name is close to a wrong one.
fn similar_file(name: &str) -> Option<String> {
    similar_name(name, |entry| entry.to_str().is_some_and(is_yaml_name))
}

/// Something else in the same folder whose name is close to a wrong one.
pub(crate) fn similar_name(name: &str, is_wanted: impl Fn(&Path) -> bool) -> Option<String> {
    let path = Path::new(name);
    let wrong = path.file_name()?.to_str()?;
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty());
    let entries = fs::read_dir(folder.unwrap_or(Path::new("."))).ok()?;
    let names: Vec<String> = entries
        .filter_map(|entry| Some(entry.ok()?.path()).filter(|path| is_wanted(path)))
        .filter_map(|path| Some(path.file_name()?.to_str()?.to_string()))
        .collect();
    let same_start =
        |name: &&str| name.rsplit_once('.').map(|(start, _)| start) == wrong.rsplit_once('.').map(|(start, _)| start);
    let known = || names.iter().map(String::as_str);
    let similar = known().find(same_start).or_else(|| closest(wrong, known()))?;
    Some(match folder {
        Some(folder) => joined(&folder.to_string_lossy(), similar),
        None => similar.to_string(),
    })
}

/// A file with its text.
pub(crate) struct Source {
    /// The name as it was typed.
    pub(crate) name: String,
    pub(crate) text: String,
}

impl Source {
    pub(crate) fn read(call: &Call, name: &str) -> Result<Source> {
        let content = read(call, name)?;
        Ok(Source {
            name: name.to_string(),
            text: decode(name, &content)?.to_string(),
        })
    }

    pub(crate) fn shown_name(&self) -> &str {
        shown_name(&self.name)
    }

    pub(crate) fn tree(&self) -> Result<Tree<'_>> {
        valid(self.shown_name(), &self.text)
    }
}

pub(crate) fn decode<'content>(name: &str, content: &'content [u8]) -> Result<&'content str> {
    text::decode(content).map_err(|problem| {
        let what = match problem.place {
            Some(place) => format!("this is not UTF-8 text, {} in line {}", problem.message, place.line),
            None => "this text is UTF-16, only UTF-8 is read".to_string(),
        };
        Failure::new(format!("{}: {what}", shown_name(name))).tip("save the file as UTF-8")
    })
}

/// Reads a text as YAML or as a template. Every command explains a broken file in this way.
pub(crate) fn valid<'text>(name: &str, text: &'text str) -> Result<Tree<'text>> {
    let tree = parse(text);
    match broken::explain(name, &tree) {
        Some(broken) => Err(broken.into()),
        None => Ok(tree),
    }
}

/// The first broken file of some, if one of them is the reason for a problem.
pub(crate) fn broken_one<'file>(files: impl IntoIterator<Item = (&'file str, &'file str)>) -> Option<Failure> {
    files.into_iter().find_map(|(name, text)| valid(name, text).err())
}

/// The line that versions before 1.0 wrote at the top. It says nothing about the first part.
pub(crate) fn without_old_header(text: &str) -> &str {
    let is_header = |line: &str| {
        let version = line
            .strip_prefix("# This file is generated by ymlio v")
            .and_then(|rest| {
                rest.trim_end_matches([' ', '\t'])
                    .strip_suffix(". Do not edit manually.")
            });
        version.is_some_and(|version| {
            !version.is_empty() && version.bytes().all(|byte| byte == b'.' || byte.is_ascii_digit())
        })
    };
    let end = text.find(['\n', '\r']).unwrap_or(text.len());
    match text.split_at_checked(end) {
        Some((first, rest)) if is_header(first) => rest,
        _ => text,
    }
}

/// True if both names lead to the same file.
pub(crate) fn is_same_file(one: impl AsRef<Path>, two: impl AsRef<Path>) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let identity = |path: &Path| fs::metadata(path).ok().map(|found| (found.dev(), found.ino()));
        identity(one.as_ref()).is_some_and(|found| Some(found) == identity(two.as_ref()))
    }
    #[cfg(not(unix))]
    {
        let real = |path: &Path| fs::canonicalize(path).ok();
        real(one.as_ref()).is_some_and(|found| Some(found) == real(two.as_ref()))
    }
}

/// True for a name that never leads out of the folder it starts in.
pub(crate) fn is_inside(name: &Path) -> bool {
    let mut depth = 0_usize;
    let mut parts = name.components();
    let stays = parts.all(|part| match part {
        Component::Normal(_) => {
            depth += 1;
            true
        }
        Component::ParentDir => {
            depth = depth.wrapping_sub(1);
            depth != usize::MAX
        }
        Component::CurDir => true,
        Component::RootDir | Component::Prefix(_) => false,
    });
    stays && !name.as_os_str().is_empty()
}

/// Reads a file below a folder. `None` if a link leads out of the folder.
pub(crate) fn read_below(folder: &Path, name: &str) -> std::io::Result<Option<Vec<u8>>> {
    let place = fs::canonicalize(folder.join(name))?;
    // a pipe or a device could keep the program waiting forever
    if !fs::metadata(&place)?.is_file() {
        return Err(Error::other("this is no normal file"));
    }
    if place.starts_with(fs::canonicalize(folder)?) {
        fs::read(place).map(Some)
    } else {
        Ok(None)
    }
}

/// A file below a folder, without `./` in front. Always with `/`, which Windows understands too.
pub(crate) fn joined(folder: &str, name: &str) -> String {
    let short = folder.strip_prefix("./").unwrap_or(folder);
    let folder = short.trim_end_matches(['/', '\\']);
    if folder == "." || short.is_empty() {
        return name.to_string();
    }
    format!("{folder}/{name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_header_of_old_versions_is_left_out() {
        let header = "# This file is generated by ymlio v0.1.5. Do not edit manually.";
        for (text, expected) in [
            (format!("{header}\na: 1\n"), "\na: 1\n"),
            (format!("{header}  \r\na: 1\n"), "\r\na: 1\n"),
            (header.to_string(), ""),
        ] {
            assert_eq!(without_old_header(&text), expected);
        }
        for text in [format!("{header} Really.\na: 1\n"), "a: 1\n".into(), String::new()] {
            assert_eq!(without_old_header(&text), text);
        }
    }

    #[test]
    fn names_that_lead_out_are_noticed() {
        for (name, expected) in [
            ("a/b", true),
            ("a/../b", true),
            ("./a", true),
            ("a/../../b", false),
            ("../a", false),
            ("/a", false),
            ("", false),
        ] {
            assert_eq!(is_inside(Path::new(name)), expected, "{name}");
        }
    }

    #[test]
    fn names_are_joined_without_needless_parts() {
        for (folder, expected) in [
            (".", "a.yml"),
            ("./", "a.yml"),
            ("out/", "out/a.yml"),
            ("./out", "out/a.yml"),
            ("", "a.yml"),
            ("/", "/a.yml"),
        ] {
            assert_eq!(joined(folder, "a.yml"), expected, "{folder}");
        }
    }
}
