//! `ymlio patch`: apply a JSON Patch.

use super::changes::{After, finish};
use super::{Entry, Group, dry_run, file_word, yaml_file};
use crate::command_line::{Call, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, Source, settle};
use crate::places::{Choice, Wanted, document_names};
use clap::Command;
use ymlio_core::{Editor, Problem, Tree};

pub(super) const ENTRY: Entry = Entry {
    name: "patch",
    group: Some(Group::Change),
    line: "apply a JSON Patch",
    summary: "Apply a JSON Patch (RFC 6902), all of it or nothing",
    text: "
PATCH is a list of operations as JSON or YAML. Every line of FILE that no
operation touches stays the same, comments too.

If a test in the patch fails, nothing is changed and the exit code is 1.",
    usage: "FILE PATCH [OPTIONS]",
    examples: "
  ymlio patch compose.yml patch.yml --dry-run
  ymlio patch compose.yml patch.yml
  echo '[{op: remove, path: /services/db}]' | ymlio patch compose.yml -",
    define,
    run,
};

fn define(command: Command) -> Command {
    let command = command
        .arg(yaml_file())
        .arg(file_word("patch", "PATCH", "The operations, - is standard input"))
        .arg(dry_run("Show the changed lines, write nothing"));
    Choice::flag(command)
}

fn run(call: &Call) -> Result<Answer> {
    let (name, patch) = (call.needed("file", "FILE")?, call.needed("patch", "PATCH")?);
    if name == STANDARD_INPUT && patch == STANDARD_INPUT {
        return Err(Failure::wrong_use("only one of the two files can be standard input"));
    }
    let choice = Choice::of(call)?;
    if !call.has("dry-run") {
        settle(&name)?;
    }
    let patch = Source::read(call, &patch)?;
    // a broken patch is explained like any other file
    drop(patch.tree()?);
    let (source, after) = Source::work_on(call, &name, |source| patched(call, source, &patch, &choice))?;
    finish(&source, after, call.has("dry-run"))
}

fn patched(call: &Call, source: &Source, patch: &Source, choice: &Choice) -> Result<After> {
    let tree = source.tree()?;
    let (document, _) = choice.one(call, source, &tree, &Wanted::path(call, "")?)?;
    let mut editor = Editor::new(&tree).map_err(|problem| Failure::from(problem).in_file(source.shown_name()))?;
    let changed = editor
        .patch(document, &patch.text)
        .map(drop)
        .and_then(|()| editor.finish());
    let changed = changed.map_err(|problem| {
        let is_difference = problem.code == "test-failed";
        let is_about_patch = problem.code == "wrong-patch";
        let name = if is_about_patch {
            patch.shown_name()
        } else {
            source.shown_name()
        };
        let tip = show_value(source, &tree, document, &problem).filter(|_| is_difference);
        let failure = Failure::from(problem).in_file(name);
        Failure {
            is_difference,
            ..failure.tip(tip.unwrap_or_default())
        }
    })?;
    After::new(source, &tree, changed)
}

/// The command that shows the value of a test that failed, if the file has the same one.
fn show_value(source: &Source, tree: &Tree, document: usize, problem: &Problem) -> Option<String> {
    let (_, message) = problem.message.split_once(" of the patch: ")?;
    let path = message.strip_suffix(" has another value than the test wants")?;
    let path = if path.starts_with('/') { path } else { "" };
    if source.name == STANDARD_INPUT {
        return None;
    }
    let mut command = format!("ymlio get {} {}", shell_word(&source.name), shell_word(path));
    if tree.documents().len() > 1 {
        let names = document_names(tree);
        command = format!("{command} --document {}", shell_word(names.get(document)?));
    }
    Some(format!("{command} shows the value"))
}
