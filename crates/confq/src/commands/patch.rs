//! `confq patch`: apply a JSON Patch.

use super::changes::{After, finish, still_there};
use super::json_changes::{Report, wants_json_of_changes};
use super::own_comments::warnings;
use super::{Entry, Group, dry_run, file_word, json_format, language, yaml_file};
use crate::command_line::{Call, shell_word, suggested};
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, Source, settle};
use crate::places::{Choice, Wanted, in_document};
use crate::spelling::print_command;
use clap::Command;
use confq_core::program::PROGRAM;
use confq_core::{Action, Change, Changed, Editor, Kind, Note, Path, Problem, Tree};
use std::collections::HashSet;

pub(super) const ENTRY: Entry = Entry {
    name: "patch",
    group: Some(Group::Change),
    line: "apply a JSON Patch",
    summary: "Apply a JSON Patch (RFC 6902), all of it or nothing",
    text: "
PATCH is a list of operations as JSON or YAML. Every line of FILE that no
operation touches stays the same, comments too.

A number at the end of an add, as in /services/web/ports/0, puts the new item in
front of the one with this number, so also in the middle of a list.

If a test in the patch fails, nothing is changed and the exit code is 1.",
    usage: "FILE PATCH [OPTIONS]",
    examples: "
  confq patch compose.yml patch.yml --dry-run
  confq patch compose.yml patch.yml
  echo '[{op: remove, path: /services/db}]' | confq patch compose.yml -",
    define,
    run,
};

fn define(command: Command) -> Command {
    let command = command
        .arg(yaml_file())
        .arg(file_word("patch", "PATCH", "The operations, - is standard input"))
        .arg(dry_run("Show the changed lines, write nothing"));
    Choice::flag(command.arg(json_format("How to show what changed")).arg(language()))
}

fn run(call: &Call) -> Result<Answer> {
    let (name, patch) = (call.needed("file", "FILE")?, call.needed("patch", "PATCH")?);
    if name == STANDARD_INPUT && patch == STANDARD_INPUT {
        return Err(Failure::wrong_use("only one of the two files can be standard input"));
    }
    let has_json = wants_json_of_changes(call, &name)?;
    let choice = Choice::of(call)?;
    if !call.has("dry-run") {
        settle(&name)?;
    }
    if patch.trim_start().starts_with(['[', '{']) && !std::path::Path::new(&patch).exists() {
        return Err(patch_as_word(call, &patch));
    }
    let patch = Source::read(call, &patch)?;
    // a broken patch is explained like any other file
    drop(patch.tree()?);
    let (source, after) = Source::work_on(call, &name, |source| patched(call, source, &patch, &choice, has_json))?;
    finish(call, &source, after, call.has("dry-run"))
}

fn patched(call: &Call, source: &Source, patch: &Source, choice: &Choice, has_json: bool) -> Result<After> {
    let tree = source.tree()?;
    let (document, _) = choice.one(call, source, &tree, &Wanted::path(call, "")?)?;
    let mut editor = Editor::new(&tree).map_err(|problem| Failure::from(problem).in_file(source.shown_name()))?;
    let changed = editor
        .patch(document, &patch.text)
        .map(drop)
        .and_then(|()| editor.finish());
    let mut changed = changed.map_err(|problem| {
        let is_difference = problem.code == "test-failed";
        let is_about_patch = problem.code == "wrong-patch";
        let name = if is_about_patch {
            patch.shown_name()
        } else {
            source.shown_name()
        };
        let tip = show_value(source, &tree, document, &problem).filter(|_| is_difference);
        let failure = Failure::from(problem).in_file(name).has_other_value(is_difference);
        Failure {
            is_difference,
            ..failure.tip(tip.unwrap_or_default())
        }
    })?;
    changed.notes.extend(still_there_after(&tree, &changed));
    let report = has_json.then(|| {
        let mut report = Report::default();
        report.add_patch(source.shown_name(), &tree, &changed, document);
        report
    });
    // an operation can move the places of the others
    let old = super::patched::patched(&tree, document, &changed.changes);
    let warnings = warnings(&tree, old.iter().filter_map(|one| Some((document, one.old.as_ref()?))));
    Ok(After {
        report,
        warnings,
        ..After::new(source, &tree, changed)?
    })
}

/// Names the removed keys that `<<` still brings, unless a path can lead to another place now.
fn still_there_after(before: &Tree, changed: &Changed) -> Option<Note> {
    let has_deleted = changed.changes.iter().any(|change| change.action == Action::Delete);
    if !has_deleted || !changed.text.contains("<<") {
        return None;
    }
    let after = before.read_again(&changed.text);
    // then the alias brings the key, and not a merge key
    let is_own = |document, path: &Path| {
        let around = path
            .split_last()
            .and_then(|(around, _)| after.find(document, &around).ok());
        around.is_some_and(|around| after.node(around.value).kind == Kind::Map && around.alias.is_none())
    };
    // the numbers of the other items have changed then
    let is_moved = |change: &&Change| !matches!(change.action, Action::Replace(_));
    let around = |change: &Change| Some((change.document, change.path.split_last()?.0));
    let is_list = |(document, path): &(usize, Path)| {
        let found = after.find(*document, path);
        found.is_ok_and(|found| after.node(found.value).kind == Kind::List)
    };
    let moved = changed.changes.iter().filter(is_moved).filter_map(around);
    let lists: HashSet<_> = moved.filter(is_list).collect();
    let is_in_list = |(document, path): &(usize, Path)| {
        let mut lists = lists.iter().filter(|(other, _)| other == document);
        lists.any(|(_, list)| path.steps().starts_with(list.steps()))
    };
    let mut deleted = Vec::new();
    for change in &changed.changes {
        let place = (change.document, change.path.clone());
        if change.action == Action::Delete
            && is_own(place.0, &place.1)
            && !is_in_list(&place)
            && !deleted.contains(&place)
        {
            deleted.push(place);
        }
    }
    still_there(&after, deleted.iter())
}

/// For the operations themselves in place of a file.
fn patch_as_word(call: &Call, patch: &str) -> Failure {
    let command = suggested(format!(
        "{} | {}",
        print_command(patch),
        call.corrected(patch, STANDARD_INPUT)
    ));
    Failure::wrong_use("PATCH is a file, or - for standard input").tip(format!("did you mean {command}"))
}

/// The command that shows the value of a test that failed, if the file has the same one.
fn show_value(source: &Source, tree: &Tree, document: usize, problem: &Problem) -> Option<String> {
    let (_, message) = problem.message.split_once(" of the patch: ")?;
    let path = message.strip_suffix(" has another value than the test wants")?;
    let path = if path.starts_with('/') { path } else { "" };
    // an operation before the test can have added it
    tree.get(document, &path.parse().ok()?).ok()?;
    if source.name == STANDARD_INPUT {
        return None;
    }
    let words = [&source.name, path].map(shell_word).join(" ");
    let command = in_document(format!("{PROGRAM} get {words}"), tree, document);
    Some(format!("{command} shows the value"))
}
