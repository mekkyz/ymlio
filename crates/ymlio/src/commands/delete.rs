//! `ymlio delete`: remove entries.

use super::changes::{Request, Work, change_file};
use super::{Entry, Group, dry_run, many, yaml_file};
use crate::command_line::{Call, completion};
use crate::failure::{Answer, Failure, Result};
use crate::places::{Choice, Named, Wanted, refuse_files_as_paths};
use clap::{Arg, Command};
use ymlio_core::SetOptions;

pub(super) const ENTRY: Entry = Entry {
    name: "delete",
    group: Some(Group::Change),
    line: "remove entries",
    summary: "Remove keys or items, every other line stays the same",
    text: "
All entries are removed or none. Comments directly above, beside and below an
entry go with it, comments behind a blank line stay. If nothing is left in a map
or a list, it becomes {} or [].

All paths are the ones of the file as it is now, so 'a[0]' 'a[1]' are the first
two items. FILE can be a folder or a pattern in quotes, then the entries are
removed in all files that have them, or in none. --where chooses documents.

With - as FILE, the changed text is printed. FILE:LINE is the value in this line.",
    usage: "FILE PATH... [OPTIONS]\nFILE:LINE [OPTIONS]",
    examples: "
  ymlio delete compose.yml services.db
  ymlio delete compose.yml 'services.web.ports[0]' services.web.environment --dry-run
  ymlio delete 'k8s/*.yml' spec.replicas --where kind=Deployment
  kubectl get service web -o yaml | ymlio delete - status metadata.uid",
    define,
    run,
};

fn define(command: Command) -> Command {
    let command = command
        .arg(yaml_file().help("The YAML file, a folder or a pattern in quotes,\n- is standard input"))
        .arg(
            Arg::new("words")
                .value_name("PATH")
                .num_args(0..)
                .add(completion::path_completer())
                .help("The entries to remove"),
        )
        .arg(dry_run("Show the changed lines, write nothing"));
    Choice::flags_for_changes(command)
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let words = call.values("words");
    refuse_files_as_paths(call, &word, &words)?;
    let named = Named::read(&word);
    let mut steps = Vec::new();
    if let Some((line, column)) = named.line {
        let typed = word.clone();
        steps.push(Work::Delete {
            wanted: Wanted::Line { typed, line, column },
        });
    }
    for path in &words {
        steps.push(Work::Delete {
            wanted: Wanted::path(call, path)?,
        });
    }
    if steps.is_empty() {
        return Err(Failure::wrong_use("PATH is missing"));
    }
    let request = Request {
        steps,
        choice: Choice::of_changes(call)?,
        options: SetOptions::default(),
        is_trial: call.has("dry-run"),
    };
    if many::is_several(&named.file) {
        return many::change_files(call, &named.file, &request);
    }
    change_file(call, &named.file, &request)
}
