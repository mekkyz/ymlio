//! `ymlio patch`: apply a JSON Patch.

use super::{Entry, Group, dry_run, file_word, yaml_file};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, Source, settle};
use crate::output::{print_text, say_notes};
use crate::places::{Choice, Wanted};
use crate::preview::Changes;
use crate::writing::save;
use clap::Command;
use ymlio_core::Editor;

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
  ymlio patch compose.yml patch.json --dry-run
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
    let source = Source::read(call, &name)?;
    let patch = Source::read(call, &patch)?;
    let tree = source.tree()?;
    // a broken patch is explained as every other file
    drop(patch.tree()?);
    let (document, _) = choice.one(call, &source, &tree, &Wanted::path(call, "")?)?;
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
        Failure {
            is_difference,
            ..Failure::from(problem).in_file(name)
        }
    })?;
    say_notes(
        source.shown_name(),
        &super::changes::plain_notes(&tree, changed.notes.clone()),
    );
    if call.has("dry-run") {
        Changes::new(&source.text, &changed.text).print(source.shown_name())?;
    } else if name == STANDARD_INPUT {
        print_text(&changed.text)?;
    } else {
        save(&name, &source.text, &changed.text)?;
    }
    Ok(Answer::Fine)
}
