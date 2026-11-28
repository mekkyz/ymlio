//! `confq delete`: remove entries.

use super::changes::{After, ChangedValue, Request, Work, change, finish};
use super::json_changes::{Report, wants_json_of_changes};
use super::many::is_several;
use super::one_file::FileChange;
use super::{Entry, Group, dry_run, json_format, language, switch, yaml_file};
use crate::command_line::{Call, completion, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::input::{Source, settle};
use crate::places::{Choice, Named, Wanted, document_name, kind_and_name, refuse_files_as_paths};
use clap::{Arg, ArgAction, Command};
use confq_core::program::PROGRAM;
use confq_core::{Editor, Note, Problem, SetOptions, Settings};

pub(super) const ENTRY: Entry = Entry {
    name: "delete",
    group: Some(Group::Change),
    line: "remove entries",
    summary: "Remove keys or items, every other line stays the same",
    text: "
All entries are removed or none. If nothing is left in a map or a list, it
becomes {} or []. A .toml file is read and written as TOML, .env and .ini work too.

Comments above, beside and directly below an entry go with it, and a note names
the ones below. If the next entry follows them without a blank line, the ones in
its column belong to it and stay. Comments after a blank line stay, but a
blank line at the end of a text behind |+ or >+ is a part of the text.

A merge key (<<) can bring the same key from another map, then a note says so.

All paths refer to the file as it is now, so 'a[0]' 'a[1]' are the first two
items, and 'a[*]' is every item. FILE can be a folder or a pattern in quotes,
then the entries are removed in all files that have them, or in none.

--where and --without choose documents. If they start with the same [*] as PATH,
they choose entries: with the path 'services[*].ports', --without
'services[*].restart' is about the services that have no restart.

--whole removes the document of --document with its comments. FILE:LINE is the
value on this line, also one of two equal keys. - as FILE prints the text.",
    usage: "FILE PATH... [OPTIONS]\nFILE:LINE [OPTIONS]\nFILE --document NUMBER|NAME --whole [OPTIONS]",
    examples: "
  confq delete compose.yml services.db --dry-run
  confq delete compose.yml services.db
  confq delete compose.yml 'services.web.ports[0]' services.web.environment
  confq delete compose.yml 'services[*].privileged'   # in every service
  confq delete k8s.yml --document Service/web --whole   # the whole object
  confq delete k8s spec.replicas --where kind=Deployment   # all files in k8s
  kubectl get service web -o yaml | confq delete - status metadata.uid",
    define,
    run,
};

fn define(command: Command) -> Command {
    let command = command
        .arg(yaml_file().help("The file, a folder, a pattern in quotes, or -"))
        .arg(
            Arg::new("words")
                .value_name("PATH")
                .num_args(0..)
                .add(completion::path_completer())
                .help("The entries to remove"),
        )
        .arg(switch("whole", "Remove the whole document of --document"))
        .arg(dry_run("Show the changed lines, write nothing"));
    let command = Choice::flags_for_changes(command.arg(json_format("How to show what changed")).arg(language()));
    command.mut_args(|flag| match flag.get_id().as_str() {
        "document" => flag.action(ArgAction::Append),
        _ => flag,
    })
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let words = call.values("words");
    refuse_files_as_paths(call, &word, &words)?;
    let named = Named::read(&word);
    let mut wanted: Vec<Wanted> = Wanted::line(&word, &named).into_iter().collect();
    for path in &words {
        wanted.push(Wanted::path(call, path)?);
    }
    if call.has("whole") {
        if !wanted.is_empty() {
            return Err(Failure::wrong_use("--whole removes a document, so it takes no path"));
        }
        if !call.is_given("document") {
            let failure = Failure::wrong_use("--whole needs --document, so that it is clear which one goes");
            return Err(failure.tip("such as --document 2 or --document Service/web"));
        }
        return delete_document(call, &named.file);
    }
    if wanted.is_empty() {
        // the path can be a variable of a script that is empty by mistake
        let tip = call
            .is_given("document")
            .then_some("--whole removes the whole document");
        return Err(Failure::wrong_use("PATH is missing").tip(tip.unwrap_or_default()));
    }
    let request = Request {
        steps: wanted.into_iter().map(|wanted| Work::Delete { wanted }).collect(),
        choice: Choice::of_changes(call)?,
        options: SetOptions::default(),
        is_trial: call.has("dry-run"),
        has_json: wants_json_of_changes(call, &named.file)?,
        is_secret: false,
    };
    change(call, &named.file, &request)
}

/// Deletes one of several documents with the comments in it.
fn delete_document(call: &Call, name: &str) -> Result<Answer> {
    let (is_trial, has_json) = (call.has("dry-run"), wants_json_of_changes(call, name)?);
    if call.values("document").len() > 1 {
        // the numbers of the others can change with each one that goes
        let message = "--document is there more than once, delete one document at a time";
        return Err(Failure::wrong_use(message));
    }
    if is_several(name) {
        let document = call.value("document").unwrap_or_default();
        let tip = kind_and_name(&document).map(|[kind, object]| {
            let (name, kind, object) = (shell_word(name), shell_word(&kind), shell_word(&object));
            format!("{PROGRAM} paths {name} --where {kind} --where {object} names the file")
        });
        return Err(Failure::wrong_use("--document is for one file").tip(tip.unwrap_or_default()));
    }
    if !is_trial {
        settle(name)?;
    }
    let (source, after) = Source::work_on(call, name, |source| without_document(call, source, is_trial, has_json))?;
    finish(call, &source, after, is_trial)
}

fn without_document(call: &Call, source: &Source, is_trial: bool, has_json: bool) -> Result<After> {
    let tree = source.any_tree()?;
    if tree.is_toml() || tree.is_hcl() || tree.is_settings() {
        let other = if tree.is_hcl() { "an HCL file" } else { "a TOML file" };
        let language = tree.settings().map_or(other, Settings::language);
        let message = format!("{language} has only one document, and that is the whole file");
        return Err(Failure::new(message).in_file(source.shown_name()));
    }
    let (number, path) = Choice::of_changes(call)?.one(call, source, &tree, &Wanted::path(call, "")?)?;
    let name = document_name(&tree.document_title(number), number);
    let title = if name == (number + 1).to_string() {
        String::new()
    } else {
        format!(", {name},")
    };
    let old = tree.get(number, &path).map(|shown| shown.text).unwrap_or_default();
    let in_file = |problem: Problem| Failure::from(problem).in_file(source.shown_name());
    let mut editor = Editor::new(&tree).map_err(in_file)?;
    editor.delete_document(number).map_err(in_file)?;
    let mut after = After::new(source, &tree, editor.finish().map_err(in_file)?)?;
    let message = format!("document {}{title} is deleted", number + 1);
    after.notes.insert(0, Note::new(message));
    if !has_json {
        return Ok(after);
    }
    let mut change = FileChange {
        place: source.shown_name().to_string(),
        before: source.text.clone(),
        yaml_end: source.yaml_end,
        after,
        hides_values: false,
        values: vec![ChangedValue {
            document: number,
            line: String::new(),
            line_after: None,
            place: path.clone(),
            path,
            old: Some(old),
            new: None,
            name: None,
            to: None,
        }],
    };
    let mut report = Report::default();
    report.add(&change, is_trial);
    change.after.report = Some(report);
    Ok(change.after)
}
