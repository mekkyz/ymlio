//! `ymlio split`: one file for each key or document.

use super::parts::PartOptions;
use super::{Entry, Group, dry_run, force, json_format, option, switch, wants_json, yaml_file};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::files::{Action, Options, Outcome, Planned, Written};
use crate::input::{STANDARD_INPUT, Source, is_same_file, joined, settle, without_old_header};
use crate::output::{plural, print_bytes, print_text, say, say_notes};
use crate::places::Named;
use crate::writing::{past, private_mode, write_all};
use clap::{Arg, ArgAction, Command, ValueHint};
use std::path::Path;
use ymlio_core::text::visible;
use ymlio_core::{File, Plan, combine_documents, json};

pub(super) const ENTRY: Entry = Entry {
    name: "split",
    group: Some(Group::TakeApart),
    line: "one file for each key or document",
    summary: "Take a YAML file apart into one file for each key or document",
    text: "
Every value and every comment ends up in one of the new files.

One document gives one file for each key. The key is the name of the file, with
.yml if it does not end like this. A key with / at its end is a folder with the
keys below it as files. Several documents (---) give one file for each of them,
and Kubernetes objects are called kind-name.yml.

  key: {__RAW: text}     writes the text as it is
  key: {__IMPORT: name}  copies this file, which has to be below the folder
                         of FILE

Files with other content are only overwritten with --force. Everything is
checked before the first file is written. With one name behind --only, the part
is also printed.

'ymlio combine DIR --into FILE' puts changed parts back, and
'ymlio check FILE DIR' tells whether both still fit.",
    usage: "FILE [OPTIONS]",
    examples: "
  ymlio split all.yml                            one file for each key
  ymlio split all.yml -o parts --dry-run         show what would be written
  ymlio split all.yml --only app.yml notes.txt   only these two
  ymlio split compose.yml --at services -o services
  ymlio split k8s.yml -o k8s --name '{namespace}/{kind}-{name}.yml'
  kubectl get deployments -o yaml | ymlio split - --at items --name '{name}.yml'",
    define,
    run,
};

fn define(command: Command) -> Command {
    let command = command
        .arg(yaml_file())
        .arg(Arg::new("names").num_args(0..).hide(true))
        .arg(
            option("output", "DIR", "The folder for the new files, by itself this one")
                .short('o')
                .value_hint(ValueHint::DirPath),
        )
        .arg(option("only", "NAME...", "Take only the parts with these names").action(ArgAction::Append));
    PartOptions::flags(command)
        .arg(dry_run("Show what would be written, write nothing"))
        .arg(force("Overwrite files that have other content"))
        .arg(switch("stdout", "Print the parts, write nothing"))
        .arg(json_format("How --dry-run shows its answer"))
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let mut only = call.values("only");
    let more_names = call.values("names");
    if let (Some(name), true) = (more_names.first(), only.is_empty()) {
        let message = "only one file can be split at a time, and names of parts go behind --only";
        let tip = format!("--only {name} writes only this part, --at {name} takes apart what is below it");
        return Err(Failure::wrong_use(message).tip(tip));
    }
    only.extend(more_names);
    for other in ["output", "dry-run", "force"] {
        call.only_one("stdout", other)?;
    }
    let is_trial = call.has("dry-run");
    let has_json = wants_json(call)?;
    if call.is_given("format") && !is_trial {
        return Err(Failure::wrong_use("--format needs --dry-run"));
    }
    let named = Named::read(&word);
    let options = PartOptions::of(call, &word, &named)?;
    if !is_trial && !call.has("stdout") {
        settle(&named.file)?;
    }
    let mut source = Source::read(call, &named.file)?;
    source.text = without_old_header(&source.text).to_string();
    let tree = source.tree()?;
    let plan = options.plan(call, &source, &tree, &only)?;
    if plan.files().is_empty() && plan.folders().is_empty() {
        let message = "there is nothing to split, the map or the list is empty";
        return Err(Failure::new(message).in_file(source.shown_name()));
    }
    if call.has("stdout") {
        say_notes(source.shown_name(), plan.notes());
        return print_parts(&plan);
    }
    let folder = call.value("output").unwrap_or_else(|| ".".into());
    let is_input = |name: &str| source.name != STANDARD_INPUT && is_same_file(&source.name, joined(&folder, name));
    if let Some(file) = plan.files().iter().find(|file| is_input(&file.name)) {
        let message = format!("the part {} would replace the file that is split", file.name);
        return Err(Failure::new(message).tip("choose another folder with -o"));
    }
    let outcome = write_all(
        Path::new(&folder),
        planned(&plan),
        &Options {
            force: call.has("force"),
            dry_run: is_trial,
            new_mode: private_mode([source.name.as_str()]),
            ..Options::default()
        },
    )?;
    say_notes(source.shown_name(), plan.notes());
    if is_trial {
        print_trial(&plan, &outcome, &folder, has_json)?;
        return Ok(Answer::Fine);
    }
    say_results(&outcome, &folder);
    if only.is_empty() && source.name != STANDARD_INPUT {
        let place = options.place(call, &source, &tree)?;
        say(format!(
            "the way back: {}",
            options.way_back(&source.name, &folder, place.as_ref())
        ));
    }
    if let (1, [file]) = (only.len(), plan.files()) {
        print_text(&file.part.text)?;
    }
    Ok(Answer::Fine)
}

fn planned(plan: &Plan) -> Vec<Planned> {
    let files = plan
        .files()
        .iter()
        .map(|file| Planned::file(&file.name, file.part.text.as_str()));
    files.chain(plan.folders().iter().map(Planned::folder)).collect()
}

/// A part with its folder, and with a `/` at the end if it is a folder.
fn place(folder: &str, written: &Written) -> String {
    let end = if written.name.ends_with('/') { "/" } else { "" };
    joined(folder, written.name.trim_end_matches('/')) + end
}

fn print_trial(plan: &Plan, outcome: &Outcome, folder: &str, has_json: bool) -> Result<()> {
    let word = |action| match action {
        Action::Create => "create",
        Action::Overwrite => "overwrite",
        Action::Remove => "remove",
        Action::Unchanged => "unchanged",
    };
    if !has_json {
        let lines = outcome
            .files
            .iter()
            .map(|file| format!("{:<10} {}\n", word(file.action), place(folder, file)));
        return print_bytes(visible(&lines.collect::<String>()).as_bytes());
    }
    let origin = |name: &str| {
        plan.files()
            .iter()
            .find(|file| file.name == name)
            .map(|file| &file.part)
    };
    let object = |file: &Written| {
        let part = origin(&file.name);
        let path = part.map(|part| {
            let (document, line) = (part.document + 1, part.place.line);
            format!(
                ",\n      \"document\": {document},\n      \"path\": {},\n      \"line\": {line}",
                json::string(&part.path.to_string())
            )
        });
        format!(
            "    {{\n      \"file\": {},\n      \"action\": \"{}\"{}\n    }}",
            json::string(&place(folder, file)),
            word(file.action),
            path.unwrap_or_default()
        )
    };
    let objects: Vec<_> = outcome.files.iter().map(object).collect();
    print_bytes(format!("{{\n  \"files\": [\n{}\n  ]\n}}\n", objects.join(",\n")).as_bytes())
}

fn say_results(outcome: &Outcome, folder: &str) {
    let (unchanged, written): (Vec<_>, Vec<_>) =
        outcome.files.iter().partition(|file| file.action == Action::Unchanged);
    for file in &written {
        say(format!("{} {}", past(file.action), place(folder, file)));
    }
    if written.is_empty() {
        say(format!(
            "nothing to do, the parts are there already ({})",
            plural(unchanged.len(), "file")
        ));
    } else if !unchanged.is_empty() {
        say(format!("{} stayed as before", plural(unchanged.len(), "file")));
    }
}

/// Prints one part as it is, and several as one stream with their names as comments.
fn print_parts(plan: &Plan) -> Result<Answer> {
    if let [file] = plan.files() {
        print_text(&file.part.text)?;
        return Ok(Answer::Fine);
    }
    if let Some(file) = plan.files().iter().find(|file| file.mark.is_some()) {
        let message = format!(
            "{} is not YAML and cannot be printed together with other parts",
            file.name
        );
        return Err(Failure::new(message).tip("print it alone with --only"));
    }
    let with_name = |file: &ymlio_core::PlannedFile| {
        let text = file.part.text.trim_start_matches('\u{FEFF}');
        File::yaml(&file.name, format!("# {}\n{text}", file.name))
    };
    let parts: Vec<File> = plan.files().iter().map(with_name).collect();
    print_text(&combine_documents(&parts)?.text)?;
    Ok(Answer::Fine)
}
