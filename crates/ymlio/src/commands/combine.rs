//! `ymlio combine`: files together in one file.

use super::parts::{PartOptions, open_folder};
use super::{Entry, Group, dry_run, force, option, put_back, switch};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::files::{Options, read_content};
use crate::input::{
    STANDARD_INPUT, broken_one, decode, explain, is_same_file, note_stopped, settle, without_old_header,
};
use crate::output::{print_text, say, say_note, say_notes};
use crate::preview::Changes;
use crate::search::{FoundFile, find_files};
use crate::writing::{private_mode, say_saved, write_named};
use clap::{Arg, Command, ValueHint};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use ymlio_core::{
    Changed, File, Kind, NodeId, Path as YamlPath, Problem, Step, Tree, combine_documents, extend, is_yaml_name,
    short_key,
};

pub(super) const ENTRY: Entry = Entry {
    name: "combine",
    group: Some(Group::TakeApart),
    line: "the parts back into one file",
    summary: "Put files together into one YAML file",
    text: "
The new file has one key for each file, and the key is its name. Comments stay.

Files that do not end with .yml or .yaml are kept as a text below __RAW, and
'ymlio split' gives them back byte for byte. A folder stands for all files in
it, sorted by name, and its own name is not part of the keys. Patterns such as
'conf/*.yml' work too, also in quotes.

--into puts the parts of 'ymlio split' back into the file they come from, with
the same --at, --by and --name. The order, the keys and every line that is the
same in a part stay as they are. New files in DIR are added at the end. What is
in DIR counts, also if FILE was changed since the split. Every replaced part is
named, and --dry-run shows the lines.

Without -o, --stdout and --into the last of three or more names is the file to
write. An older result of ymlio is overwritten, any other file only with --force.
--dry-run shows the changed lines, also with -o.",
    usage: "DIR --into FILE [OPTIONS]\nFILE... -o OUTPUT [OPTIONS]",
    examples: "
  ymlio combine parts --into all.yml               the way back after a split
  ymlio combine services --into compose.yml --at services --dry-run
  ymlio combine app.yml database.yml notes.txt -o all.yml
  ymlio combine app.yml database.yml all.yml       the last name is the output
  ymlio combine conf -o all.yml                    everything in the folder conf
  ymlio combine conf -o all.yml --short-keys       the keys are app and database
  ymlio combine new.yml -o all.yml --extend        add one more file at the end
  ymlio combine k8s --documents -o stream.yml      one stream with --- in it
  ymlio combine k8s --documents --stdout | kubectl apply -f -",
    define,
    run,
};

/// The flags that mean nothing without `--into`.
const ONLY_INTO: &[&str] = &["delete", "at", "by", "name", "allow-outside"];
const NEVER_INTO: &[&str] = &["output", "stdout", "extend", "documents", "short-keys", "force"];

fn define(command: Command) -> Command {
    let command = command
        .arg(
            Arg::new("files")
                .value_name("FILE")
                .num_args(0..)
                .value_hint(ValueHint::AnyPath)
                .help("Files, folders or patterns"),
        )
        .arg(option("into", "FILE", "Put the parts in DIR back into this file").value_hint(ValueHint::FilePath))
        .arg(
            option("output", "FILE", "The file to write, - is standard output")
                .short('o')
                .value_hint(ValueHint::FilePath),
        )
        .arg(switch("stdout", "Print the result, write nothing"))
        .arg(switch("extend", "Add the files at the end of the output").short('e'))
        .arg(switch(
            "documents",
            "Write a stream with --- between the files,\nwithout their names",
        ))
        .arg(switch("short-keys", "Leave .yml out of the keys"))
        .arg(force("Overwrite the file, also if it is not from ymlio"))
        .arg(switch("delete", "With --into: remove the entries whose file is gone"))
        .arg(dry_run("Show the changed lines, write nothing"));
    PartOptions::flags(command)
}

/// Where the result goes.
struct Target {
    inputs: Vec<String>,
    output: String,
    /// The person wrote no flag, so the last name was taken.
    is_last_name: bool,
}

fn run(call: &Call) -> Result<Answer> {
    let words = call.values("files");
    if words.is_empty() {
        return Err(Failure::wrong_use("FILE is missing"));
    }
    if call.is_given("into") {
        for other in NEVER_INTO {
            call.only_one("into", other)?;
        }
        return put_back::run(call, &words);
    }
    if let Some(flag) = ONLY_INTO.iter().find(|flag| call.is_given(flag)) {
        return Err(Failure::wrong_use(format!("--{flag} needs --into")));
    }
    let target = target(call, words)?;
    let has_output = target.output != STANDARD_INPUT;
    if !has_output && call.has("extend") {
        return Err(Failure::wrong_use("--extend needs a file to add to, name it with -o"));
    }
    let is_trial = call.has("dry-run");
    if !has_output && is_trial {
        let message = "--dry-run shows what would change in a file, and here none is written";
        return Err(Failure::wrong_use(message).tip("leave it out"));
    }
    if target.inputs.iter().any(|input| input == STANDARD_INPUT) {
        return Err(Failure::wrong_use(
            "standard input has no name that could become a key, save it as a file first",
        ));
    }
    for folder in target.inputs.iter().filter(|input| Path::new(input).is_dir()) {
        open_folder(call, folder, is_trial)?;
    }
    let mut found = find_files(call, &target.inputs)?;
    if is_trial {
        found.iter().for_each(|file| note_stopped(&file.place));
    } else {
        let mut is_settled = has_output && settle(&target.output)?;
        for file in &found {
            is_settled |= settle(&file.place)?;
        }
        if is_settled {
            found = find_files(call, &target.inputs)?;
        }
    }
    let count = found.len();
    if has_output {
        found.retain(|file| !is_same_file(&file.place, &target.output));
    }
    let is_also_input = found.len() < count;
    if found.is_empty() && !is_also_input {
        return Err(Failure::new("there are no files to combine"));
    }
    let is_file = has_output && Path::new(&target.output).is_file();
    let before = is_file.then(|| fs::read(&target.output).ok()).flatten();
    if is_also_input && (call.has("extend") || call.has("documents") || found.is_empty()) {
        return Err(also_input(&target.output));
    }
    let changed = combined(call, &found, &target.output, before.as_deref())?;
    if let Some(before) = before.as_deref().filter(|_| !call.has("extend")) {
        let is_safe = is_result(&String::from_utf8_lossy(before), &changed.text, &found);
        if is_also_input && !is_safe {
            return Err(also_input(&target.output));
        }
        if !is_safe && !call.has("force") {
            return Err(not_from_ymlio(call, &target));
        }
    }
    if is_also_input {
        say_note(format!(
            "{} is the output, so its old content is not added",
            target.output
        ));
    }
    say_notes("combine", &changed.notes);
    if is_trial {
        let before = before.as_deref().map(String::from_utf8_lossy).unwrap_or_default();
        Changes::new(&before, &changed.text).print(&target.output)?;
        return Ok(Answer::Fine);
    }
    if !has_output {
        print_text(&changed.text)?;
        return Ok(Answer::Fine);
    }
    let options = Options {
        force: true,
        new_mode: private_mode(found.iter().map(|file| file.place.as_str())),
        ..Options::default()
    };
    write_named(&target.output, &changed.text, before.as_deref(), &options)?;
    match before.as_deref().map(String::from_utf8_lossy) {
        Some(before) => say_saved(&target.output, &before, &changed.text),
        None => say(format!("created {}", target.output)),
    }
    Ok(Answer::Fine)
}

/// Tells which names are inputs and which one is the output.
fn target(call: &Call, mut words: Vec<String>) -> Result<Target> {
    call.only_one("stdout", "output")?;
    call.only_one("extend", "documents")?;
    call.only_one("short-keys", "documents")?;
    let given = |inputs, output| Target {
        inputs,
        output,
        is_last_name: false,
    };
    if call.has("stdout") {
        return Ok(given(words, STANDARD_INPUT.into()));
    }
    if let Some(output) = call.value("output") {
        if output.is_empty() {
            return Err(Failure::wrong_use("the name behind -o is empty"));
        }
        if output.ends_with('/') {
            return Err(Failure::new(format!("{output} is a folder, add a file name")));
        }
        return Ok(given(words, output));
    }
    match words.pop() {
        Some(output) if words.len() >= 2 => Ok(Target {
            inputs: words,
            output,
            is_last_name: true,
        }),
        Some(output) if words.len() == 1 => {
            let failure = Failure::wrong_use("say where to write, with -o FILE or --stdout");
            Err(failure.tip(call.did_you_mean_with("-o", &output)))
        }
        _ => Err(Failure::wrong_use("say where to write, with -o FILE or --stdout")),
    }
}

fn also_input(output: &str) -> Failure {
    let message = format!("{output} is the output and also one of the inputs");
    Failure::new(message).tip("leave it out or choose another output")
}

fn not_from_ymlio(call: &Call, target: &Target) -> Failure {
    let output = &target.output;
    if target.is_last_name {
        return Failure::new(format!(
            "{output} exists and is not from ymlio, so it stays as it is. \
             If it is an input, name the output with -o, if it is the output, add --force"
        ));
    }
    Failure::new(format!("{output} exists and is not from ymlio, so it stays as it is"))
        .tip(format!("{} overwrites it", call.with("--force")))
}

/// True if the old content of the output can be written again, so that nothing is lost: an older version wrote it, or it
/// looks as if `combine` had made it from these files.
fn is_result(before: &str, after: &str, inputs: &[FoundFile]) -> bool {
    if before.trim().is_empty() || before == after || without_old_header(before).len() < before.len() {
        return true;
    }
    let (before, after) = (ymlio_core::parse(before), ymlio_core::parse(after));
    if !before.problems().is_empty() || before.is_template() {
        return false;
    }
    let is_name = |key: &str| {
        let name = key.trim_start_matches("./");
        inputs.iter().any(|file| file.name == name)
    };
    if let Some(entries) = files_at_top(&before) {
        return entries.iter().any(|key| is_name(key));
    }
    // short keys and documents have no names of files, so something of it has to be in the inputs as it is
    let (old, new) = (pieces(&before), pieces(&after));
    let has_twin =
        |(name, text): &(String, String)| new.iter().any(|(other, content)| content == text || other == name);
    old.iter().all(has_twin) && old.iter().any(|piece| new.contains(piece))
}

/// The keys of a map in which every key is the name of a file. `None` for everything else.
fn files_at_top(tree: &Tree) -> Option<Vec<String>> {
    let [document] = tree.documents() else { return None };
    let root = document.root.filter(|root| tree.node(*root).kind == Kind::Map)?;
    let name = |(key, value): (NodeId, NodeId)| {
        let key = tree.value(key).into_owned();
        let is_text = || tree.entries(value).any(|(mark, _)| tree.value(mark) == "__RAW");
        (is_yaml_name(&key) || is_text()).then_some(key)
    };
    let names: Vec<String> = tree.entries(root).map(name).collect::<Option<_>>()?;
    (!names.is_empty()).then_some(names)
}

/// Every key with its value, or every document with its kind and name or its number.
fn pieces(tree: &Tree) -> Vec<(String, String)> {
    let text = |document, path: &YamlPath| tree.edit_text(document, path).unwrap_or_default();
    let root = match tree.documents() {
        [document] => document.root.filter(|root| tree.node(*root).kind == Kind::Map),
        _ => None,
    };
    if let Some(root) = root {
        let keys = tree.entries(root).map(|(key, _)| tree.value(key).into_owned());
        return keys
            .map(|key| {
                let path = YamlPath::from_iter([Step::Key(key.clone())]);
                (key, text(0, &path))
            })
            .collect();
    }
    let documents = (0..tree.documents().len()).map(|number| {
        let title = tree.document_title(number);
        let has_name = !title.kind.is_empty() && !title.name.is_empty();
        let name = if has_name {
            format!("{}/{}", title.kind, title.name)
        } else {
            (number + 1).to_string()
        };
        (name, text(number, &YamlPath::default()).trim().to_string())
    });
    documents.collect()
}

fn combined(call: &Call, found: &[FoundFile], output: &str, before: Option<&[u8]>) -> Result<Changed> {
    let has_documents = call.has("documents");
    let mut files = Vec::new();
    for file in found {
        let is_text = !is_yaml_name(&file.name);
        if has_documents && is_text && !file.is_named {
            say_note(format!("{} is not YAML and left out", file.place));
            continue;
        }
        let content = read_content(Path::new(&file.place)).map_err(|error| explain(call, &file.place, &error))?;
        let plain = file.place.strip_prefix("./").unwrap_or(&file.place);
        if !has_documents && file.is_named && file.name != plain.replace('\\', "/") {
            say_note(format!(
                "{} gets the key {}, because a key cannot lead out of the folder",
                file.place, file.name
            ));
        }
        files.push(File {
            is_text,
            key: call.has("short-keys").then(|| short_key(&file.name, is_text)),
            ..File::yaml(&file.name, decode(&file.place, &content)?)
        });
    }
    // the key of a text is its name, so Dockerfile.yml cannot have the short key beside a Dockerfile
    let texts: Vec<String> = files
        .iter()
        .filter(|file| file.is_text)
        .map(|file| file.name.clone())
        .collect();
    for file in &mut files {
        if !file.is_text && file.key.as_ref().is_some_and(|key| texts.contains(key)) {
            file.key = None;
        }
    }
    let explain_part = |problem: Problem| {
        let parts = found.iter().zip(&files).filter(|(_, file)| !file.is_text);
        let broken = broken_one(parts.map(|(found, file)| (found.place.as_str(), file.text.as_str())));
        broken.unwrap_or_else(|| Failure::from(problem))
    };
    if has_documents {
        return combine_documents(&files).map_err(explain_part);
    }
    if !call.has("extend") {
        return ymlio_core::combine(&files).map_err(explain_part);
    }
    let existing = match before {
        Some(before) => decode(output, before)?,
        None => match fs::metadata(output) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(explain(call, output, &error)),
            _ => "",
        },
    };
    extend(existing, &files).map_err(|problem| {
        let mut failure = explain_part(problem);
        for message in &mut failure.messages {
            message.text = format!("nothing was added to {output}: {}", message.text);
        }
        failure
    })
}
