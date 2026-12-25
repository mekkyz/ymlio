//! The list of all commands. Each one has a file of its own.

mod again;
pub(crate) mod built_in;
mod changes;
mod check;
mod combine;
mod completion;
mod delete;
mod diff;
mod docs;
mod edit;
mod findings;
mod generated;
mod get;
mod image_tag;
mod json_changes;
mod json_values;
pub(crate) mod judges;
pub(crate) mod kustomize;
pub(crate) mod library;
mod lint;
mod log;
pub(crate) mod look;
mod lsp;
mod many;
mod mcp;
mod merge;
mod merge_open;
mod move_entry;
mod names;
pub(crate) mod new_keys;
mod one_file;
mod own_comments;
mod parts;
mod patch;
mod patched;
mod paths;
mod put_back;
mod questions;
mod rename;
mod repairs;
pub(crate) mod schema_files;
mod set;
mod sort;
mod split;
mod targets;
pub(crate) mod tool;
mod validate;
mod version;
pub(crate) mod wanted;
mod why;

use crate::command_line::Call;
use crate::failure::{Answer, Result};
use clap::{Arg, ArgAction, Command, ValueHint};
use confq_core::program::PROGRAM;

pub(crate) struct Entry {
    pub(crate) name: &'static str,
    /// Where the first page shows it, `None` for a hidden command.
    pub(crate) group: Option<Group>,
    /// Its line on the first page.
    pub(crate) line: &'static str,
    /// The first line of its help.
    pub(crate) summary: &'static str,
    pub(crate) text: &'static str,
    /// What follows its name, one line for each form.
    pub(crate) usage: &'static str,
    pub(crate) examples: &'static str,
    pub(crate) define: fn(Command) -> Command,
    pub(crate) run: fn(&Call) -> Result<Answer>,
}

impl Entry {
    /// Such as `confq get FILE PATH [OPTIONS]`.
    pub(crate) fn usage_lines(&self) -> Vec<String> {
        let line = |words| format!("{PROGRAM} {} {words}", self.name).trim_end().to_string();
        self.usage.split('\n').map(line).collect()
    }
}

/// The parts of the first page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Group {
    TakeApart,
    Change,
    Find,
    More,
}

impl Group {
    pub(crate) const ALL: [Group; 4] = [Group::TakeApart, Group::Change, Group::Find, Group::More];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Group::TakeApart => "Take apart and put together",
            Group::Change => "Look and change",
            Group::Find => "Find",
            Group::More => "More",
        }
    }
}

/// In the order of the first page.
pub(crate) const ALL: &[Entry] = &[
    split::ENTRY,
    combine::ENTRY,
    check::ENTRY,
    merge::ENTRY,
    get::ENTRY,
    set::ENTRY,
    delete::ENTRY,
    rename::ENTRY,
    move_entry::ENTRY,
    sort::ENTRY,
    edit::ENTRY,
    patch::ENTRY,
    paths::ENTRY,
    why::ENTRY,
    log::ENTRY,
    diff::ENTRY,
    lint::ENTRY,
    validate::ENTRY,
    lsp::ENTRY,
    mcp::ENTRY,
    completion::ENTRY,
    version::ENTRY,
    docs::ENTRY,
];

/// Commands that had `--format json` in 1.0 leave standard output empty after an error.
const WITH_JSON_ERRORS: [&str; 8] = ["get", "paths", "set", "delete", "patch", "move", "rename", "sort"];

pub(crate) fn prints_errors_as_json(arguments: &[String]) -> bool {
    let words = arguments.iter().take_while(|word| *word != "--");
    let words: Vec<&str> = words.map(String::as_str).collect();
    // the last one counts
    let format = words
        .iter()
        .enumerate()
        .rev()
        .find_map(|(place, word)| match word.strip_prefix("--format")? {
            "" => words.get(place + 1).copied(),
            value => value.strip_prefix('='),
        });
    format == Some("json") && words.first().is_some_and(|name| WITH_JSON_ERRORS.contains(name))
}

pub(crate) fn find(name: &str) -> Option<&'static Entry> {
    ALL.iter().find(|entry| entry.name == name)
}

fn file_word(name: &'static str, shown: &'static str, help: &'static str) -> Arg {
    Arg::new(name)
        .value_name(shown)
        .value_hint(ValueHint::FilePath)
        .help(help)
}

fn yaml_files() -> Arg {
    file_word(
        "file",
        "FILE",
        "The file, a folder or a pattern in quotes, - is standard input",
    )
}

fn yaml_file() -> Arg {
    file_word("file", "FILE", "The file, - is standard input")
}

fn path_word() -> Arg {
    Arg::new("path")
        .value_name("PATH")
        .add(crate::command_line::completion::path_completer())
        .help("Where the value is, such as services.web.ports[0]")
}

const NO_VALUES: &str = "no-values";

fn switch(name: &'static str, help: &'static str) -> Arg {
    Arg::new(name).long(name).action(ArgAction::SetTrue).help(help)
}

/// For the log of a build server, which others can often read.
fn no_values() -> Arg {
    switch(NO_VALUES, "Show only the paths and no value")
}

fn dry_run(help: &'static str) -> Arg {
    switch("dry-run", help).short('n')
}

fn force(help: &'static str) -> Arg {
    switch("force", help).short('f')
}

fn option(name: &'static str, value: &'static str, help: &'static str) -> Arg {
    Arg::new(name)
        .long(name)
        .value_name(value)
        .allow_hyphen_values(true)
        .help(help)
}

/// What a pipe has in it.
fn language() -> Arg {
    option("language", "NAME", "What standard input is, such as toml or env")
        .add(crate::command_line::completion::language_completer())
}

fn json_format(help: &'static str) -> Arg {
    option("format", "text|json", help)
}

fn wants_json(call: &Call) -> Result<bool> {
    match call.value("format").as_deref() {
        None | Some("text") => Ok(false),
        Some("json") => Ok(true),
        Some(other) => {
            let message = format!("--format is text or json, not \"{other}\"");
            Err(call.unknown_word(message, other, &["text", "json"]))
        }
    }
}
