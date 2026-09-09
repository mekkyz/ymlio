//! `confq move`: move an entry to another map.

use super::changes::{Request, Work, change};
use super::json_changes::wants_json_of_changes;
use super::{Entry, Group, dry_run, json_format, language, yaml_file};
use crate::command_line::{Call, completion};
use crate::failure::{Answer, Failure, Result};
use crate::places::{Choice, Named, Wanted, refuse_files_as_paths};
use clap::{Arg, Command};
use confq_core::{Address, SetOptions};

pub(super) const ENTRY: Entry = Entry {
    name: "move",
    group: Some(Group::Change),
    line: "move an entry to another map",
    summary: "Move an entry to another map of the same file",
    text: "
The entry goes with its lines and its comments, and becomes the last one of the
other map. Only its indentation changes, and its key if NEW-PATH ends with
another name.

PATH and NEW-PATH are both complete. The map around NEW-PATH has to be there, and
nothing may be at NEW-PATH yet. If both paths have the same map around them, only
the key changes, as with rename. Items of a list cannot be moved.

'services[*].old' is the entry old in every service, and a [*] in NEW-PATH is the
same service: 'services[*].deploy.old'. FILE can be a folder or a pattern in
quotes. Then the entries move in all files, or in none, and a list shows them.

A comment at the top, a heading above several entries and a comment below the
last entry stay where they are, and a note says so. An alias has to stay below
its anchor, otherwise confq stops and names both lines. If another map takes in
the old or the new one with an alias or a merge key (<<), a note says what it
loses or gets.

In a file with several documents, --document, --where and --without choose the
ones that change. The entry stays in its document.",
    usage: "FILE PATH NEW-PATH [OPTIONS]",
    examples: "
  confq move compose.yml services.web.environment services.db.environment -n
  confq move compose.yml services.db.privileged services.web.privileged
  confq move compose.yml services.web.environment x-shared   # out of services
  confq move k8s.yml metadata.name metadata.labels.name --where kind=Service",
    define,
    run,
};

fn define(command: Command) -> Command {
    let command = command
        .arg(yaml_file().help("The YAML file, a folder or a pattern in quotes,\n- is standard input"))
        .arg(
            Arg::new("words")
                .value_name("PATH NEW-PATH")
                .num_args(0..)
                .add(completion::path_completer())
                .help("The entry to move, and its new place"),
        )
        .arg(dry_run("Show the changed lines, write nothing"));
    Choice::flags_for_changes(command.arg(json_format("How to show what changed")).arg(language()))
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let words = call.values("words");
    let named = Named::read(&word);
    if named.line.is_some() {
        return Err(Failure::wrong_use(format!(
            "move needs two paths and no line, so not {word}"
        )));
    }
    if words.len() != 2 {
        refuse_files_as_paths(call, &word, &words)?;
    }
    let [path, to] = words.as_slice() else {
        return Err(Failure::wrong_use(match words.as_slice() {
            [] => "PATH is missing".to_string(),
            [_] => "NEW-PATH is missing".to_string(),
            [_, _, more, ..] => format!("move takes one PATH and one NEW-PATH, so \"{more}\" is one argument too many"),
            [_, _] => String::new(),
        }));
    };
    let (wanted, new) = (Wanted::path(call, path)?, Wanted::path(call, to)?);
    let addresses = [&wanted, &new].map(|wanted| wanted.address().cloned().unwrap_or_default());
    let has_any_depth = |address: &Address| address.to_string().contains("[**]");
    if addresses.iter().any(has_any_depth) {
        let message = "move takes no [**], because the new place of each entry would not be clear";
        return Err(Failure::wrong_use(message).tip("[*] is every entry of a map or a list"));
    }
    let [old, new] = addresses;
    if old.count_stars() != new.count_stars() {
        let message = "PATH and NEW-PATH need the same number of [*], so that each entry has a place of its own";
        return Err(Failure::wrong_use(message).tip("such as 'services[*].image' 'services[*].build.image'"));
    }
    let request = Request {
        steps: vec![Work::Move { wanted, to: new }],
        choice: Choice::of_changes(call)?,
        options: SetOptions::default(),
        is_trial: call.has("dry-run"),
        has_json: wants_json_of_changes(call, &named.file)?,
        is_secret: false,
    };
    change(call, &named.file, &request)
}
