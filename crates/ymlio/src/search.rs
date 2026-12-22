//! Finds files by name, by folder and by a pattern such as `k8s/**/*.yml`.

use crate::command_line::Call;
use crate::failure::{Failure, Result};
use crate::files::is_own;
use crate::input::{explain, joined};
use crate::output::{say_note, some_of};
use std::fs;
use std::io::{Error, ErrorKind};
use std::path::{Component, Path, PathBuf};
use ymlio_core::is_yaml_name;

/// A file to read, and the name it gets in a combined file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct FoundFile {
    pub(crate) place: String,
    pub(crate) name: String,
    /// False for a file that comes from a folder or a pattern.
    pub(crate) is_named: bool,
}

const BETWEEN_FOLDERS: &[char] = if cfg!(windows) { &['/', '\\'] } else { &['/'] };

pub(crate) fn is_pattern(text: &str) -> bool {
    text.contains(['*', '?', '['])
}

/// The files of all words in their order. Those of a folder or a pattern are sorted by name.
pub(crate) fn find_files(call: &Call, words: &[String]) -> Result<Vec<FoundFile>> {
    let mut left_out = LeftOut::default();
    let found = find(call, words, &mut left_out)?;
    left_out.say(|_| true);
    Ok(found)
}

/// The files in a folder, without notes about what is left out.
pub(crate) fn files_in(call: &Call, folder: &str) -> Result<Vec<FoundFile>> {
    find(call, &[folder.to_string()], &mut LeftOut::default())
}

#[derive(Default)]
struct LeftOut {
    links: Vec<String>,
    /// Pipes and devices, reading them could wait forever.
    others: Vec<String>,
}

impl LeftOut {
    fn say(self, is_wanted: impl Fn(&str) -> bool) {
        let links: Vec<_> = self.links.into_iter().filter(|link| is_wanted(link)).collect();
        match links.as_slice() {
            [] => {}
            [link] => say_note(format!(
                "{link} is a symbolic link and is left out, name it directly to add it"
            )),
            _ => say_note(format!(
                "{} are symbolic links and are left out, name them directly to add them",
                some_of(&links, 3)
            )),
        }
        for place in self.others.iter().filter(|place| is_wanted(place)) {
            say_note(format!("{place} is not a regular file and is left out"));
        }
    }
}

fn find(call: &Call, words: &[String], left_out: &mut LeftOut) -> Result<Vec<FoundFile>> {
    let mut found = Vec::new();
    for word in words {
        match fs::metadata(word) {
            Ok(_) => add_place(call, &mut found, left_out, word, true)?,
            Err(_) if is_pattern(word) => {
                let matches = matches(word);
                if matches.is_empty() {
                    return Err(Failure::new(format!("no file matches the pattern {word}")));
                }
                for place in matches {
                    add_place(call, &mut found, left_out, &place, false)?;
                }
            }
            Err(error) => return Err(explain(call, word, &error)),
        }
    }
    Ok(found)
}

/// The YAML files of a folder or a pattern, or a named file whatever it is.
pub(crate) fn find_yaml(call: &Call, word: &str) -> Result<Vec<FoundFile>> {
    let mut left_out = LeftOut::default();
    let mut found = find(call, &[word.to_string()], &mut left_out)?;
    found.retain(|file| file.is_named || is_yaml_name(&file.place));
    left_out.say(|place| is_yaml_name(place) || Path::new(place).is_dir());
    Ok(found)
}

fn add_place(
    call: &Call,
    found: &mut Vec<FoundFile>,
    left_out: &mut LeftOut,
    place: &str,
    is_named: bool,
) -> Result<()> {
    let wrong = |place: &str, error: &Error| explain(call, place, error);
    let metadata = fs::metadata(place).map_err(|error| wrong(place, &error))?;
    if !is_named && !metadata.is_dir() && !metadata.is_file() {
        left_out.others.push(place.to_string());
        return Ok(());
    }
    if !metadata.is_dir() {
        found.push(FoundFile {
            place: place.to_string(),
            name: stored_name(place),
            is_named,
        });
        return Ok(());
    }
    let mut below = Vec::new();
    walk(Path::new(place), "", &mut |name, kind| match kind {
        Met::File => below.push(name.to_string()),
        Met::Link => left_out.links.push(joined(place, name)),
    })
    .map_err(|(place, error)| wrong(&place.to_string_lossy(), &error))?;
    let start = place.trim_end_matches(['/', '\\']);
    for name in below {
        let place = match start {
            "" => format!("/{name}"),
            "." => name.clone(),
            _ => format!("{start}/{name}"),
        };
        found.push(FoundFile {
            place,
            name,
            is_named: false,
        });
    }
    Ok(())
}

enum Met {
    File,
    Link,
}

/// Visits everything below a folder in the order of the names, but nothing below a link.
fn walk(folder: &Path, before: &str, visit: &mut impl FnMut(&str, Met)) -> std::result::Result<(), (PathBuf, Error)> {
    let wrong = |error| (folder.to_path_buf(), error);
    let entries = fs::read_dir(folder)
        .map_err(wrong)?
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(wrong)?;
    let mut entries: Vec<_> = entries.into_iter().map(|entry| (entry.file_name(), entry)).collect();
    entries.sort_by(|one, two| one.0.cmp(&two.0));
    for (name, entry) in entries {
        let Some(name) = name.to_str() else {
            let error = Error::new(ErrorKind::InvalidData, "its name is not UTF-8 text");
            return Err((entry.path(), error));
        };
        let full = format!("{before}{name}");
        let kind = entry.file_type().map_err(wrong)?;
        if kind.is_dir() {
            if name != ".git" {
                walk(&entry.path(), &format!("{full}/"), visit)?;
            }
        } else if kind.is_symlink() {
            visit(&full, Met::Link);
        } else if kind.is_file() && !is_rubbish(name) {
            visit(&full, Met::File);
        }
    }
    Ok(())
}

pub(crate) fn exclude(found: &mut Vec<FoundFile>, patterns: &[String]) {
    found.retain(|file| !patterns.iter().any(|pattern| is_excluded(&file.place, pattern)));
}

/// A pattern without `/` fits any file or folder on the way, one with `/` starts where the path starts.
fn is_excluded(place: &str, pattern: &str) -> bool {
    let (parts, wanted) = (parts_of(place), parts_of(pattern));
    match wanted.as_slice() {
        [] => false,
        [wanted] => parts.iter().any(|part| fits(wanted, part)),
        _ => parts.len() >= wanted.len() && wanted.iter().zip(parts).all(|(wanted, part)| fits(wanted, part)),
    }
}

fn parts_of(path: &str) -> Vec<&str> {
    let parts = path.split(BETWEEN_FOLDERS);
    parts.filter(|part| !matches!(*part, "" | ".")).collect()
}

/// Files of the system, and what a killed run left behind.
fn is_rubbish(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini") || is_own(name)
}

/// The key in a combined file. It never leads out of the folder, because a split would refuse that.
pub(crate) fn stored_name(place: &str) -> String {
    let path = Path::new(place);
    let mut parts: Vec<String> = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            Component::ParentDir => drop(parts.pop()),
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    if path.is_absolute() {
        return parts.pop().unwrap_or_default();
    }
    parts.join("/")
}

/// The folder in front of the first `*`, `?` or `[`.
pub(crate) fn fixed_folder(pattern: &str) -> String {
    let parts: Vec<&str> = pattern.split(BETWEEN_FOLDERS).collect();
    let fixed: Vec<&str> = parts.iter().copied().take_while(|part| !is_pattern(part)).collect();
    let fixed = if fixed.len() == parts.len() {
        fixed.get(..fixed.len() - 1).unwrap_or_default()
    } else {
        &fixed
    };
    match fixed {
        [] => ".".to_string(),
        [""] => "/".to_string(),
        _ => fixed.join("/"),
    }
}

fn matches(pattern: &str) -> Vec<String> {
    let mut parts = pattern.split(BETWEEN_FOLDERS).peekable();
    let mut found = vec![String::new()];
    if pattern.starts_with(BETWEEN_FOLDERS) {
        parts.next();
        found = vec!["/".to_string()];
    }
    let mut parts: Vec<&str> = parts.filter(|part| !part.is_empty()).collect();
    if parts.last() == Some(&"**") {
        parts.push("*");
    }
    let last = parts.pop().unwrap_or_default();
    let all_below = parts.last() == Some(&"**") && last == "*";
    for part in parts {
        found = found
            .iter()
            .flat_map(|folder| step(folder, part))
            // an empty name is the folder where the pattern starts
            .filter(|place| place.is_empty() || Path::new(place).is_dir())
            .collect();
    }
    let mut found: Vec<String> = found.iter().flat_map(|folder| step(folder, last)).collect();
    if all_below {
        found.retain(|place| !Path::new(place).is_dir());
    }
    found.sort();
    found.dedup();
    found
}

/// The entries of a folder that fit one part of a pattern. `**` is the folder and all folders below it.
fn step(folder: &str, part: &str) -> Vec<String> {
    let join = |name: &str| match folder {
        "" => name.to_string(),
        _ if folder.ends_with('/') => format!("{folder}{name}"),
        _ => format!("{folder}/{name}"),
    };
    if !is_pattern(part) {
        let place = join(part);
        return if fs::symlink_metadata(&place).is_ok() {
            vec![place]
        } else {
            Vec::new()
        };
    }
    let entries = fs::read_dir(if folder.is_empty() { "." } else { folder })
        .into_iter()
        .flatten()
        .flatten();
    if part == "**" {
        let mut all = vec![folder.to_string()];
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_folder && !name.starts_with('.') {
                all.extend(step(&join(&name), part));
            }
        }
        return all;
    }
    entries
        .filter_map(|entry| entry.file_name().into_string().ok())
        // as in a shell, only a dot in the pattern finds hidden files
        .filter(|name| !name.starts_with('.') || part.starts_with('.'))
        .filter(|name| fits(part, name))
        .map(|name| join(&name))
        .collect()
}

/// `*` stands for any letters, `?` for one, `[a-c]` for one of these and `[!a]` for any other.
fn fits(pattern: &str, name: &str) -> bool {
    let (pattern, name): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut at, mut place) = (0, 0);
    // where to go on if the last * has to take one letter more
    let mut again: Option<(usize, usize)> = None;
    loop {
        let step = match (pattern.get(at), name.get(place)) {
            (Some('*'), _) => {
                again = Some((at, place));
                Some((at + 1, place))
            }
            (Some('['), Some(letter)) => match read_set(pattern.get(at..).unwrap_or_default(), *letter) {
                Some((true, length)) => Some((at + length, place + 1)),
                Some((false, _)) => None,
                None if *letter == '[' => Some((at + 1, place + 1)),
                None => None,
            },
            (Some('?'), Some(_)) => Some((at + 1, place + 1)),
            (Some(wanted), Some(letter)) if wanted == letter => Some((at + 1, place + 1)),
            (None, None) => return true,
            _ => None,
        };
        (at, place) = match (step, again) {
            (Some(next), _) => next,
            (None, Some((star, from))) if from < name.len() => {
                again = Some((star, from + 1));
                (star + 1, from + 1)
            }
            _ => return false,
        };
    }
}

/// Says if a letter is in a set such as `[a-c]`, and how long the set is.
fn read_set(pattern: &[char], letter: char) -> Option<(bool, usize)> {
    let is_opposite = matches!(pattern.get(1), Some('!' | '^'));
    let start = if is_opposite { 2 } else { 1 };
    let end = start + 1 + pattern.get(start + 1..)?.iter().position(|one| *one == ']')?;
    let set = pattern.get(start..end)?;
    let mut is_in = false;
    let mut at = 0;
    while let Some(first) = set.get(at) {
        if let (Some('-'), Some(last)) = (set.get(at + 1), set.get(at + 2)) {
            is_in |= (*first..=*last).contains(&letter);
            at += 3;
        } else {
            is_in |= *first == letter;
            at += 1;
        }
    }
    Some((is_in != is_opposite, end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_fit_like_in_a_shell() {
        for (pattern, name, expected) in [
            ("*.yml", "a.yml", true),
            ("*.yml", "a.yaml", false),
            ("*", "", true),
            ("a*b*c", "aXbYbZc", true),
            ("a*b*c", "aXbYbZ", false),
            ("?.yml", "ä.yml", true),
            ("?.yml", ".yml", false),
            ("[a-c]x", "bx", true),
            ("[a-c]x", "dx", false),
            ("[!a-c]x", "dx", true),
            ("[]]x", "]x", true),
            ("[x", "[x", true),
            ("d*p", "deep", true),
        ] {
            assert_eq!(fits(pattern, name), expected, "{pattern} {name}");
        }
        let (stars, long) = ("*a".repeat(200), "a".repeat(5000) + "b");
        assert!(!fits(&stars, &long), "this ends quickly");
    }

    #[test]
    fn excluded_files_are_left_out() {
        let names = [
            "a.yml",
            "vendor/a.yml",
            "web/node_modules/x/c.yml",
            "k8s/old/d.yml",
            "./k8s/new/d.yml",
        ];
        for (pattern, expected) in [
            ("vendor", "a.yml web/node_modules/x/c.yml k8s/old/d.yml ./k8s/new/d.yml"),
            ("node_modules/", "a.yml vendor/a.yml k8s/old/d.yml ./k8s/new/d.yml"),
            ("a.yml", "web/node_modules/x/c.yml k8s/old/d.yml ./k8s/new/d.yml"),
            ("k8s/*", "a.yml vendor/a.yml web/node_modules/x/c.yml"),
            ("./k8s/new", "a.yml vendor/a.yml web/node_modules/x/c.yml k8s/old/d.yml"),
            (
                "old/d.yml",
                "a.yml vendor/a.yml web/node_modules/x/c.yml k8s/old/d.yml ./k8s/new/d.yml",
            ),
            (
                "",
                "a.yml vendor/a.yml web/node_modules/x/c.yml k8s/old/d.yml ./k8s/new/d.yml",
            ),
        ] {
            let file = |name: &&str| FoundFile {
                place: name.to_string(),
                name: name.to_string(),
                is_named: false,
            };
            let mut found: Vec<_> = names.iter().map(file).collect();
            exclude(&mut found, &[pattern.to_string()]);
            let left: Vec<_> = found.iter().map(|file| file.place.as_str()).collect();
            assert_eq!(left.join(" "), expected, "{pattern}");
        }
    }

    #[test]
    fn stored_names_never_lead_out() {
        for (place, expected) in [
            ("a.yml", "a.yml"),
            ("./conf/a.yml", "conf/a.yml"),
            ("../p/a.yml", "p/a.yml"),
            ("a/../b.yml", "b.yml"),
        ] {
            assert_eq!(stored_name(place), expected);
        }
        #[cfg(unix)]
        assert_eq!(stored_name("/tmp/x/a.yml"), "a.yml");
    }

    #[test]
    fn the_fixed_part_of_a_pattern_is_a_folder() {
        for (pattern, expected) in [
            ("k8s/**/*.yml", "k8s"),
            ("*.yml", "."),
            ("/etc/*.yml", "/etc"),
            ("/*.yml", "/"),
            ("a/b/c.yml", "a/b"),
            ("a/[b]/c.yml", "a"),
        ] {
            assert_eq!(fixed_folder(pattern), expected, "{pattern}");
        }
    }
}
