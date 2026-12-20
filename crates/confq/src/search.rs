//! Finds files by name, by folder and by a pattern such as `k8s/**/*.yml`.

use crate::command_line::{Call, shell_word};
use crate::failure::{Failure, Result};
use crate::fence;
use crate::files::is_own;
use crate::input::{ONLY_BY_PATTERN, explain, explain_folder};
use crate::language::telling_name;
use crate::output::{say_note, some_of};
use confq_core::text::on_one_line;
use confq_core::{Hcl, Json, Settings, is_env_example, is_markdown_name, is_toml_name, is_yaml_name};
use std::collections::HashSet;
use std::fs::{self, DirEntry, FileType};
use std::io::{Error, ErrorKind};
use std::path::{Component, Path};

/// A file to read, and the name it gets in a combined file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct FoundFile {
    pub(crate) place: String,
    pub(crate) name: String,
    /// False for a file that comes from a folder or a pattern.
    pub(crate) is_named: bool,
}

/// How many folders deep a file is looked for that is only needed for a tip.
const DEEPEST: usize = 3;

/// Nobody wants to change the files of installed packages with `**/package.json`.
const INSTALLED: &str = "node_modules";

const BETWEEN_FOLDERS: &[char] = if cfg!(windows) { &['/', '\\'] } else { &['/'] };

/// What to do if a pattern finds nothing. Most often the files are deeper.
fn other_pattern(word: &str) -> String {
    let (folder, name) = word.rsplit_once(BETWEEN_FOLDERS).unwrap_or((".", word));
    // a line break in the command could start a command in GitHub Actions
    let has_break = on_one_line(word) != word;
    if word.contains("**") || is_pattern(folder) || has_break || !Path::new(folder).is_dir() {
        return "check the pattern and the folder you are in".into();
    }
    format!(
        "{} also looks into the folders below",
        shell_word(&everywhere_below(folder, name))
    )
}

/// How the files are read that a name, a name with a line, or a pattern such as `**/.env*` or `*.ini` asks for.
pub(crate) fn settings_for(word: &str) -> Option<Settings> {
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let mut name = word;
    while let Some((before, _)) = name.rsplit_once(':').filter(|(_, number)| is_number(number)) {
        name = before;
    }
    let name = telling_name(name);
    let last = name.rsplit(BETWEEN_FOLDERS).next().unwrap_or(name);
    if is_pattern(last) && last.to_ascii_lowercase().contains(".env") {
        return Settings::of_name(".env");
    }
    Settings::of_name(name)
}

/// True if no message repeats a value of these files.
pub(crate) fn hides_values(word: &str) -> bool {
    settings_for(word).is_some_and(Settings::has_passwords)
}

fn is_json_name(name: &str) -> bool {
    Json::of_name(name).is_named()
}

pub(crate) fn is_pattern(text: &str) -> bool {
    text.contains(['*', '?', '['])
}

/// Not for a file or a folder with such a name.
pub(crate) fn is_markdown_pattern(word: &str) -> bool {
    is_pattern(word) && is_markdown_name(word) && fs::metadata(word).is_err()
}

/// The files of all words in their order. Those of a folder or a pattern are sorted by name.
pub(crate) fn find_files(call: &Call, words: &[String]) -> Result<Vec<FoundFile>> {
    let mut search = Search::new(call, &[]);
    words.iter().for_each(|word| search.add_word(word));
    search.finish()
}

/// The YAML files of a folder, those of a pattern, or a named file whatever it is, and the links that are left out.
/// `*.json` finds JSON files.
pub(crate) fn find_yaml(call: &Call, word: &str) -> Result<(Vec<FoundFile>, Vec<String>)> {
    let mut search = Search::new(call, &[]);
    search.has_only_yaml = true;
    search.has_markdown = is_markdown_name(word);
    search.add_word(word);
    let links = search.wanted(&search.links);
    Ok((search.finish()?, links))
}

/// Like `find_yaml`, but goes on after a failure and never opens what is excluded.
pub(crate) fn find_most_yaml(
    call: &Call,
    word: &str,
    excluded: &[String],
    with_markdown: bool,
    failures: &mut Vec<Failure>,
) -> Vec<FoundFile> {
    let mut search = Search::new(call, excluded);
    search.has_only_yaml = true;
    search.has_markdown = with_markdown && is_markdown_name(word);
    search.add_word(word);
    search.say_left_out();
    for failure in search.failures {
        if !failures.contains(&failure) {
            failures.push(failure);
        }
    }
    search.found
}

/// The same for a command that shows what is in the files. A note says if a folder also has JSON files.
pub(crate) fn find_yaml_to_show(call: &Call, word: &str, failures: &mut Vec<Failure>) -> Vec<FoundFile> {
    // nearly every project with JavaScript has them beside its YAML files
    const USUAL: [&str; 2] = ["package.json", "package-lock.json"];
    let found = find_most_yaml(call, word, &[], true, failures);
    if !found.is_empty()
        && let Some(note) = json_left_out(call, word, &USUAL)
    {
        say_note(note);
    }
    found
}

/// How to find the JSON files in a folder, `None` if there are only expected ones or some of a tool.
pub(crate) fn json_left_out(call: &Call, folder: &str, expected: &[&str]) -> Option<String> {
    if !Path::new(folder).is_dir() {
        return None;
    }
    let installed = [INSTALLED.to_string()];
    let mut search = Search::new(call, &installed);
    search.has_only_yaml = true;
    search.is_for_json = true;
    search.add_place(folder, true);
    let is_missed = |file: &&FoundFile| {
        let (folders, name) = file.name.rsplit_once('/').unwrap_or(("", &file.name));
        let is_of_a_tool = folders.split('/').any(|part| part.starts_with('.'));
        name.to_ascii_lowercase().ends_with(".json") && !expected.contains(&name) && !is_of_a_tool
    };
    let missed: Vec<&FoundFile> = search.found.iter().filter(is_missed).collect();
    let pattern = shell_word(&everywhere_below(folder, "*.json"));
    match missed.as_slice() {
        [] => None,
        [file] => Some(format!("{} is left out, {pattern} finds JSON files", file.place)),
        files => Some(format!("{} JSON files are left out, {pattern} finds them", files.len())),
    }
}

/// The pattern for a name in a folder and in all folders below it.
fn everywhere_below(folder: &str, name: &str) -> String {
    match folder.trim_end_matches(BETWEEN_FOLDERS) {
        "." => format!("**/{name}"),
        folder => format!("{folder}/**/{name}"),
    }
}

/// The files in a folder as far as it can be read, without any notes.
pub(crate) fn files_in(call: &Call, folder: &str) -> Vec<FoundFile> {
    let mut search = Search::new(call, &[]);
    search.add_place(folder, true);
    search.found
}

struct Search<'call> {
    call: &'call Call,
    excluded: &'call [String],
    has_excluded: bool,
    has_only_yaml: bool,
    /// The word ends with `.toml`.
    has_toml: bool,
    /// The word has the name of an HCL file, such as `*.tf`.
    has_hcl: bool,
    /// The word ends with `.md` or a similar name.
    has_markdown: bool,
    /// A pattern such as `**/.env*` or `*.ini` asks for these files too.
    settings: Option<Settings>,
    /// Files such as `.env.example`, which are only found if the pattern names them.
    examples: Vec<String>,
    /// Files such as `php.ini`, each with the reason.
    foreign: Vec<String>,
    /// The pattern ends with `.json` or another ending of JSON.
    is_for_json: bool,
    /// The pattern does not name the folder of installed packages, so `**` leaves it out.
    skips_installed: bool,
    /// A pattern with `**` has left out installed packages.
    has_installed: bool,
    found: Vec<FoundFile>,
    failures: Vec<Failure>,
    links: Vec<String>,
    /// Pipes and devices, reading them could wait forever.
    others: Vec<String>,
}

impl<'call> Search<'call> {
    fn new(call: &'call Call, excluded: &'call [String]) -> Search<'call> {
        Search {
            call,
            excluded,
            has_excluded: false,
            has_only_yaml: false,
            has_toml: false,
            has_hcl: false,
            has_markdown: false,
            settings: None,
            examples: Vec::new(),
            foreign: Vec::new(),
            is_for_json: false,
            skips_installed: false,
            has_installed: false,
            found: Vec::new(),
            failures: Vec::new(),
            links: Vec::new(),
            others: Vec::new(),
        }
    }

    fn finish(self) -> Result<Vec<FoundFile>> {
        if self.failures.is_empty() {
            self.say_left_out();
        }
        Failure::all(self.failures)?;
        Ok(self.found)
    }

    /// Without the places that no name of a wanted file belongs to.
    fn wanted(&self, places: &[String]) -> Vec<String> {
        let is_wanted = |place: &&String| self.is_wanted(place) || Path::new(place.as_str()).is_dir();
        places.iter().filter(is_wanted).cloned().collect()
    }

    fn say_left_out(&self) {
        let links = self.wanted(&self.links);
        match links.as_slice() {
            [] => {}
            [link] => say_note(format!(
                "{} is a symbolic link and is left out, name it directly to add it",
                on_one_line(link)
            )),
            _ => say_note(format!(
                "{} are symbolic links and are left out, name them directly to add them",
                on_one_line(&some_of(&links, 3))
            )),
        }
        self.foreign.iter().for_each(say_note);
        if !self.examples.is_empty() {
            let (verb, what) = if self.examples.len() == 1 {
                ("is", "an example")
            } else {
                ("are", "examples")
            };
            say_note(format!(
                "{} {verb} left out as {what}, name a file or '.env.example' in the pattern to add it",
                on_one_line(&some_of(&self.examples, 3))
            ));
        }
        if self.has_installed {
            say_note(format!(
                "{INSTALLED} is left out, a pattern with its name finds the files in it"
            ));
        }
        for place in self.others.iter().filter(|place| self.is_wanted_by_pattern(place)) {
            say_note(format!("{} is not a regular file and is left out", on_one_line(place)));
        }
    }

    fn is_excluded(&mut self, place: &str) -> bool {
        let is_excluded = self.excluded.iter().any(|pattern| is_excluded(place, pattern));
        self.has_excluded |= is_excluded;
        is_excluded
    }

    fn add_word(&mut self, word: &str) {
        if !is_pattern(word) || fs::metadata(word).is_ok() {
            if !self.is_excluded(word) {
                self.add_place(word, true);
            }
            return;
        }
        self.is_for_json = self.has_only_yaml && is_json_name(word);
        self.skips_installed = (self.is_for_json || self.has_markdown || is_toml_name(word))
            && !word.split(BETWEEN_FOLDERS).any(|part| part == INSTALLED);
        let failures = self.failures.len();
        let places = self.matches(word);
        if places.is_empty() && self.failures.len() == failures && !self.has_excluded {
            let failure = Failure::new(format!("no file matches the pattern {}", on_one_line(word)));
            self.failures.push(failure.tip(other_pattern(word)));
        }
        self.has_toml = is_toml_name(word);
        self.has_hcl = Hcl::of_name(word).is_some();
        self.settings = settings_for(word);
        let has_examples = is_env_example(&word.replace('*', ""));
        for place in places {
            if self.settings.is_some() && !has_examples && is_env_example(&place) {
                self.examples.push(place);
            } else if let Some(reason) = Settings::why_not(&place, "").filter(|_| Settings::of_name(&place).is_none()) {
                self.foreign
                    .push(format!("{}: {reason}, so it is left out", on_one_line(&place)));
            } else if self.settings.is_none() || !Path::new(&place).is_dir() {
                // a folder .env holds the packages of Python
                self.add_place(&place, false);
            }
        }
        if self.has_only_yaml {
            // a folder such as x.yml can fit, and what is in it too
            let mut known = HashSet::new();
            self.found.retain(|file| known.insert(file.place.clone()));
        }
    }

    fn add_place(&mut self, place: &str, is_named: bool) {
        let metadata = match fence::check(Path::new(place)).and_then(|()| fs::metadata(place)) {
            Ok(metadata) => metadata,
            Err(error) => {
                self.failures.push(explain(self.call, place, &error));
                return;
            }
        };
        if metadata.is_dir() {
            self.walk(place, "");
        } else if !is_named && !metadata.is_file() {
            self.others.push(place.to_string());
        } else if is_named || self.is_wanted_by_pattern(place) {
            self.found.push(FoundFile {
                place: place.to_string(),
                name: stored_name(place),
                is_named,
            });
        }
    }

    fn is_wanted(&self, name: &str) -> bool {
        !self.has_only_yaml || is_yaml_name(name) || self.is_for_json && is_json_name(name)
    }

    /// A folder means only its YAML files, but a pattern can name other files too.
    fn is_wanted_by_pattern(&self, name: &str) -> bool {
        self.is_wanted(name)
            || self.has_toml && is_toml_name(name)
            || self.has_hcl && Hcl::of_name(name).is_some()
            || self.has_markdown && is_markdown_name(name)
            || self.is_like_asked(name)
    }

    fn is_like_asked(&self, name: &str) -> bool {
        let settings = self.settings.zip(Settings::of_name(name));
        settings.is_some_and(|(asked, found)| asked.is_env() == found.is_env())
    }

    /// Adds everything below a folder in the order of the names, but nothing below a link.
    fn walk(&mut self, start: &str, before: &str) {
        let place_of = |name: &str| match start.trim_end_matches(['/', '\\']) {
            _ if name.is_empty() => start.to_string(),
            "." => name.to_string(),
            start => format!("{start}/{name}"),
        };
        let folder = place_of(before.trim_end_matches('/'));
        for entry in self.entries(&folder).unwrap_or_default() {
            let short = entry.file_name().to_string_lossy().into_owned();
            let name = format!("{before}{short}");
            let place = place_of(&name);
            if self.is_excluded(&place) {
                continue;
            }
            let Some(kind) = self.kind(&place, &entry) else {
                continue;
            };
            if kind.is_symlink() {
                self.links.push(place);
            } else if kind.is_dir() {
                if short != ".git" && self.has_readable_name(&place, &entry, false) {
                    self.walk(start, &format!("{name}/"));
                }
            } else if kind.is_file()
                && !is_rubbish(&short)
                && self.has_readable_name(&place, &entry, self.is_wanted(&short))
                && self.is_wanted(&short)
            {
                self.found.push(FoundFile {
                    place,
                    name,
                    is_named: false,
                });
            }
        }
    }

    /// The entries of a folder, sorted by name. `None` if it cannot be read.
    fn entries(&mut self, folder: &str) -> Option<Vec<DirEntry>> {
        let entries = fence::check(Path::new(or_here(folder))).and_then(|()| fs::read_dir(or_here(folder)));
        match entries.and_then(Iterator::collect::<std::io::Result<Vec<_>>>) {
            Ok(mut entries) => {
                entries.sort_by_key(DirEntry::file_name);
                Some(entries)
            }
            Err(error) => {
                self.failures.push(explain_folder(or_here(folder), &error));
                None
            }
        }
    }

    fn kind(&mut self, place: &str, entry: &DirEntry) -> Option<FileType> {
        let kind = entry.file_type();
        kind.map_err(|error| self.failures.push(explain(self.call, place, &error)))
            .ok()
    }

    fn has_readable_name(&mut self, place: &str, entry: &DirEntry, is_wanted: bool) -> bool {
        let is_readable = entry.file_name().to_str().is_some();
        if !is_readable && (is_wanted || entry.path().is_dir()) {
            let message = format!("{} cannot be read: its name is not UTF-8 text", on_one_line(place));
            self.failures.push(Failure::new(message));
        }
        is_readable
    }

    fn matches(&mut self, pattern: &str) -> Vec<String> {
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
            let places: Vec<String> = found.iter().flat_map(|folder| self.step(folder, part)).collect();
            // an empty name is the folder where the pattern starts
            let is_folder = |place: &String| place.is_empty() || self.is_folder(place);
            found = places.into_iter().filter(is_folder).collect();
        }
        let mut found: Vec<String> = found.iter().flat_map(|folder| self.step(folder, last)).collect();
        if all_below {
            found.retain(|place| !Path::new(place).is_dir());
        }
        found.sort();
        found.dedup();
        found
    }

    fn is_folder(&mut self, place: &str) -> bool {
        match fence::check(Path::new(place)).and_then(|()| fs::metadata(place)) {
            Ok(found) => found.is_dir(),
            Err(error) => {
                if !is_missing(&error) {
                    self.failures.push(explain(self.call, place, &error));
                }
                false
            }
        }
    }

    /// The entries of a folder that fit one part of a pattern. `**` is the folder and all folders below it.
    fn step(&mut self, folder: &str, part: &str) -> Vec<String> {
        let join = |name: &str| match folder {
            "" => name.to_string(),
            _ if folder.ends_with('/') => format!("{folder}{name}"),
            _ => format!("{folder}/{name}"),
        };
        if !is_pattern(part) {
            let place = join(part);
            if self.is_excluded(&place) {
                return Vec::new();
            }
            return match fs::symlink_metadata(&place) {
                Ok(_) => vec![place],
                Err(error) => {
                    if !is_missing(&error) {
                        self.failures.push(explain_folder(or_here(folder), &error));
                    }
                    Vec::new()
                }
            };
        }
        let is_deep = part == "**";
        let Some(entries) = self.entries(folder) else {
            return Vec::new();
        };
        let mut all = Vec::new();
        if is_deep {
            all.push(folder.to_string());
        }
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let place = join(&name);
            // as in a shell, only a dot in the pattern finds hidden files
            let is_hidden = name.starts_with('.') && !part.starts_with('.');
            if is_hidden || !fits(part, &name) {
                continue;
            }
            if is_deep && !self.kind(&place, &entry).is_some_and(|kind| kind.is_dir()) {
                continue;
            }
            let is_wanted = self.is_wanted_by_pattern(&place);
            if self.is_excluded(&place) || !self.has_readable_name(&place, &entry, is_wanted) {
                continue;
            }
            if is_deep && self.skips_installed && name == INSTALLED {
                self.has_installed = true;
                continue;
            }
            if is_deep {
                all.extend(self.step(&place, part));
            } else {
                all.push(place);
            }
        }
        all
    }
}

fn or_here(folder: &str) -> &str {
    if folder.is_empty() { "." } else { folder }
}

fn is_missing(error: &Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::InvalidFilename
    )
}

/// A pattern without `/` fits any file or folder on the way, one with `/` starts where the path starts.
fn is_excluded(place: &str, pattern: &str) -> bool {
    let (parts, wanted) = (parts_of(place), parts_of(pattern));
    match wanted.as_slice() {
        [] => false,
        [wanted] => parts.iter().any(|part| fits(wanted, part)),
        _ => leads_to(&wanted, &parts),
    }
}

/// True if the pattern fits the whole path or its start. `**` stands for any number of folders, also none.
fn leads_to(wanted: &[&str], parts: &[&str]) -> bool {
    // how many parts the pattern can have used so far
    let mut used = vec![0];
    for wanted in wanted {
        used = match (*wanted, used.first()) {
            (_, None) => return false,
            ("**", Some(first)) => (*first..=parts.len()).collect(),
            _ => {
                used.retain(|count| parts.get(*count).is_some_and(|part| fits(wanted, part)));
                used.iter().map(|count| count + 1).collect()
            }
        };
    }
    !used.is_empty()
}

fn parts_of(path: &str) -> Vec<&str> {
    let parts = path.split(BETWEEN_FOLDERS);
    parts.filter(|part| !matches!(*part, "" | ".")).collect()
}

/// Files of the system, and what a killed run left behind.
fn is_rubbish(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini") || is_own(name)
}

/// The failure for a folder without YAML. It names the JSON and the TOML in it.
pub(crate) fn no_yaml_in(call: &Call, word: &str) -> Failure {
    if let Some(settings) = settings_for(word) {
        let kind = if settings.is_env() { ".env" } else { "INI" };
        return Failure::new(format!("there are no {kind} files for {}", on_one_line(word)));
    }
    let json = json_left_out(call, word, &[]).unwrap_or_else(|| ONLY_BY_PATTERN.into());
    Failure::new(format!("there are no .yml or .yaml files in {}", on_one_line(word)))
        .tip(json)
        .tip(tip_for_toml(word).unwrap_or_default())
        .tip(tip_for_hcl(word).unwrap_or_default())
}

/// The pattern for the TOML files in a folder, `None` if it has none.
pub(crate) fn tip_for_toml(folder: &str) -> Option<String> {
    let name = first_name(Path::new(folder), DEEPEST, &is_toml_name)?;
    let pattern = shell_word(&everywhere_below(folder, &name));
    Some(format!(
        "a folder means its YAML files, so name TOML with a pattern: {pattern}"
    ))
}

/// The pattern for a folder with HCL in it, such as `infra/**/*.tf`.
pub(crate) fn tip_for_hcl(folder: &str) -> Option<String> {
    let is_hcl = |name: &str| Hcl::of_name(name).is_some();
    let name = first_name(Path::new(folder), DEEPEST, &is_hcl)?;
    let files = match name.rsplit_once('.') {
        Some((_, end)) if is_hcl(&format!(".{end}")) => format!("*.{end}"),
        _ => name,
    };
    let pattern = shell_word(&everywhere_below(folder, &files));
    Some(format!(
        "a folder means its YAML files, so name HCL with a pattern: {pattern}"
    ))
}

/// The name of the first wanted file, the ones closest to the folder first.
fn first_name(folder: &Path, deepest: usize, is_wanted: &dyn Fn(&str) -> bool) -> Option<String> {
    let entries = fs::read_dir(folder).ok()?.filter_map(|entry| {
        let entry = entry.ok()?;
        let name = entry.file_name().to_str()?.to_string();
        let is_shown = !name.starts_with('.') && !name.contains(char::is_control);
        is_shown.then(|| (name, entry.path(), entry.file_type().is_ok_and(|kind| kind.is_dir())))
    });
    let mut entries: Vec<_> = entries.collect();
    entries.sort();
    let mut files = entries
        .iter()
        .filter(|(name, _, is_folder)| !is_folder && is_wanted(name));
    if let Some((name, _, _)) = files.next() {
        return Some(name.clone());
    }
    let below = deepest.checked_sub(1)?;
    let mut folders = entries.iter().filter(|(_, _, is_folder)| *is_folder);
    folders.find_map(|(_, path, _)| first_name(path, below, is_wanted))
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
            ("**/node_modules/**", "a.yml vendor/a.yml k8s/old/d.yml ./k8s/new/d.yml"),
            (
                "**/vendor",
                "a.yml web/node_modules/x/c.yml k8s/old/d.yml ./k8s/new/d.yml",
            ),
            ("**/a.yml", "web/node_modules/x/c.yml k8s/old/d.yml ./k8s/new/d.yml"),
            ("k8s/**/d.yml", "a.yml vendor/a.yml web/node_modules/x/c.yml"),
            ("web/**/**/c.yml", "a.yml vendor/a.yml k8s/old/d.yml ./k8s/new/d.yml"),
            (
                "web/**/d.yml",
                "a.yml vendor/a.yml web/node_modules/x/c.yml k8s/old/d.yml ./k8s/new/d.yml",
            ),
            ("**", ""),
        ] {
            let left: Vec<_> = names.into_iter().filter(|name| !is_excluded(name, pattern)).collect();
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
