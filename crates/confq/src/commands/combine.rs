//! `confq combine`: put files together into one.

use super::parts::{PartOptions, open_folder};
use super::{Entry, Group, dry_run, force, option, put_back, switch};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::files::{Options, read_content};
use crate::input::{
    STANDARD_INPUT, Source, broken_one, decode, explain, is_same_file, is_yaml_text, note_stopped, settle,
    without_old_header,
};
use crate::output::{print_text, say, say_note, say_notes, some_of};
use crate::places::{Named, document_name};
use crate::preview::Changes;
use crate::search::{FoundFile, find_files, stored_name};
use crate::writing::{private_mode, say_saved, write_named};
use clap::{Arg, Command, ValueHint};
use confq_core::program::PROGRAM;
use confq_core::{
    Changed, Comment, File, Kind, Language, NodeId, PartFormat, Path as YamlPath, Problem, RAW_MARK, Step, Tree,
    combine_documents, extend, is_yaml_name, short_key,
};
use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

pub(super) const ENTRY: Entry = Entry {
    name: "combine",
    group: Some(Group::TakeApart),
    line: "the parts back into one file",
    summary: "Put parts back into their file, or files together into one YAML file",
    text: "
--into puts the parts of 'confq split' back into the file they come from, with
the same --at, --by, --name and --json. The order, the keys and every line that
is the same in a part stay as they are. New files in DIR are added at the end.

What is in DIR counts, even if FILE has changed since the split. Every replaced
part is named. --dry-run shows the lines, also comments that 'check' leaves out.

Without --into, the new file has one key for each file, and the key is its name.
Comments stay. Files that do not end with .yml or .yaml are kept as a text below
__RAW, and 'confq split' gives them back byte for byte. A folder means all files
in it, sorted by name, and its own name is not part of the keys. With a pattern
such as 'config/*.yml' it is part of them.

Without -o and --stdout, the last of three or more names is the file to write.
An older result is overwritten. If something in it would be lost, such as an
entry without a file, or if it is not from confq, this needs --force.",
    usage: "DIR --into FILE [OPTIONS]\nFILE... -o OUTPUT [OPTIONS]",
    examples: "
  confq combine services --into compose.yml --at services --dry-run
  confq combine services --into compose.yml --at services
  confq combine k8s --into k8s.yml
  confq combine app.yml database.yml config.yml   # the last name is the output
  confq combine app.yml database.yml notes.txt -o config.yml
  confq combine cache.yml -o config.yml --extend   # add one more at the end
  confq combine config -o config.yml   # everything in the folder config
  confq combine config --stdout --short-keys   # app instead of app.yml
  confq combine k8s --documents -o manifests.yml   # one file with --- in it
  confq combine k8s --documents --stdout | kubectl apply -f -",
    define,
    run,
};

/// Flags that need `--into`.
const ONLY_INTO: &[&str] = &["delete", "at", "by", "name", "json", "allow-outside"];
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
        .arg(force("Overwrite the file, whatever is in it"))
        .arg(switch("delete", "With --into: remove the entries whose file is gone"))
        .arg(dry_run("Show the changed lines, write nothing"));
    PartOptions::flags(command)
}

struct Target {
    inputs: Vec<String>,
    output: String,
    /// There was no flag for the output, so it is the last name.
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
    let is_trial = call.has("dry-run");
    check_target(call, &target)?;
    let mut found = find_inputs(call, &target, is_trial)?;
    let count = found.len();
    if has_output {
        found.retain(|file| !is_same_file(&file.place, &target.output));
    }
    let is_also_input = found.len() < count;
    if found.is_empty() && !is_also_input {
        let tip = "name the files or a folder that has some";
        return Err(Failure::new("there are no files to combine").tip(tip));
    }
    let output = Path::new(&target.output);
    let before = (has_output && output.is_file())
        .then(|| read_content(output).map_err(|error| explain(call, &target.output, &error)))
        .transpose()?;
    if is_also_input && (call.has("extend") || call.has("documents") || found.is_empty()) {
        return Err(also_input(&target.output));
    }
    let files = read_files(call, &found)?;
    let changed = combined(call, &found, &files, &target.output, before.as_deref())?;
    if let Some(before) = before.as_deref().filter(|_| !call.has("extend")) {
        let has_force = call.has("force");
        let before = String::from_utf8_lossy(before);
        match lost_with(&before, &changed.text, &found, call.has("documents")) {
            None if is_also_input => return Err(also_input(&target.output)),
            None if !has_force => return Err(not_from_confq(call, &target)),
            Some(lost) if lost != Lost::default() && !has_force => {
                let can_extend = !call.has("documents") && extend(&before, &files).is_ok();
                return Err(would_lose(call, &target, &lost, can_extend));
            }
            _ => {}
        }
    }
    if is_also_input {
        say_note(format!(
            "{} is the output, so its old content is not added",
            target.output
        ));
    }
    let language = Language::of_name(&target.output);
    if has_output && language.word() != "YAML" {
        say_note(format!(
            "{} becomes a YAML file, although its name stands for {}",
            target.output,
            language.word()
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
            return Err(Failure::wrong_use("the name after -o is empty"));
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

fn check_target(call: &Call, target: &Target) -> Result<()> {
    let has_output = target.output != STANDARD_INPUT;
    if !has_output && call.has("extend") {
        return Err(Failure::wrong_use("--extend needs a file to add to, name it with -o"));
    }
    if !has_output && call.has("dry-run") {
        let message = "--dry-run shows what would change in a file, and here none is written";
        return Err(Failure::wrong_use(message).tip("leave it out"));
    }
    if target.inputs.iter().any(|input| input == STANDARD_INPUT) {
        return Err(Failure::wrong_use(
            "standard input has no name that could become a key, save it as a file first",
        ));
    }
    Ok(())
}

/// Finds the files after everything from stopped runs is taken back.
fn find_inputs(call: &Call, target: &Target, is_trial: bool) -> Result<Vec<FoundFile>> {
    for folder in target.inputs.iter().filter(|input| Path::new(input).is_dir()) {
        open_folder(call, folder, is_trial)?;
    }
    let found = find_files(call, &target.inputs)?;
    if is_trial {
        found.iter().for_each(|file| note_stopped(&file.place));
        return Ok(found);
    }
    let mut is_settled = settle(&target.output)?;
    for file in &found {
        is_settled |= settle(&file.place)?;
    }
    if is_settled {
        find_files(call, &target.inputs)
    } else {
        Ok(found)
    }
}

fn also_input(output: &str) -> Failure {
    let message = format!("{output} is the output and also one of the inputs");
    Failure::new(message).tip("leave it out or choose another output")
}

/// The command that puts the parts back into the file, if they are probably from it.
fn put_back_tip(call: &Call, target: &Target) -> String {
    let [folder] = target.inputs.as_slice() else {
        return String::new();
    };
    let source = Source::read(call, &target.output).ok();
    let command = source.filter(|_| Path::new(folder).is_dir()).and_then(|source| {
        [PartFormat::Yaml, PartFormat::Json].into_iter().find_map(|format| {
            let mut options = PartOptions::of(call, "", &Named::read("")).ok()?;
            options.format = format;
            let tree = source.tree_for_parts(call, format).ok()?;
            let place = options.probable_place(&source, &tree, folder)?;
            Some(options.way_back(&target.output, folder, place.as_ref()))
        })
    });
    command.map_or_else(String::new, |command| format!("{command} puts the parts back into it"))
}

fn not_from_confq(call: &Call, target: &Target) -> Failure {
    let output = &target.output;
    if target.is_last_name {
        return Failure::new(format!(
            "{output} exists and is not from {PROGRAM}, so it stays as it is. \
             If it is an input, name the output with -o, if it is the output, add --force"
        ));
    }
    Failure::new(format!(
        "{output} exists and is not from {PROGRAM}, so it stays as it is"
    ))
    .tip(put_back_tip(call, target))
    .tip(format!("{} overwrites it", call.with("--force")))
}

/// What only the old output has.
#[derive(Default, PartialEq)]
struct Lost {
    entries: Vec<String>,
    /// Between the entries, so they are in no file.
    comments: Vec<String>,
}

fn would_lose(call: &Call, target: &Target, lost: &Lost, can_extend: bool) -> Failure {
    const MOST_SHOWN: usize = 5;
    let names = some_of(&[&lost.entries[..], &lost.comments].concat(), MOST_SHOWN);
    let for_entries = if can_extend {
        format!("{} adds the files at the end and keeps the rest", call.with("--extend"))
    } else {
        String::new()
    };
    let for_comments = if lost.comments.is_empty() {
        ""
    } else {
        "write the comment into one of the files, then it stays"
    };
    let output = &target.output;
    let for_input = if target.is_last_name {
        format!("if {output} is an input, name the output with -o")
    } else {
        String::new()
    };
    Failure::new(format!("{output} stays as it is, because this would be lost: {names}"))
        .tip(for_input)
        .tip(put_back_tip(call, target))
        .tip(for_entries)
        .tip(for_comments)
        .tip(format!("{} overwrites it", call.with("--force")))
}

/// `None` if the old content is not from `combine`.
fn lost_with(before: &str, after: &str, inputs: &[FoundFile], has_documents: bool) -> Option<Lost> {
    if before.trim().is_empty() || before == after {
        return Some(Lost::default());
    }
    let has_old_header = without_old_header(before).len() < before.len();
    let (before, after) = (confq_core::parse(before), confq_core::parse(after));
    if !before.problems().is_empty() || before.is_template() {
        return has_old_header.then(Lost::default);
    }
    let (entries, comments) = if has_documents {
        (lost_documents(&before, &after, has_old_header)?, Vec::new())
    } else {
        let entries = lost_entries(&before, &after, inputs, has_old_header)?;
        (entries, lost_comments(&before, &after))
    };
    Some(Lost { entries, comments })
}

fn lost_entries(before: &Tree, after: &Tree, inputs: &[FoundFile], is_result: bool) -> Option<Vec<String>> {
    let keys = keys_at_top(before);
    // short keys look like the keys of any other file, so at least one entry has to be the same
    if !is_result && !has_file_names(before) && !has_same_entry(before, after, &keys) {
        return None;
    }
    let names_of = |file: &FoundFile| [file.name.clone(), short_key(&file.name, !is_yaml_name(&file.name))];
    let names: HashSet<String> = inputs.iter().flat_map(names_of).collect();
    let is_lost = |key: &String| !names.contains(key) && !names.contains(&stored_name(key));
    Some(keys.into_iter().filter(is_lost).collect())
}

fn map_at_top(tree: &Tree) -> Option<NodeId> {
    let [document] = tree.documents() else { return None };
    document.root.filter(|root| tree.node(*root).kind == Kind::Map)
}

fn keys_at_top(tree: &Tree) -> Vec<String> {
    let entries = map_at_top(tree).into_iter().flat_map(|root| tree.entries(root));
    entries.map(|(key, _)| tree.value(key).into_owned()).collect()
}

fn has_file_names(tree: &Tree) -> bool {
    let is_file = |(key, value): (NodeId, NodeId)| {
        is_yaml_name(&tree.value(key)) || tree.entries(value).any(|(mark, _)| tree.value(mark) == RAW_MARK)
    };
    map_at_top(tree).is_some_and(|root| tree.entries(root).count() > 0 && tree.entries(root).all(is_file))
}

fn has_same_entry(before: &Tree, after: &Tree, keys: &[String]) -> bool {
    keys.iter().any(|key| {
        let path = YamlPath::from_iter([Step::Key(key.clone())]);
        before
            .edit_text(0, &path)
            .is_ok_and(|old| after.edit_text(0, &path) == Ok(old))
    })
}

fn lost_documents(before: &Tree, after: &Tree, is_result: bool) -> Option<Vec<String>> {
    if before.documents().len() < 2 && after.documents().len() < 2 {
        let (old, new) = (keys_at_top(before), keys_at_top(after));
        let is_result = is_result || has_same_entry(before, after, &old);
        return is_result.then(|| old.into_iter().filter(|key| !new.contains(key)).collect());
    }
    let (old, new) = (documents_of(before), documents_of(after));
    // the numbers of documents without a name change if one is gone
    let is_name_known = |name: &str| name.contains('/') || new.len() >= old.len();
    let is_the_same = |(name, text): &(String, String)| {
        let mut others = new.iter().filter(|(_, content)| content == text);
        others.any(|(other, _)| other == name || !is_name_known(name))
    };
    if !is_result && !old.iter().any(is_the_same) {
        return None;
    }
    let has_twin = |(name, text): &(String, String)| {
        let is_twin = |(other, content): &(String, String)| content == text || other == name && is_name_known(name);
        new.iter().any(is_twin)
    };
    let without_twin = old.iter().filter(|document| !has_twin(document));
    Some(without_twin.map(|(name, _)| format!("document {name}")).collect())
}

/// Every document with its name.
fn documents_of(tree: &Tree) -> Vec<(String, String)> {
    let documents = (0..tree.documents().len()).map(|number| {
        let name = document_name(&tree.document_title(number), number);
        let text = tree.edit_text(number, &YamlPath::default()).unwrap_or_default();
        (name, text.trim().to_string())
    });
    documents.collect()
}

/// `combine` writes the comments of a file further right than its key.
fn lost_comments(before: &Tree, after: &Tree) -> Vec<String> {
    let entries: Vec<_> = map_at_top(before)
        .into_iter()
        .flat_map(|root| before.entries(root))
        .collect();
    let start = |id: NodeId| before.node(id).outer_start;
    let column = |at: u32| before.place(at).column;
    let is_between = |comment: &Comment| {
        let at = comment.span.start;
        let above = entries.partition_point(|(key, _)| start(*key) < at);
        let Some((key, value)) = above.checked_sub(1).and_then(|above| entries.get(above)) else {
            return true;
        };
        if comment.has_own_line {
            column(at) <= column(start(*key))
        } else {
            at < start(*value)
        }
    };
    let kept: HashSet<&str> = after.comments().map(|comment| after.raw(comment.span)).collect();
    let between = before.comments().filter(is_between);
    let texts = between.map(|comment| before.raw(comment.span));
    texts
        .filter(|text| !kept.contains(text) && !without_old_header(text).is_empty())
        .map(|text| format!("the comment {}", confq_core::shown_comment(text)))
        .collect()
}

fn read_files(call: &Call, found: &[FoundFile]) -> Result<Vec<File>> {
    let has_documents = call.has("documents");
    let mut files = Vec::new();
    for file in found {
        let is_text = !is_yaml_name(&file.name);
        if has_documents && is_text && !file.is_named {
            say_note(format!("{} is not YAML and is left out", file.place));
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
    // Dockerfile.yml cannot have the short key Dockerfile beside a text with this name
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
    Ok(files)
}

fn combined(call: &Call, found: &[FoundFile], files: &[File], output: &str, before: Option<&[u8]>) -> Result<Changed> {
    let explain_part = |problem: Problem| {
        let parts = found.iter().zip(files).filter(|(_, file)| !file.is_text);
        let broken = broken_one(parts.map(|(found, file)| (found.place.as_str(), file.text.as_str())));
        broken.unwrap_or_else(|| Failure::from(problem))
    };
    if call.has("documents") {
        return combine_documents(files).map_err(explain_part);
    }
    if !call.has("extend") {
        return confq_core::combine(files).map_err(explain_part);
    }
    let existing = match before {
        Some(before) => decode(output, before)?,
        None => match fs::metadata(output) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(explain(call, output, &error)),
            _ => "",
        },
    };
    let language = Language::of_name(output);
    if !is_yaml_text(language, existing) {
        let language = language.word();
        let message = format!("nothing was added to {output}: this is {language}, and files can only be added to YAML");
        return Err(Failure::new(message));
    }
    extend(existing, files).map_err(|problem| {
        if Language::of_name(output).parse(existing).is_toml() {
            let message = format!("nothing was added to {output}: this is TOML, and files can only be added to YAML");
            return Failure::new(message);
        }
        let mut failure = explain_part(problem);
        for message in &mut failure.messages {
            message.text = format!("nothing was added to {output}: {}", message.text);
        }
        failure
    })
}
