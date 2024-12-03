//! `ymlio rename`: give keys another name.

use super::changes::{Request, Work, change};
use super::many::is_several;
use super::{Entry, Group, dry_run, yaml_file};
use crate::command_line::{Call, completion, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::places::{Choice, Named, Wanted, refuse_files_as_paths};
use clap::{Arg, Command};
use ymlio_core::{Address, SetOptions};

pub(super) const ENTRY: Entry = Entry {
    name: "rename",
    group: Some(Group::Change),
    line: "give a key another name",
    summary: "Rename keys, every other character stays the same",
    text: "
Only the characters of the key change. Its value, its comments, its anchor and
its place in the map stay. All keys are renamed or none.

NEW-KEY is only the new name and not a path. A dot in it is part of the name. It
gets quotes if other programs would read a number or something else, and a key
in quotes keeps them. If the map has a key with this name already, ymlio stops.

A note counts the other places of the file with the old name, such as in
depends_on. They stay as they are.

'services[*].old' is the key old in every service. FILE can be a folder or a
pattern in quotes, then the key is renamed in all files that have it, or in
none.

--where and --without choose documents. If they start with the same [*] as PATH,
they choose entries, such as single services.

FILE:LINE is the key on this line, also if its map has the same key twice. With
- as FILE, the changed text is printed.",
    usage: "FILE PATH NEW-KEY [OPTIONS]\nFILE:LINE NEW-KEY [OPTIONS]",
    examples: "
  ymlio rename compose.yml services.db database --dry-run
  ymlio rename compose.yml services.web frontend
  ymlio rename compose.yml 'services[*].container-name' container_name
  ymlio rename compose.yml:3 image   # the key on line 3
  ymlio rename k8s metadata.labels.app name --where kind=Service",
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
    Choice::flags_for_changes(command)
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let words = call.values("words");
    refuse_files_as_paths(call, &word, &words)?;
    let named = Named::read(&word);
    let (wanted, name) = match (Wanted::line(&word, &named), words.as_slice()) {
        (Some(wanted), [name]) => (wanted, name),
        (None, [path, name]) => (Wanted::path(call, path)?, name),
        (None, []) => return Err(Failure::wrong_use("PATH is missing")),
        (Some(_), []) | (None, [_]) => return Err(Failure::wrong_use("NEW-KEY is missing")),
        (_, [.., last]) => {
            let message = format!("rename takes one PATH and one NEW-KEY, so \"{last}\" is one argument too many");
            return Err(Failure::wrong_use(message));
        }
    };
    if name.is_empty() {
        return Err(Failure::wrong_use("NEW-KEY is empty"));
    }
    if let Some(bare) = name.strip_prefix('"').and_then(|name| name.strip_suffix('"')) {
        let message = format!("the quotes in {name} would be a part of the new key");
        return Err(Failure::wrong_use(message).tip(call.did_you_mean(name, bare)));
    }
    if let Wanted::Path { typed, address } = &wanted {
        refuse_whole_path(call, (typed, address), name)?;
        let (entries, rest) = address.split_at_star(address.count_stars());
        if address.count_stars() > 0 && rest.is_empty() {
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
    };
    change(call, &named.file, &request)
}

/// Stops if the new name is written as the whole path, which would become one key. A line takes such a name.
fn refuse_whole_path(call: &Call, (typed, old): (&str, &Address), name: &str) -> Result<()> {
    let address: Option<Address> = name.parse().ok();
    let key = address.as_ref().and_then(|address| address.key_beside(old));
    // a key such as /users is no path for people who write dots
    let Some(key) = key.filter(|_| typed.starts_with('/') || !name.starts_with('/')) else {
        return Ok(());
    };
    let message = format!("NEW-KEY is only the new name and not a path such as {name}");
    let failure = Failure::wrong_use(message).tip(call.did_you_mean(name, key));
    let file = call.file().unwrap_or_default();
    Err(if is_several(&file) {
        failure
    } else {
        let (file, name) = (shell_word(&file), shell_word(name));
        failure.tip(format!(
            "if the dot is a part of the name: ymlio rename {file}:LINE {name}"
        ))
    })
}
