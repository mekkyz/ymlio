//! `confq sort`: put the entries of maps and lists in order.

use super::changes::{Request, Work, change};
use super::json_changes::wants_json_of_changes;
use super::{Entry, Group, dry_run, json_format, language, yaml_file};
use crate::command_line::{Call, completion};
use crate::failure::{Answer, Failure, Result};
use crate::places::{Choice, Named, Wanted, refuse_files_as_paths};
use clap::{Arg, ArgAction, Command};
use confq_core::{Path, SetOptions, SortOptions};

pub(super) const ENTRY: Entry = Entry {
    name: "sort",
    group: Some(Group::Change),
    line: "put keys or items in order",
    summary: "Sort the keys of a map or the items of a list",
    text: "
Each entry moves with its lines and its comments, and not one character in them
changes. Only the map or the list at PATH is sorted, not the ones inside of it.
'' is the whole file, and 'services[*]' is every service. FILE can be a folder or
a pattern in quotes, then all files change or none.

The order is the one of the characters, as in yamllint: capital letters come
first, and web10 comes before web2. Numbers have the order of numbers.

A list of maps needs --by, the key that decides, such as name. A list of single
values is only sorted with --values, because its order can have a meaning, as in
'command: [serve, --port, \"80\"]'. '[**].labels' leaves out lists without a flag.

Some lines stay where they are, and a note says so: a comment that stands alone,
a comment above several entries, which is their heading, the comment at the top
or at the end, and a merge key (<<). Nothing goes past them. An entry with an
anchor stays above the ones that use it. In TOML, a blank line is a border too.

--where and --without choose documents. If they start with the same [*] as PATH,
they choose entries. FILE:LINE is the map or the list that starts on this line.",
    usage: "FILE PATH... [OPTIONS]\nFILE:LINE [OPTIONS]",
    examples: "
  confq sort compose.yml services --dry-run
  confq sort compose.yml ''   # the keys of the whole file
  confq sort compose.yml 'services[*]'   # the keys of every service
  confq sort compose.yml services.web.ports --values
  confq sort k8s '[**].containers' --by name   # in all files of k8s
  confq sort Cargo.toml dependencies",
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
                .help("The maps and lists to sort"),
        )
        .arg(
            Arg::new("by")
                .long("by")
                .value_name("KEY")
                .help("Sort a list of maps by this key, such as name\nor metadata.name"),
        )
        .arg(
            Arg::new("values")
                .long("values")
                .action(ArgAction::SetTrue)
                .help("Also sort a list of single values"),
        )
        .arg(dry_run("Show the changed lines, write nothing"));
    Choice::flags_for_changes(command.arg(json_format("How to show what changed")).arg(language()))
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let words = call.values("words");
    refuse_files_as_paths(call, &word, &words)?;
    call.only_one("by", "values")?;
    let by = call.value("by");
    let options = SortOptions {
        by: by.as_deref().map(read_key).transpose()?,
        values: call.has("values"),
    };
    let named = Named::read(&word);
    let mut wanted: Vec<Wanted> = Wanted::line(&word, &named).into_iter().collect();
    for path in &words {
        wanted.push(Wanted::path(call, path)?);
    }
    if wanted.is_empty() {
        return Err(Failure::wrong_use("PATH is missing").tip("'' sorts the keys of the whole file"));
    }
    let work = |wanted| Work::Sort {
        wanted,
        options: options.clone(),
    };
    let request = Request {
        steps: wanted.into_iter().map(work).collect(),
        choice: Choice::of_changes(call)?,
        options: SetOptions::default(),
        is_trial: call.has("dry-run"),
        has_json: wants_json_of_changes(call, &named.file)?,
        is_secret: false,
    };
    change(call, &named.file, &request)
}

fn read_key(typed: &str) -> Result<Path> {
    let path: Path = typed.parse().map_err(Failure::from)?;
    if path.is_empty() || path.steps().iter().any(|step| step.as_key().is_none()) {
        let message = format!("--by needs a key of the items such as name, not \"{typed}\"");
        return Err(Failure::wrong_use(message));
    }
    Ok(path)
}
