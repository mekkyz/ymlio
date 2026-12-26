//! `confq validate`: do files fit the schemas of the programs that read them?

use super::built_in::BuiltIn;
use super::findings::{findings_arguments, format, ignored, names, say_summary, with_excerpts, wrong_comment};
use super::judges::{File, Judges, Remarks};
use super::kustomize::Patches;
use super::schema_files::{SchemaFile, from_disk, read_definitions, read_schema, schema_of};
use super::{Entry, Group, option, repairs};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, Source, needs_whole, shown_name};
use crate::language::is_markdown_name;
use crate::output::{is_person_reading, plural, print_bytes, say, say_note, say_notes, some_of};
use crate::search::is_markdown_pattern;
use clap::{Command, ValueHint};
use confq_core::lint::{Checked, Format, without_exceptions};
use confq_core::schema::{Rule, defines_kinds};
use confq_core::text::on_one_line;
use confq_core::{Tree, parse};
use std::path::Path;

pub(super) const ENTRY: Entry = Entry {
    name: "validate",
    group: Some(Group::Find),
    line: "do files fit Kubernetes, Compose, GitHub, GitLab, Helm or your schema?",
    summary: "Compare files with the schemas of the programs that read them",
    text: "
Names the line of each key or value that does not fit, and says what was probably
meant. No message shows a value of your files, because it could be a password.

confq has these schemas inside and never goes online:

  Kubernetes 1.31 to 1.38   each object, by its apiVersion and kind
  Compose                   files such as compose.yml
  GitHub                    .github/workflows, action.yml, .github/dependabot.yml
  GitLab                    .gitlab-ci.yml, *.gitlab-ci.yml and .gitlab/ci
  Helm                      Chart.yaml
  Kustomize 5.8             kustomization.yaml

A key of Kubernetes is only unknown if none of these versions has it. GitHub, GitLab,
Helm and Kustomize get new keys at any time, so there a key that looks like no known
one is only a note.

For other files, --schema names a JSON Schema, in JSON or YAML and in the drafts 4
to 2020-12. For your own kinds of Kubernetes, it names a CustomResourceDefinition
or a folder with some. A file can also name its schema in a comment at its top:

  # yaml-language-server: $schema=schema.json

Next to a values.yaml, values.schema.json is the schema, as in Helm. Nothing is
called missing there, because --set can bring it. Notes name what has no schema and
what could not be compared.

It also finds a name that is nowhere in the file, where the program refuses that: a
job in needs, a stage of GitLab, a volume of a pod, or a network of Compose. A
Compose file that can belong to other files is left out, and so is a pipeline of
GitLab with an include.

An object of Kubernetes without a name is found too. Only a Pod or a Job that is alone
in its file can have none, because many programs start one from a file. Nothing is
missing in patches of Kustomize, in tests of kuttl and Chainsaw, and where ytt adds
something.

A comment such as '# confq: ignore unknown-key' allows a finding, as for lint, and
in JSON '// confq: ignore unknown-key'.

If you name a folder, all .yml and .yaml files in it and below it are compared.
The exit code is 1 if something does not fit, so a build server can stop there.

In a template (Helm, Jinja), only the keys and values that stand there are
compared. What an action writes is not known, so nothing is called missing. A
variable such as ${PORT} and a placeholder such as YOUR_KEY or <key> can be any
value. confq does not look at 'format' in a schema, and not at the rules in the
language CEL.",
    usage: "FILE... [--schema FILE] [OPTIONS]",
    examples: "
  confq validate k8s
  confq validate .gitlab-ci.yml
  confq validate web.yml --schema schema.json
  confq validate web.yml --schema schema.json --ignore wrong-value --format github
  helm template . | confq validate -",
    define,
    run,
};

fn define(command: Command) -> Command {
    let schema =
        option("schema", "FILE", "A JSON Schema, or CustomResourceDefinitions").value_hint(ValueHint::FilePath);
    findings_arguments(command.arg(schema))
}

fn run(call: &Call) -> Result<Answer> {
    let words = call.values("files");
    if words.is_empty() {
        return Err(Failure::wrong_use("FILE is missing").tip("a . compares all files in this folder"));
    }
    let schema = call.value("schema");
    if schema.as_deref() == Some(STANDARD_INPUT) && words.iter().any(|word| word == STANDARD_INPUT) {
        return Err(Failure::wrong_use("FILE and --schema cannot both be standard input"));
    }
    let format = format(call)?;
    let ignored = ignored::<Rule>(call)?;
    let is_folder = schema.as_deref().is_some_and(|place| Path::new(place).is_dir());
    let files = match &schema {
        Some(place) if is_folder => read_definitions(call, place)?,
        Some(place) => read_schema(call, place)?,
        None => Vec::new(),
    };
    let trees: Vec<Tree> = files.iter().map(SchemaFile::tree).collect::<Result<_>>()?;
    let built_in = BuiltIn::ALL.map(|schema| (schema, parse(schema.text())));
    let judges = match &schema {
        Some(place) if !trees.iter().any(defines_kinds) => {
            Judges::Own(schema_of(place, &files, &trees)?, shown_name(place).to_string())
        }
        _ => Judges::built_in(&built_in, &trees)?,
    };
    let mut failures = Vec::new();
    if let Some(word) = words.iter().find(|word| is_markdown_pattern(word)) {
        return Err(needs_whole(&call.command(), word));
    }
    let names = names(call, &words, &mut failures);
    if names.is_empty() {
        Failure::all(failures)?;
        return Err(Failure::new("there are no .yml or .yaml files to look at")
            .tip("JSON files are only found with a pattern that ends with .json, such as '**/*.json'"));
    }
    let (mut checked, mut excerpts) = (Vec::new(), Vec::new());
    let (mut templates, mut left_out) = (Vec::new(), Vec::new());
    let (mut remarks, mut patches) = (Remarks::default(), Patches::default());
    for name in &names {
        let source = match Source::read(call, name) {
            Ok(source) => source,
            Err(failure) => {
                failures.push(failure);
                continue;
            }
        };
        if is_markdown_name(name) {
            failures.push(source.needs_whole(&call.command()));
            continue;
        }
        let name = &on_one_line(source.shown_name());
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
        let file = File {
            place: &source.name,
            shown: name,
        };
        let Some(findings) = judges.compare(&from_disk(call), file, &tree, &mut patches, &mut remarks) else {
            continue;
        };
        let (mut findings, wrong_comments) = without_exceptions(&tree, findings);
        if let Some(problem) = wrong_comments.into_iter().next() {
            failures.push(wrong_comment(name, problem));
            continue;
        }
        if tree.is_template() {
            templates.push(name.to_string());
        }
        findings.retain(|finding| !ignored.contains(&finding.rule));
        if format == Format::Text && is_person_reading() {
            excerpts.push(with_excerpts(name, &findings, &source.text));
        }
        let details = if format == Format::Json {
            repairs::details(&source.name, &tree, &findings)
        } else {
            Vec::new()
        };
        format.mark_lines(tree.text(), &mut findings);
        checked.push(Checked {
            name: source.shown_name().replace('\\', "/"),
            findings,
            likely: None,
            values: Vec::new(),
            details,
        });
    }
    say_templates(&templates, "only the keys and values that stand there are compared");
    say_templates(&left_out, "not compared, because it is no YAML before it has run");
    remarks.say(&judges);
    say_notes(
        schema.as_deref().map_or("the built-in schema", shown_name),
        &judges.notes(),
    );
    let is_without_schema = checked.is_empty() && remarks.has_only_other_files();
    let mut result = Failure::all(failures);
    if result.is_ok() && is_without_schema {
        let failure = Failure::new("no file has a schema, so nothing was compared");
        result = Err(failure.tip("--schema FILE names one"));
    }
    if format == Format::Json && checked.is_empty() {
        // the errors take the place of an empty list
        std::mem::replace(&mut result, Ok(()))?;
    }
    if excerpts.is_empty() {
        print_bytes(format.write(&checked).as_bytes())?;
    } else {
        print_bytes(excerpts.concat().as_bytes())?;
    }
    result?;
    if checked.is_empty() {
        say("nothing was compared, because no object has a schema");
        return Ok(Answer::Fine);
    }
    // the kinds of a folder are added to the built-in ones
    if let (Some(place), Judges::BuiltIn { .. }) = (&schema, &judges) {
        remarks.add_used(shown_name(place));
    }
    let used = remarks.used();
    let how = format!(", compared with {used}");
    Ok(say_summary(&checked, checked.len(), &how))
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
