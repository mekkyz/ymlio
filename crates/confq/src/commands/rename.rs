//! `confq rename`: give keys another name.

use super::changes::{Request, Work, change};
use super::json_changes::wants_json_of_changes;
use super::many::is_several;
use super::{Entry, Group, dry_run, json_format, language, yaml_file};
use crate::command_line::{Call, completion, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::language::is_toml_name;
use crate::places::{Choice, Named, Wanted, refuse_files_as_paths};
use clap::{Arg, Command};
use confq_core::program::PROGRAM;
use confq_core::suggest::from_other_tools;
use confq_core::{Address, SetOptions};

pub(super) const ENTRY: Entry = Entry {
    name: "rename",
    group: Some(Group::Change),
    line: "give a key another name",
    summary: "Rename keys, every other character stays the same",
    text: "
Only the characters of the key change. Its value, its comments, its anchor and
its place in the map stay. All keys are renamed or none. In a .toml file, a table
changes its name in all its headers, such as [old], [old.part] and [[old]]. In a
.env or .ini file, a note names the values that use the old name, such as ${OLD}.

NEW-KEY is only the new name and not a path. A dot in it is part of the name. It
gets quotes if other programs would read a number or something else, and a key
in quotes keeps them. If the map has a key with this name already, confq stops.

A note names the other places of the file with the old name, such as in
depends_on. They stay as they are.

'services[*].old' is the key old in every service. FILE can be a folder or a
pattern in quotes, then the key is renamed in all files that have it, or in
none.

--where and --without choose documents. If they start with the same [*] as PATH,
they choose entries, such as single services.

FILE:LINE is the key on this line, also if its map has the same key twice. If the
line has several keys, FILE:LINE:COLUMN is one of them. With - as FILE, the
changed text is printed.",
    usage: "FILE PATH NEW-KEY [OPTIONS]\nFILE:LINE[:COLUMN] NEW-KEY [OPTIONS]",
    examples: "
  confq rename compose.yml services.db database --dry-run
  confq rename compose.yml services.web frontend
  confq rename compose.yml 'services[*].container-name' container_name
  confq rename compose.yml:3 image   # the key on line 3
  confq rename k8s metadata.labels.app name --where kind=Service",
    define,
    run,
};

fn define(command: Command) -> Command {
    let command = command
        .arg(yaml_file().help("The YAML file, a folder or a pattern in quotes,\n- is standard input"))
        .arg(
            Arg::new("words")
                .value_name("PATH NEW-KEY")
                .num_args(0..)
                .add(completion::path_completer())
                .help("The key to rename, and its new name"),
        )
        .arg(dry_run("Show the changed lines, write nothing"));
    Choice::flags_for_changes(command.arg(json_format("How to show what changed")).arg(language()))
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let words = call.values("words");
    let named = Named::read(&word);
    let line = Wanted::key_on_line(&word, &named);
    // the last word can be the name of a file that is a key, as in a ConfigMap
    let is_complete = words.len() == if line.is_some() { 1 } else { 2 };
    let paths = words.split_last().map_or(&[][..], |(_, before)| before);
    refuse_files_as_paths(call, &word, if is_complete { paths } else { &words })?;
    let (wanted, name) = match (line, words.as_slice()) {
        (Some(line), [name]) => (line, name),
        (None, [path, name]) => {
            refuse_whole_path(call, path, name)?;
            (Wanted::path(call, path)?, name)
        }
        (None, []) => return Err(Failure::wrong_use("PATH is missing")),
        (Some(_), []) | (None, [_]) => return Err(Failure::wrong_use("NEW-KEY is missing")),
        (Some(_), [path, ..]) => {
            let message = format!("{word} already names a key, so \"{path}\" is one argument too many");
            return Err(Failure::wrong_use(message));
        }
        (None, [.., last]) => {
            let message = format!("rename takes one PATH and one NEW-KEY, so \"{last}\" is one argument too many");
            return Err(Failure::wrong_use(message));
        }
    };
    let quotes: &[char] = if is_toml_name(&named.file) {
        &['"', '\'']
    } else {
        &['"']
    };
    let bare = quotes
        .iter()
        .find_map(|quote| name.strip_prefix(*quote)?.strip_suffix(*quote));
    if bare.unwrap_or(name).is_empty() {
        return Err(Failure::wrong_use("NEW-KEY is empty"));
    }
    if let Some(bare) = bare {
        let is_same = |path: &String| path == bare || path.ends_with(&format!(".{bare}"));
        if words.len() == 2 && words.first().is_some_and(is_same) {
            return Err(Failure::wrong_use("rename does not change the quotes around a key"));
        }
        let message = format!("the quotes in {name} would be a part of the new key");
        let command = call.corrected_from_the_end(&[(name, bare)]);
        return Err(Failure::wrong_use(message).tip(format!("did you mean {command}")));
    }
    if let Some(address) = wanted.address().filter(|address| address.count_stars() > 0) {
        let (entries, rest) = address.split_at_star(address.count_stars());
        if rest.is_empty() {
            let message = format!("all entries at {entries} would get the same name");
            return Err(Failure::wrong_use(message).tip("name one of them, or a key in each of them"));
        }
    }
    let request = Request {
        steps: vec![Work::Rename {
            wanted,
            name: name.clone(),
        }],
        choice: Choice::of_changes(call)?,
        options: SetOptions::default(),
        is_trial: call.has("dry-run"),
        has_json: wants_json_of_changes(call, &named.file)?,
        is_secret: false,
    };
    change(call, &named.file, &request)
}

/// Stops if the new name is written as the whole path, which would become one key. A line takes such a name.
fn refuse_whole_path(call: &Call, typed: &str, name: &str) -> Result<()> {
    let read = |text: &str| text.parse().ok().or_else(|| from_other_tools(text));
    let addresses: Option<(Address, Address)> = read(typed).zip(read(name));
    // a key such as /users is no path for people who write dots
    let is_alike = typed.starts_with('/') || !name.starts_with('/');
    let Some((old, new)) = addresses.filter(|_| is_alike) else {
        return Ok(());
    };
    let Some(key) = new.key_beside(&old) else {
        return refuse_other_map(call, (typed, &old), (name, &new));
    };
    let path = if typed.parse::<Address>().is_ok() {
        typed.to_string()
    } else {
        old.to_string()
    };
    let message = format!("NEW-KEY is only the new name and not a path such as {name}");
    let command = call.corrected_from_the_end(&[(name, key), (typed, &path)]);
    let failure = Failure::wrong_use(message).tip(format!("did you mean {command}"));
    let file = call.file().unwrap_or_default();
    Err(if is_several(&file) {
        failure
    } else {
        let (file, name) = (shell_word(&file), shell_word(name));
        failure.tip(format!(
            "if the dot is a part of the name: {PROGRAM} rename {file}:LINE {name}"
        ))
    })
}

/// A path of another map would become one key too.
fn refuse_other_map(call: &Call, (typed, old): (&str, &Address), (name, new): (&str, &Address)) -> Result<()> {
    let first = |address: &Address| address.to_string().split(['.', '[']).next().map(str::to_string);
    let is_path = |address: &Address| address.to_string().contains(['.', '[']);
    let file = call.file().unwrap_or_default();
    if !is_path(old) || !is_path(new) || first(old) != first(new) || is_several(&file) {
        return Ok(());
    }
    let [file, typed, shown] = [&file, typed, name].map(shell_word);
    let message = format!("NEW-KEY is only the new name and not a path such as {name}");
    Err(Failure::wrong_use(message)
        .tip(format!(
            "{PROGRAM} move {file} {typed} {shown} puts it into the other map"
        ))
        .tip(format!(
            "if the dot is a part of the name: {PROGRAM} rename {file}:LINE {shown}"
        )))
}
