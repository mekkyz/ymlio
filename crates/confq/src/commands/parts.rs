//! The flags of `split`, `check` and `combine --into`, and the files of a split.

use super::option;
use crate::command_line::{Call, completion, shell_word};
use crate::failure::{Failure, Result};
use crate::files::{folded, read_content};
use crate::input::{
    STANDARD_INPUT, Source, decode, explain, explain_folder, explained, is_inside, is_same_file, joined, note_stopped,
    note_stopped_in, read_below, settle_folder, shown_name, similar_name, valid_part,
};
use crate::output::{plural, say_note, some_of};
use crate::places::{Choice, Named, Wanted};
use crate::search::{FoundFile, files_in, find_files};
use clap::Command;
use confq_core::program::PROGRAM;
use confq_core::{File, Kind, PartFormat, Path, Plan, SplitBy, SplitOptions, Tree};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::Path as Folder;

/// How a file is taken apart.
pub(super) struct PartOptions {
    pub(super) format: PartFormat,
    by: SplitBy,
    typed_by: Option<String>,
    at: Option<Wanted>,
    name_pattern: Option<String>,
    has_files_outside: bool,
}

impl PartOptions {
    pub(super) fn flags(command: Command) -> Command {
        command
            .arg(
                option(
                    "at",
                    "PATH",
                    "Take apart the map or the list at this path,\nsuch as services",
                )
                .add(completion::path_completer()),
            )
            .arg(option(
                "by",
                "key|document",
                "What becomes a file, default: document if there\nare several, key if there is one",
            ))
            .arg(option(
                "name",
                "PATTERN",
                "The names of the files, such as\n'{namespace}/{kind}-{name}.yml'",
            ))
            .arg(super::switch(
                "json",
                "The parts of a JSON file are .json files, with // too",
            ))
            .arg(super::switch(
                "allow-outside",
                "Let __IMPORT read files outside the folder of FILE",
            ))
    }

    /// `FILE:LINE` means the same as `--at`.
    pub(super) fn of(call: &Call, word: &str, named: &Named) -> Result<PartOptions> {
        let typed_by = call.value("by");
        let by = match typed_by.as_deref() {
            None => SplitBy::default(),
            Some("key") => SplitBy::Key,
            Some("document") => SplitBy::Document,
            Some(other) => {
                let message = format!("--by is key or document, not \"{other}\"");
                return Err(call.unknown_word(message, other, &["key", "document"]));
            }
        };
        let line = Wanted::line(word, named);
        let at = match call.value("at").filter(|at| !at.is_empty()) {
            Some(_) if line.is_some() => {
                return Err(Failure::wrong_use(format!(
                    "{word} already names a place, so --at is not needed"
                )));
            }
            Some(at) => Some(Wanted::path(call, &at)?),
            None => line,
        };
        Ok(PartOptions {
            format: if call.has("json") {
                PartFormat::Json
            } else {
                PartFormat::Yaml
            },
            by,
            typed_by,
            at,
            name_pattern: call.value("name").filter(|name| !name.is_empty()),
            has_files_outside: call.has("allow-outside"),
        })
    }

    /// The exact path of `--at`.
    pub(super) fn place(&self, call: &Call, source: &Source, tree: &Tree) -> Result<Option<Path>> {
        let Some(wanted) = &self.at else {
            return Ok(None);
        };
        match Choice::default().one(call, source, tree, wanted) {
            Ok((_, path)) => Ok(Some(path)),
            // the split itself says best what it needs
            Err(failure) => match wanted {
                Wanted::Path { typed, .. } => typed.parse().map(Some).map_err(|_| failure),
                Wanted::Line { .. } => Err(failure),
            },
        }
    }

    /// Runs something with the options for the core, which borrow the function for imports.
    pub(super) fn with<Found>(
        &self,
        name: &str,
        place: Option<&Path>,
        only: &[String],
        run: impl FnOnce(&SplitOptions) -> Found,
    ) -> Found {
        let folder = match Folder::new(name).parent() {
            Some(parent) if name != STANDARD_INPUT && !parent.as_os_str().is_empty() => parent,
            _ => Folder::new("."),
        };
        let import = |wanted: &str| read_import(folder, wanted, self.has_files_outside);
        run(&SplitOptions {
            format: self.format,
            by: self.by,
            at: place,
            name_pattern: self.name_pattern.as_deref(),
            only,
            import: Some(&import),
        })
    }

    /// Reads a part of the text with this tree.
    pub(super) fn part_tree<'text>(&self, tree: &Tree, place: &str, text: &'text str) -> Result<Tree<'text>> {
        match self.format {
            PartFormat::Yaml => valid_part(place, text),
            PartFormat::Json => explained(place, tree.read_part(text)),
        }
    }

    pub(super) fn plan(&self, call: &Call, source: &Source, tree: &Tree, only: &[String]) -> Result<Plan> {
        let place = self.place(call, source, tree)?;
        self.with(&source.name, place.as_ref(), only, |options| tree.plan_split(options))
            .map_err(|problem| match &self.at {
                Some(at) if problem.code != "several-documents" => {
                    Choice::default().explain(call, source, tree, at, problem)
                }
                _ => Failure::from(problem).in_file(source.shown_name()),
            })
    }

    /// The `--at` that the files in this folder are probably from, if none was given. `None` in it is the whole file.
    pub(super) fn probable_place(&self, source: &Source, tree: &Tree, folder: &str) -> Option<Option<Path>> {
        const MOST_TRIED: usize = 20;
        const LARGEST: usize = 1 << 18;
        if self.at.is_some() || source.text.len() > LARGEST {
            return None;
        }
        let keys = tree
            .documents()
            .first()
            .and_then(|document| document.root)
            .into_iter()
            .flat_map(|root| tree.entries(root));
        let keys = keys.filter(|(_, value)| tree.node(*value).kind != Kind::Scalar);
        let places = keys.map(|(_, value)| Some(tree.locate_value(value).1));
        let count = |place: &Option<Path>| {
            let plan = self.with(&source.name, place.as_ref(), &[], |options| tree.plan_split(options));
            let plan = plan.ok()?;
            let is_there = |name: &str| Folder::new(folder).join(name).is_file();
            let there = plan.files().iter().filter(|file| is_there(&file.name)).count();
            (there > 0 && there * 2 >= plan.files().len()).then_some(there)
        };
        let found = [None].into_iter().chain(places.take(MOST_TRIED));
        let found = found.filter_map(|place| Some((count(&place)?, place)));
        found
            .reduce(|best, next| if next.0 > best.0 { next } else { best })
            .map(|(_, place)| place)
    }

    /// The command that puts the parts of a split back.
    pub(super) fn way_back(&self, name: &str, folder: &str, place: Option<&Path>) -> String {
        let command = format!("{PROGRAM} combine {} --into {}", as_word(folder), shell_word(name));
        self.with_flags(command, place)
    }

    /// The command that writes all parts anew.
    pub(super) fn way_there(&self, name: &str, folder: &str, place: Option<&Path>) -> String {
        let command = format!("{PROGRAM} split {} -o {} --force", as_word(name), shell_word(folder));
        self.with_flags(command, place)
    }

    fn with_flags(&self, command: String, place: Option<&Path>) -> String {
        let mut words = vec![command];
        let place = place.map(ToString::to_string);
        for (flag, value) in [
            ("--at", &place),
            ("--by", &self.typed_by),
            ("--name", &self.name_pattern),
        ] {
            if let Some(value) = value {
                words.push(format!("{flag} {}", shell_word(value)));
            }
        }
        if self.format == PartFormat::Json {
            words.push("--json".into());
        }
        if self.has_files_outside {
            words.push("--allow-outside".into());
        }
        words.join(" ")
    }
}

/// A name that starts with `-` is not read as a flag then.
fn as_word(name: &str) -> String {
    shell_word(&if name.starts_with('-') {
        format!("./{name}")
    } else {
        name.to_string()
    })
}

/// Reads the file that `__IMPORT` names, its place counts from the folder of FILE.
fn read_import(folder: &Folder, wanted: &str, may_be_outside: bool) -> std::result::Result<String, String> {
    let name = Folder::new(wanted);
    let shown = folder.display();
    if !may_be_outside && !is_inside(name) {
        return Err(format!(
            "it is outside the folder {shown}, use --allow-outside if this is right"
        ));
    }
    let place = folder.join(name);
    let found = fs::metadata(&place).map_err(|error| match error.kind() {
        ErrorKind::NotFound => format!("there is no such file in the folder {shown}"),
        _ => error.to_string(),
    })?;
    if !found.is_file() {
        return Err("it is not a regular file".into());
    }
    let content = if may_be_outside {
        read_content(&place).map(Some)
    } else {
        read_below(folder, wanted)
    };
    let content = content
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("it leads out of the folder {shown}, use --allow-outside if this is right"))?;
    String::from_utf8(content).map_err(|_| "it is not UTF-8 text".to_string())
}

/// The files in the folder of a split.
#[derive(Default)]
pub(super) struct PartFiles {
    format: PartFormat,
    /// Parts with an entry, and new ones.
    pub(super) files: Vec<File>,
    pub(super) folders: Vec<String>,
    /// The names of the new files.
    pub(super) added: Vec<String>,
    /// Files that differ from a part only in capital letters, with the name of the part.
    pub(super) twins: Vec<(String, String)>,
    /// Files without an entry that cannot be parts.
    left_out: Vec<String>,
    /// The combined file is in the folder too, so other files there are no parts.
    is_mixed: bool,
}

impl PartFiles {
    /// Reads the parts, and all other files in the folder that could be new ones.
    pub(super) fn read(call: &Call, format: PartFormat, plan: &Plan, name: &str, folder: &str) -> Result<PartFiles> {
        let mut result = PartFiles {
            format,
            ..PartFiles::default()
        };
        let mut known: HashMap<String, &str> = HashMap::new();
        for planned in plan.files() {
            known.insert(folded(&planned.name), &planned.name);
            let Some(text) = read_part(folder, &planned.name)? else {
                continue;
            };
            result.files.push(File {
                is_text: planned.mark.is_some(),
                ..File::yaml(&planned.name, text)
            });
        }
        let is_there = |name: &&String| Folder::new(folder).join(name).is_dir();
        result.folders = plan.folders().iter().filter(is_there).cloned().collect();
        let others = find_files(call, &[folder.to_string()])?;
        let is_whole = |place: &str| name != STANDARD_INPUT && is_same_file(place, name);
        result.is_mixed = others.iter().any(|other| is_whole(&other.place));
        for other in others {
            if is_whole(&other.place) {
                continue;
            }
            if let Some(part) = known.get(&folded(&other.name)) {
                // on some systems both names are the same file
                if *part != other.name && !is_same_file(&other.place, joined(folder, part)) {
                    result.twins.push((other.place, joined(folder, part)));
                }
                continue;
            }
            let part = File {
                is_text: !format.is_name(&other.name),
                ..File::yaml(&other.name, "")
            };
            if result.is_mixed || !plan.takes(&part) {
                result.left_out.push(other.name);
                continue;
            }
            let content =
                read_content(Folder::new(&other.place)).map_err(|error| explain(call, &other.place, &error))?;
            let text = decode(&other.place, &content)?.to_string();
            result.files.push(File { text, ..part });
            result.added.push(other.name);
        }
        Ok(result)
    }

    /// The same call for `.json` files, if the folder of a JSON file has some.
    pub(super) fn json_tip(&self, call: &Call, source: &Source) -> Option<String> {
        let is_json = |name: &String| PartFormat::Json.is_name(name);
        let has_some = self.format == PartFormat::Yaml && self.left_out.iter().any(is_json);
        (has_some && is_json(&source.name)).then(|| format!("{} works with .json files", call.with("--json")))
    }

    pub(super) fn say_left_out(&self, name: &str) {
        const MOST_SHOWN: usize = 3;
        if self.left_out.is_empty() {
            return;
        }
        let names = some_of(&self.left_out, MOST_SHOWN);
        let name = shown_name(name);
        say_note(if self.is_mixed {
            format!("{name} is in the same folder, so files without an entry do not count as new parts: {names}")
        } else {
            let kind = match self.format {
                PartFormat::Yaml => "YAML",
                PartFormat::Json => "JSON",
            };
            format!("files that are not {kind} have no place in {name} and are left out: {names}")
        });
    }
}

/// Says which files in the folder have no entry any more. A split does not delete them.
pub(super) fn say_old_parts(call: &Call, format: PartFormat, plan: &Plan, source: &Source, folder: &str) {
    const MOST_SHOWN: usize = 5;
    let others = files_in(call, folder);
    let is_source = |other: &FoundFile| source.name != STANDARD_INPUT && is_same_file(&other.place, &source.name);
    if others.iter().any(is_source) {
        return;
    }
    let known: HashSet<String> = plan.files().iter().map(|file| folded(&file.name)).collect();
    let is_old = |other: &FoundFile| {
        let is_text = !format.is_name(&other.name);
        let part = File {
            is_text,
            ..File::yaml(&other.name, "")
        };
        !known.contains(&folded(&other.name)) && plan.takes(&part)
    };
    let old: Vec<String> = others.into_iter().filter(is_old).map(|other| other.place).collect();
    let (names, name) = (some_of(&old, MOST_SHOWN), source.shown_name());
    match old.len() {
        0 => {}
        1 => say_note(format!(
            "{names} has no entry in {name}. If it is an old part, remove it, because combine takes it too"
        )),
        _ => say_note(format!(
            "{names} have no entry in {name}. If they are old parts, remove them, because combine takes them too"
        )),
    }
}

pub(super) fn about_twin(place: &str, part: &str) -> String {
    format!("{place}: differs from {part} only in capital letters, rename it")
}

/// The text of a part, `None` if its file is missing.
pub(super) fn read_part(folder: &str, name: &str) -> Result<Option<String>> {
    let place = joined(folder, name);
    note_stopped(&place);
    match read_below(Folder::new(folder), name) {
        Ok(Some(content)) => Ok(Some(decode(&place, &content)?.to_string())),
        Ok(None) => Err(Failure::new(format!(
            "{place} is a link that leads out of the folder {folder}"
        ))),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(None),
        Err(error) if Folder::new(&place).is_dir() => {
            Err(Failure::new(format!("{place} is a folder and not a part: {error}")))
        }
        Err(error) => Err(Failure::new(format!("{place} cannot be read: {error}"))),
    }
}

/// Checks that the folder is there, and repairs it after a stopped run.
pub(super) fn open_folder(call: &Call, folder: &str, only_reads: bool) -> Result<()> {
    let place = Folder::new(folder);
    if place.is_file() {
        let failure = Failure::new(format!("{folder} is a file and not the folder with the parts"));
        let around = place
            .parent()
            .and_then(Folder::to_str)
            .filter(|around| !around.is_empty());
        return Err(failure.tip(around.map_or_else(
            || format!("name the folder that {PROGRAM} split has made"),
            |around| call.did_you_mean(folder, around),
        )));
    }
    if let Err(error) = fs::read_dir(place) {
        if !matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) {
            return Err(explain_folder(folder, &error));
        }
        let failure = Failure::new(format!("there is no folder {folder}"));
        let similar = similar_name(folder, |entry| entry.is_dir());
        return Err(failure.tip(
            similar
                .map(|similar| call.did_you_mean(folder, &similar))
                .unwrap_or_default(),
        ));
    }
    if only_reads {
        note_stopped_in(folder);
        return Ok(());
    }
    settle_folder(folder)
}

pub(super) fn parts_of(plan: &Plan) -> String {
    plural(plan.files().len() + plan.folders().len(), "part")
}
