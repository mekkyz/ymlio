//! Which file and which value somebody means: `FILE`, `FILE:LINE`, `FILE:LINE:COLUMN` and the path.

use super::git::existing_folder;
use super::names::{Field, Names, PathId, Step, WHOLE_FILE, Wanted};
use super::snapshot::{Entry, Shape, Snapshot};
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use ymlio_core::suggest::closest;
use ymlio_core::{Problem, Result};

/// Larger files are not read.
const LARGEST: u64 = 64 << 20;

/// A file and perhaps a line with a column in it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Address {
    /// As it was typed, for messages.
    typed: String,
    pub(super) file: PathBuf,
    pub(super) line: Option<(usize, Option<usize>)>,
}

impl Address {
    pub(super) fn read(text: &str) -> Result<Address> {
        if text.is_empty() {
            return Err(Problem::new("no-file", "the name of the file is missing", ""));
        }
        let exists = |name: &str| std::fs::symlink_metadata(name).is_ok();
        let (typed, line) = split_line(text, exists);
        let mut file = PathBuf::from(typed);
        if file.is_symlink() {
            file = file.canonicalize().map_err(|error| cannot_read(typed, &error))?;
        }
        if file.is_dir() {
            let message = format!("{typed} is a folder");
            return Err(Problem::new("is-folder", message, "name a YAML file in it"));
        }
        let address = Address {
            typed: typed.to_string(),
            file,
            line,
        };
        Ok(address)
    }

    /// The name of the file, seen from the top of the repository.
    pub(super) fn name_in(&self, prefix: &str) -> Result<String> {
        let folder = existing_folder(&self.file);
        let rest = self.file.strip_prefix(&folder).unwrap_or(&self.file);
        let mut name = prefix.to_string();
        for (number, part) in rest.components().enumerate() {
            let Component::Normal(part) = part else {
                continue;
            };
            let part = part.to_str().filter(|part| !part.contains(['\n', '\r']));
            let Some(part) = part else {
                let message = "the name of the file has characters that cannot be asked for";
                return Err(Problem::new("wrong-name", message, "rename the file"));
            };
            name.push_str(if number > 0 { "/" } else { "" });
            name.push_str(part);
        }
        Ok(name)
    }

    /// The file on the disk, `None` if it is deleted.
    pub(super) fn content(&self) -> Result<Option<Vec<u8>>> {
        let wrong = |error: std::io::Error| cannot_read(&self.typed, &error);
        let Ok(about) = std::fs::metadata(&self.file) else {
            return Ok(None);
        };
        // a pipe or a device could keep the program waiting forever
        if !about.is_file() || about.len() > LARGEST {
            let message = format!("{} is no file that can be read", self.typed);
            return Err(Problem::new(
                "wrong-file",
                message,
                "only usual files up to 64 MB are read",
            ));
        }
        let mut content = Vec::new();
        let file = File::open(&self.file).map_err(wrong)?;
        file.take(LARGEST).read_to_end(&mut content).map_err(wrong)?;
        Ok(Some(content))
    }

    /// `similar` are files of the repository that could be meant, seen from its top, as `prefix` is for the folder of the file.
    pub(super) fn unknown_to_git(&self, prefix: &str, similar: &[String]) -> Problem {
        if self.file.exists() {
            let message = format!("git has no version of {} yet", self.typed);
            return Problem::new("not-in-git", message, "there is a history after the first commit of it");
        }
        let message = format!("there is no file {}, and git has never had one", self.typed);
        let folder = existing_folder(&self.file);
        let shown: Vec<_> = similar.iter().map(|file| path_from(&folder, prefix, file)).collect();
        let hint = match shown.as_slice() {
            [] => "check the name".to_string(),
            shown => format!("did you mean {}", shown.join(" or ")),
        };
        Problem::new("no-such-file", message, hint)
    }
}

/// The path to a file as somebody types it, if a folder is known by its own path and by the one from the top.
fn path_from(folder: &Path, prefix: &str, file: &str) -> String {
    let steps: Vec<_> = prefix.split('/').filter(|step| !step.is_empty()).collect();
    let target: Vec<_> = file.split('/').collect();
    let shared = steps.iter().zip(&target).take_while(|(one, two)| one == two).count();
    let mut path = if folder == Path::new(".") {
        PathBuf::new()
    } else {
        folder.to_path_buf()
    };
    for _ in shared..steps.len() {
        // the folder above a link is another one than it looks
        let has_name = matches!(path.components().next_back(), Some(Component::Normal(_)));
        if !has_name || path.is_symlink() || !path.pop() {
            path.push("..");
        }
    }
    path.extend(target.into_iter().skip(shared));
    let shown = path.display().to_string();
    if cfg!(windows) { shown.replace('\\', "/") } else { shown }
}

fn cannot_read(file: &str, error: &std::io::Error) -> Problem {
    Problem::new("wrong-file", format!("{file} cannot be read: {error}"), "")
}

type Line = (usize, Option<usize>);

/// Takes `:LINE` or `:LINE:COLUMN` off the end. An existing file with exactly this name wins.
fn split_line(text: &str, exists: impl Fn(&str) -> bool) -> (&str, Option<Line>) {
    let take_number = |text: &'_ str| -> Option<(usize, usize)> {
        let (before, digits) = text.rsplit_once(':')?;
        let is_number = !before.is_empty() && !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
        let number = digits.parse().ok().filter(|number| *number > 0 && is_number)?;
        Some((before.len(), number))
    };
    let until = |end: usize| text.get(..end).unwrap_or_default();
    if exists(text) {
        return (text, None);
    }
    let Some((end, last)) = take_number(text) else {
        return (text, None);
    };
    if exists(until(end)) {
        return (until(end), Some((last, None)));
    }
    match take_number(until(end)) {
        Some((end, line)) => (until(end), Some((line, Some(last)))),
        None => (until(end), Some((last, None))),
    }
}

/// The documents of a version, in the order of the file.
fn documents(snapshot: &Snapshot, names: &Names) -> Vec<PathId> {
    let mut documents = snapshot.children(WHOLE_FILE, names);
    documents.sort_by_key(|entry| entry.span.start);
    documents.into_iter().map(|entry| entry.path).collect()
}

/// The document with this number or name, the whole file without one.
pub(super) fn find_document(today: Option<&Snapshot>, document: Option<&str>, names: &Names) -> Result<PathId> {
    let Some(wanted) = document else {
        return Ok(WHOLE_FILE);
    };
    let all = today.map(|today| documents(today, names)).unwrap_or_default();
    let name = |path: PathId| names.show(path).0.unwrap_or_default();
    let by_number = wanted
        .parse::<usize>()
        .ok()
        .and_then(|number| all.get(number.checked_sub(1)?));
    if let Some(found) = by_number.or_else(|| all.iter().find(|path| name(**path) == wanted)) {
        return Ok(*found);
    }
    let message = match all.len() {
        1 => format!("there is no document {wanted}, the file has only one"),
        count => format!("there is no document {wanted}, the file has {count}"),
    };
    Err(Problem::new(
        "no-such-document",
        message,
        "the first document has the number 1",
    ))
}

/// Follows a typed path through a version.
pub(super) fn find_path(
    snapshot: &Snapshot,
    wanted: &[Wanted],
    document: Option<&str>,
    names: &mut Names,
) -> Result<PathId> {
    if wanted.is_empty() {
        return find_document(Some(snapshot), document, names);
    }
    let places = match document {
        Some(_) => vec![find_document(Some(snapshot), document, names)?],
        None => documents(snapshot, names),
    };
    let mut found = Vec::new();
    let mut furthest: Option<(usize, PathId)> = None;
    for document in places {
        let mut at = document;
        let mut steps = 0;
        for step in wanted {
            let Some(next) = find_step(snapshot, at, step, names) else {
                break;
            };
            at = next;
            steps += 1;
        }
        if steps == wanted.len() {
            found.push(at);
        } else if furthest.is_none_or(|(most, _)| steps > most) {
            furthest = Some((steps, at));
        }
    }
    match (found.as_slice(), furthest) {
        ([path], _) => Ok(*path),
        ([], Some((steps, at))) => Err(explain(snapshot, wanted, steps, at, names)),
        ([], None) => Err(Problem::new("no-such-key", "the file is empty", "")),
        ([_, ..], _) => {
            let shown: Vec<_> = found.iter().filter_map(|path| names.show(*path).0).collect();
            let message = format!("{} documents have this path: {}", found.len(), shown.join(", "));
            Err(Problem::new("several-documents", message, "choose one with --document"))
        }
    }
}

fn find_step(snapshot: &Snapshot, at: PathId, wanted: &Wanted, names: &mut Names) -> Option<PathId> {
    let there = |path: PathId| snapshot.get(path).map(|entry| entry.path);
    match wanted {
        Wanted::Key(key) => {
            let text = names.add_text(key);
            let path = names.add(at, Step::Key(text));
            let number = || key.parse().ok().and_then(|number| snapshot.child_at(at, number, names));
            there(path).or_else(|| number().map(|entry| entry.path))
        }
        Wanted::Number(number) => snapshot.child_at(at, *number, names).map(|entry| entry.path),
        Wanted::Again(number) => there(names.add(at, Step::Again(*number))),
        Wanted::Entry(field, name) => {
            let text = names.add_text(name);
            let path = names.add(at, Step::Entry(*field, text));
            if let Some(path) = there(path) {
                return Some(path);
            }
            // an entry with a name can be asked for by its id too
            let key = match field {
                Field::Name => names.add_text("name"),
                Field::Id => names.add_text("id"),
                Field::Variable => return None,
            };
            let entries: Vec<_> = snapshot.children(at, names).iter().map(|entry| entry.path).collect();
            entries.into_iter().find(|entry| {
                let value = names.add(*entry, Step::Key(key));
                snapshot.get(value).is_some_and(|value| value.written == text)
            })
        }
    }
}

/// Says where a path stops, and which one could be meant.
fn explain(snapshot: &Snapshot, wanted: &[Wanted], steps: usize, at: PathId, names: &mut Names) -> Problem {
    const MOST_SHOWN: usize = 8;
    let place = names.show(at).1;
    let place = if place.is_empty() {
        "at the top".to_string()
    } else {
        format!("in {place}")
    };
    let missing = match wanted.get(steps) {
        Some(Wanted::Key(key)) => format!("there is no key {key} {place}"),
        Some(Wanted::Number(number)) => format!("there is no entry [{number}] {place}"),
        Some(Wanted::Entry(Field::Name, name)) => format!("there is no entry with the name {name} {place}"),
        Some(Wanted::Entry(Field::Id, id)) => format!("there is no entry with the id {id} {place}"),
        Some(Wanted::Entry(Field::Variable, name)) => format!("there is no entry {name}= {place}"),
        Some(Wanted::Again(number)) => format!("there is no other key with the number {number} {place}"),
        None => format!("there is no value {place}"),
    };
    let similar = similar_paths(snapshot, wanted, names);
    if let Some(first) = similar.first() {
        return Problem::new("no-such-key", missing, format!("did you mean {first}"));
    }
    if let Some(meant) = mistyped_path(snapshot, wanted, steps, at, names) {
        return Problem::new("no-such-key", missing, format!("did you mean {meant}"));
    }
    let children: Vec<_> = snapshot.children(at, names).iter().map(|entry| entry.path).collect();
    let shown: Vec<_> = children
        .iter()
        .take(MOST_SHOWN)
        .map(|child| names.show(*child).1)
        .collect();
    let hint = match children.len() {
        0 => String::new(),
        count if count > MOST_SHOWN => format!("there is {} and {} more", shown.join(", "), count - MOST_SHOWN),
        _ => format!("there is {}", shown.join(", ")),
    };
    Problem::new("no-such-key", missing, hint)
}

/// The path with the closest key or name, and as much behind it as there is.
fn mistyped_path(
    snapshot: &Snapshot,
    wanted: &[Wanted],
    steps: usize,
    at: PathId,
    names: &mut Names,
) -> Option<String> {
    let (Wanted::Key(typed) | Wanted::Entry(_, typed)) = wanted.get(steps)? else {
        return None;
    };
    let name = |path: PathId| match names.last_step(path) {
        Some(Step::Key(name) | Step::Entry(_, name)) => names.text(name),
        _ => "",
    };
    let children: Vec<_> = snapshot.children(at, names).iter().map(|entry| entry.path).collect();
    let meant = closest(
        typed,
        children.iter().map(|path| name(*path)).filter(|name| !name.is_empty()),
    )?;
    let mut path = *children.iter().find(|path| name(**path) == meant)?;
    for step in wanted.iter().skip(steps + 1) {
        match find_step(snapshot, path, step, names) {
            Some(next) => path = next,
            None => break,
        }
    }
    Some(names.show(path).1)
}

/// Paths that end like the wanted one, the shortest first.
fn similar_paths(snapshot: &Snapshot, wanted: &[Wanted], names: &Names) -> Vec<String> {
    let is_same = |step: Option<Step>, wanted: &Wanted| match (step, wanted) {
        (Some(Step::Key(key)), Wanted::Key(wanted)) => names.text(key) == wanted,
        (Some(Step::Entry(_, name)), Wanted::Key(wanted) | Wanted::Entry(_, wanted)) => names.text(name) == wanted,
        (Some(Step::Number(number)), Wanted::Number(wanted)) => number as usize == *wanted,
        _ => false,
    };
    let mut similar: Vec<_> = snapshot
        .entries()
        .iter()
        .filter(|entry| entry.content.shape != Shape::Comment)
        .filter(|entry| {
            let mut steps = names.upwards(entry.path).map(|path| names.last_step(path));
            wanted
                .iter()
                .rev()
                .all(|wanted| steps.next().is_some_and(|step| is_same(step, wanted)))
        })
        .map(|entry| names.show(entry.path).1)
        .collect();
    similar.sort_by_key(|path| (path.len(), path.clone()));
    similar
}

/// The value at a line. A line inside a block of text belongs to the whole block.
pub(super) fn find_line(snapshot: &Snapshot, line: usize, column: Option<usize>, names: &Names) -> Result<PathId> {
    let written = |entry: &&Entry| entry.origin.is_none() && entry.content.shape != Shape::Comment;
    let on_line = |entry: &&Entry| {
        let (first, last) = snapshot.line_numbers(entry);
        (first..=last).contains(&line)
    };
    let mut values: Vec<_> = snapshot
        .entries()
        .iter()
        .filter(written)
        .filter(|entry| entry.is_value)
        .chain(snapshot.aliases())
        .filter(on_line)
        .collect();
    values.sort_by_key(|entry| entry.span.start);
    if let (Some(column), 2..) = (column, values.len()) {
        let place = snapshot.offset(line, column).unwrap_or_default();
        let is_there = |entry: &&&Entry| entry.span.range().contains(&place) || entry.span.end as usize == place;
        if let Some(entry) = values.iter().find(is_there) {
            return Ok(entry.path);
        }
    }
    match values.as_slice() {
        [value] => return Ok(value.path),
        [] => {}
        _ => {
            let shown: Vec<_> = values.iter().take(5).map(|entry| names.show(entry.path).1).collect();
            let message = format!("line {line} has {} values: {}", values.len(), shown.join(", "));
            return Err(Problem::new(
                "several-values",
                message,
                "add the column, or give the path",
            ));
        }
    }
    // a key whose values stand below it
    let mut starts: Vec<_> = snapshot
        .entries()
        .iter()
        .filter(written)
        .filter(|entry| snapshot.line_numbers(entry).0 == line && !names.is_document(entry.path))
        .collect();
    starts.sort_by_key(|entry| entry.span.start);
    if let Some(entry) = starts.last() {
        return Ok(entry.path);
    }
    let message = format!("there is no value in line {line}");
    Err(Problem::new(
        "no-such-line",
        message,
        "name a line with a key or a value",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_of_the_repository_is_shown_as_it_is_typed() {
        for (folder, prefix, file, expected) in [
            (".", "", "docker/a.yml", "docker/a.yml"),
            (".", "docker/", "docker/a.yml", "a.yml"),
            (".", "docker/x/", "docker/a.yml", "../a.yml"),
            ("docker", "docker/", "web/a.yml", "web/a.yml"),
            ("/home/x/shop", "", "docker/a.yml", "/home/x/shop/docker/a.yml"),
        ] {
            let expected: PathBuf = expected.split('/').collect();
            let expected = if folder.starts_with('/') {
                PathBuf::from("/").join(expected)
            } else {
                expected
            };
            assert_eq!(
                Path::new(&path_from(Path::new(folder), prefix, file)),
                expected,
                "{folder} {file}"
            );
        }
    }

    #[test]
    fn a_line_is_taken_off_the_name() {
        let files = ["a.yml", "odd:7", r"C:\x.yml"];
        let exists = |name: &str| files.contains(&name);
        for (text, expected) in [
            ("a.yml", ("a.yml", None)),
            ("a.yml:14", ("a.yml", Some((14, None)))),
            ("a.yml:14:3", ("a.yml", Some((14, Some(3))))),
            ("odd:7", ("odd:7", None)),
            ("odd:7:2", ("odd:7", Some((2, None)))),
            (r"C:\x.yml", (r"C:\x.yml", None)),
            (r"C:\x.yml:3", (r"C:\x.yml", Some((3, None)))),
            ("gone.yml:3", ("gone.yml", Some((3, None)))),
            ("gone.yml:0", ("gone.yml:0", None)),
            ("gone.yml", ("gone.yml", None)),
            (":3", (":3", None)),
        ] {
            assert_eq!(split_line(text, exists), expected, "{text}");
        }
    }
}
