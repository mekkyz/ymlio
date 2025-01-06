//! `ymlio validate`: do files fit a JSON Schema?

use super::findings::{findings_arguments, format, ignored, names, say_summary, with_excerpts};
use super::{Entry, Group, option};
use crate::command_line::{Call, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, Source, joined, shown_name, valid};
use crate::output::{is_person_reading, plural, print_bytes, say_note, say_notes, some_of};
use clap::{Command, ValueHint};
use std::path::Path;
use ymlio_core::lint::{Checked, Format};
use ymlio_core::schema::{Draft, Rule, Schema};
use ymlio_core::{Path as Keys, Step, Tree};

pub(super) const ENTRY: Entry = Entry {
    name: "validate",
    group: Some(Group::Find),
    line: "do files fit a JSON Schema?",
    summary: "Compare files with a JSON Schema",
    text: "
A JSON Schema says which keys and values a program knows. ymlio compares your
files with it, names the line of each key or value that does not fit, and says
what was probably meant. No message shows a value of your files, because it could
be a password.

The schema is a file in JSON or YAML, in one of the drafts 4, 6, 7, 2019-09 and
2020-12. ymlio never goes online, so download it first. If it needs other files,
they have to be next to it. A note names what is missing.

If you name a folder, all .yml and .yaml files in it and below it are compared.
In a file with several documents, each one is compared. The exit code is 1 if
something does not fit, so a build server can stop there.

ymlio does not look at 'format' in a schema. Words such as yes fit a text and
true or false, because programs read them in two ways. Values with a tag such as
!include are left out.

In a template (Helm, Jinja), only the keys and values that stand there are
compared. What an action writes is not known, so nothing is called missing.",
    usage: "FILE... --schema FILE [OPTIONS]",
    examples: "
  ymlio validate web.yml --schema schema.json
  ymlio validate web.yml --schema schema.json --ignore wrong-value --format github
  ymlio validate .github/workflows --schema github-workflow.json",
    define,
    run,
};

fn define(command: Command) -> Command {
    let schema = option("schema", "FILE", "The JSON Schema, a file in JSON or YAML").value_hint(ValueHint::FilePath);
    findings_arguments(command.arg(schema))
}

fn run(call: &Call) -> Result<Answer> {
    let words = call.values("files");
    let Some(place) = call.value("schema") else {
        let tip = "ymlio validate compose.yml --schema compose-spec.json compares the file with that schema";
        return Err(Failure::wrong_use("--schema is missing").tip(tip));
    };
    if words.is_empty() {
        return Err(Failure::wrong_use("FILE is missing").tip("a . compares all files in this folder"));
    }
    if place == STANDARD_INPUT && words.contains(&place) {
        return Err(Failure::wrong_use("FILE and --schema cannot both be standard input"));
    }
    let format = format(call)?;
    let ignored = ignored::<Rule>(call)?;
    let sources = read_schema(call, &place)?;
    let trees = sources.iter().map(|source| source.tree());
    let trees: Vec<Tree> = trees.collect::<Result<_>>()?;
    let files = sources.iter().zip(&trees);
    let files: Vec<_> = files.map(|(source, tree)| (source.address.as_str(), tree)).collect();
    let in_schema = |problem| Failure::from(problem).in_file(shown_name(&place));
    let schema = Schema::new(&files, Draft::Of2020).map_err(in_schema)?;
    let mut failures = Vec::new();
    let names = names(call, &words, &mut failures);
    if names.is_empty() {
        Failure::all(failures)?;
        return Err(Failure::new("there are no .yml or .yaml files to look at"));
    }
    let (mut checked, mut excerpts) = (Vec::new(), Vec::new());
    let (mut templates, mut left_out) = (Vec::new(), Vec::new());
    for name in &names {
        let source = match Source::read(call, name) {
            Ok(source) => source,
            Err(failure) => {
                failures.push(failure);
                continue;
            }
        };
        let name = source.shown_name();
        let tree = match source.tree() {
            Ok(tree) => tree,
            Err(_) if source.is_for_later() => {
                left_out.push(name.to_string());
                continue;
            }
            Err(failure) => {
                failures.push(failure);
                continue;
            }
        };
        if tree.is_template() {
            templates.push(name.to_string());
        }
        let documents = 0..tree.documents().len();
        let mut findings: Vec<_> = documents.flat_map(|document| schema.check(&tree, document)).collect();
        findings.retain(|finding| !ignored.contains(&finding.rule));
        if format == Format::Text && is_person_reading() {
            excerpts.push(with_excerpts(name, &findings, &source.text));
        }
        checked.push(Checked {
            name: name.replace('\\', "/"),
            findings,
        });
    }
    say_templates(&templates, "only the keys and values that stand there are compared");
    say_templates(&left_out, "not compared, because it is no YAML before it has run");
    say_notes(shown_name(&place), &schema.notes());
    if excerpts.is_empty() {
        print_bytes(format.write(&checked).as_bytes())?;
    } else {
        print_bytes(excerpts.concat().as_bytes())?;
    }
    Failure::all(failures)?;
    let how = format!(", compared with {}", shown_name(&place));
    Ok(say_summary(&checked, names.len() - left_out.len(), &how))
}

fn say_templates(names: &[String], what: &str) {
    const MOST_SHOWN: usize = 3;
    match names {
        [] => {}
        [name] => say_note(format!("{name}: template, {what}")),
        _ => {
            let count = plural(names.len(), "template");
            say_note(format!("{count}, {what}: {}", some_of(names, MOST_SHOWN)));
        }
    }
}

/// A file of the schema with the address that a `$ref` can have.
struct SchemaFile {
    source: Source,
    address: String,
}

impl SchemaFile {
    fn tree(&self) -> Result<Tree<'_>> {
        valid(self.source.shown_name(), &self.source.text)
    }
}

/// The schema, and the files next to it that it needs.
fn read_schema(call: &Call, place: &str) -> Result<Vec<SchemaFile>> {
    if place.contains("://") {
        let failure = Failure::new(format!("{place} is an address, and ymlio never goes online"));
        let words = shell_word(place);
        return Err(failure.tip(format!("curl -fLO {words} downloads it")));
    }
    let source = Source::read(call, place)?;
    let address = if place == STANDARD_INPUT {
        String::new()
    } else {
        place.replace('\\', "/")
    };
    let own = id_of(&valid(source.shown_name(), &source.text)?);
    let mut files = vec![SchemaFile {
        source,
        address: address.clone(),
    }];
    loop {
        let trees: Vec<Tree> = files.iter().map(SchemaFile::tree).collect::<Result<_>>()?;
        let named: Vec<_> = files
            .iter()
            .zip(&trees)
            .map(|(file, tree)| (file.address.as_str(), tree))
            .collect();
        let schema =
            Schema::new(&named, Draft::Of2020).map_err(|problem| Failure::from(problem).in_file(shown_name(place)))?;
        let missing = schema.missing_files();
        drop(trees);
        let mut new = Vec::new();
        for wanted in missing {
            let place = place_of(&wanted, &address, own.as_deref());
            if let Some(place) = place.filter(|place| Path::new(place).is_file()) {
                let source = Source::read(call, &place)?;
                new.push(SchemaFile {
                    source,
                    address: wanted,
                });
            }
        }
        if new.is_empty() {
            return Ok(files);
        }
        files.append(&mut new);
    }
}

/// The address that the schema gives itself.
fn id_of(tree: &Tree) -> Option<String> {
    let get = |key: &str| tree.get(0, &Keys::from_iter([Step::Key(key.into())])).ok();
    let id = ["$id", "id"].into_iter().find_map(get)?;
    Some(id.text.trim().trim_matches(['"', '\'']).to_string())
}

/// Where the file with this address would be. A schema with an address of its own has its neighbours next to it.
fn place_of(wanted: &str, schema: &str, own: Option<&str>) -> Option<String> {
    if !wanted.contains("://") {
        return Some(wanted.to_string());
    }
    let (own_folder, _) = own?.rsplit_once('/')?;
    let name = wanted.strip_prefix(own_folder)?.strip_prefix('/')?;
    let is_below = !name.split('/').any(|part| part == "..");
    let folder = schema.rsplit_once('/').map_or("", |(folder, _)| folder);
    is_below.then(|| {
        if folder.is_empty() {
            name.to_string()
        } else {
            joined(folder, name)
        }
    })
}
