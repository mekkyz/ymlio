//! `ymlio combine`: files together in one file.

use super::parts::{PartOptions, keys_at_top, open_folder};
use super::{Entry, Group, dry_run, force, option, put_back, switch};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::files::Options;
use crate::input::{STANDARD_INPUT, broken_one, decode, explain, is_same_file, without_old_header};
use crate::output::{print_text, say, say_note, say_notes};
use crate::search::{FoundFile, find_files};
use crate::writing::{private_mode, say_saved, write_named};
use clap::{Arg, Command, ValueHint};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use ymlio_core::{Changed, File, Problem, combine_documents, extend, file_name, is_yaml_name, short_key};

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

Without -o, --stdout and --into the last name is the file to write. It is only
overwritten if ymlio wrote it, or with --force.",
    usage: "DIR --into FILE [OPTIONS]\nFILE... -o OUTPUT [OPTIONS]",
    examples: "
  ymlio combine parts --into all.yml               the way back after a split
  ymlio combine services --into compose.yml --at services --dry-run
  ymlio combine app.yml database.yml notes.txt -o all.yml
  ymlio combine app.yml database.yml all.yml       the last name is the output
  ymlio combine conf -o all.yml                    everything in the folder conf
  ymlio combine conf -o all.yml --short-keys       the keys are app and database
  ymlio combine new.yml -o all.yml --extend        add one more file at the end
  ymlio combine k8s --documents -o k8s.yml         one stream with --- in it
  ymlio combine k8s --documents --stdout | kubectl apply -f -",
    define,
    run,
};

/// The flags that mean nothing without `--into`.
const ONLY_INTO: &[&str] = &["delete", "dry-run", "at", "by", "name", "allow-outside"];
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
        .arg(force("Overwrite the last name, also if it is not from\nymlio"))
        .arg(switch("delete", "With --into: remove the entries whose file is gone"))
        .arg(dry_run("With --into: show the changed lines, write nothing"));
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
        let failure = Failure::wrong_use(format!("--{flag} needs --into"));
        let is_trial = *flag == "dry-run";
        return Err(failure.tip(if is_trial {
            "--stdout shows the result without writing it"
        } else {
            ""
        }));
    }
    let target = target(call, words)?;
    let has_output = target.output != STANDARD_INPUT;
    if !has_output && call.has("extend") {
        return Err(Failure::wrong_use("--extend needs a file to add to, name it with -o"));
    }
    if target.inputs.iter().any(|input| input == STANDARD_INPUT) {
        return Err(Failure::wrong_use(
            "standard input has no name that could become a key, save it as a file first",
        ));
    }
    for folder in target.inputs.iter().filter(|input| Path::new(input).is_dir()) {
        open_folder(call, folder)?;
    }
    let found = without_output(call, find_files(call, &target.inputs)?, &target.output)?;
    if found.is_empty() {
        return Err(Failure::new("there are no files to combine"));
    }
    let before = has_output.then(|| fs::read(&target.output).ok()).flatten();
    let changed = combined(call, &found, &target.output, before.as_deref())?;
    if target.is_last_name && has_output && !call.has("extend") && !call.has("force") {
        check_overwrite(&target.output, before.as_deref(), &found)?;
    }
    say_notes("combine", &changed.notes);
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
        _ => Err(Failure::wrong_use("say where to write, with -o FILE or --stdout")),
    }
}

/// Leaves the result of an earlier run out, but never overwrites another input.
fn without_output(call: &Call, found: Vec<FoundFile>, output: &str) -> Result<Vec<FoundFile>> {
    if output == STANDARD_INPUT {
        return Ok(found);
    }
    let count = found.len();
    let others: Vec<_> = found
        .iter()
        .filter(|file| !is_same_file(&file.place, output))
        .cloned()
        .collect();
    if others.len() == count {
        return Ok(found);
    }
    let keys = fs::read_to_string(output).ok().and_then(|text| keys_at_top(&text));
    let is_earlier_result = keys.is_some_and(|keys| !keys.is_empty() && are_names_of(&keys, &others));
    if call.has("extend") || call.has("documents") || !is_earlier_result {
        let message = format!("{output} is the output and also one of the inputs");
        return Err(Failure::new(message).tip("leave it out or choose another output"));
    }
    say_note(format!("{output} is the output, so its old content is not added"));
    Ok(others)
}

fn are_names_of(keys: &[String], files: &[FoundFile]) -> bool {
    let is_name = |key: &String| {
        let names = [file_name(key, true), file_name(key, false)];
        files.iter().any(|file| names.contains(&file.name))
    };
    keys.iter().all(is_name)
}

/// Protects a file that was perhaps meant as an input. Results of ymlio have names of files as keys.
fn check_overwrite(output: &str, before: Option<&[u8]>, inputs: &[FoundFile]) -> Result<()> {
    let Some(before) = before else { return Ok(()) };
    let text = String::from_utf8_lossy(before);
    let is_empty = text.trim().is_empty();
    if is_empty || without_old_header(&text).len() < text.len() {
        return Ok(());
    }
    let are_files = |keys: &[String]| {
        keys.iter()
            .all(|key| file_name(key, true) == *key.trim_start_matches("./"))
    };
    if keys_at_top(&text).is_some_and(|keys| are_names_of(&keys, inputs) || are_files(&keys)) {
        return Ok(());
    }
    Err(Failure::new(format!(
        "{output} exists and is not from ymlio, so it stays as it is. \
         If it is an input, name the output with -o, if it is the output, add --force"
    )))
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
        let content = fs::read(&file.place).map_err(|error| explain(call, &file.place, &error))?;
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
