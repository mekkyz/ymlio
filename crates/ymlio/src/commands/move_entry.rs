//! `ymlio move`: move an entry to another map.

use super::changes::{Request, Work, change};
use super::json_changes::wants_json_of_changes;
use super::many::is_several;
use super::{Entry, Group, dry_run, json_format, yaml_file};
use crate::command_line::{Call, completion};
use crate::failure::{Answer, Failure, Result};
use crate::places::{Choice, Named, Wanted, refuse_files_as_paths};
use clap::{Arg, Command};
use ymlio_core::SetOptions;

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

A comment at the top, a heading above several entries and a comment below the
last entry stay where they are, and a note says so. An alias has to stay below
its anchor, otherwise ymlio stops and names both lines. If another map takes in
the old or the new one with an alias or a merge key (<<), a note says what it
loses or gets.

In a file with several documents, --document, --where and --without choose the
ones that change. The entry stays in its document.",
    usage: "FILE PATH NEW-PATH [OPTIONS]",
    examples: "
  ymlio move compose.yml services.web.environment services.db.environment -n
  ymlio move compose.yml services.db.privileged services.web.privileged
  ymlio move compose.yml services.web.environment x-shared   # out of services
  ymlio move k8s.yml metadata.name metadata.labels.name --where kind=Service",
    define,
    run,
};

fn define(command: Command) -> Command {
    let command = command
        .arg(yaml_file())
        .arg(
            Arg::new("words")
                .value_name("PATH NEW-PATH")
                .num_args(0..)
                .add(completion::path_completer())
                .help("The entry to move, and its new place"),
        )
        .arg(dry_run("Show the changed lines, write nothing"));
    Choice::flags_for_changes(command.arg(json_format("How to show what changed")))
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
    if is_several(&word) {
        return Err(Failure::wrong_use("move changes one file, not a folder or a pattern"));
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
    for (typed, address) in [path, to].into_iter().zip(&addresses) {
        if address.count_stars() > 0 {
            let message = format!("move takes one entry, and {typed} can be several");
            return Err(Failure::wrong_use(message).tip("name one of them"));
        }
    }
    let [_, new] = addresses;
    let request = Request {
        steps: vec![Work::Move { wanted, to: new }],
        choice: Choice::of_changes(call)?,
        options: SetOptions::default(),
        is_trial: call.has("dry-run"),
        has_json: wants_json_of_changes(call, &named.file)?,
    };
    change(call, &named.file, &request)
}
