//! `ymlio log`: the history of one value through git.

use super::{Entry, Group, json_format, option, path_word, switch, wants_json, yaml_file};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::history::{Change, ChangeKind, Layout, Request, history, to_json, to_text};
use crate::input::{STANDARD_INPUT, Source, explain};
use crate::output::{Ink, is_person_reading, plural, print_bytes, say, say_note};
use crate::places::{Choice, Named, Wanted};
use clap::Command;
use std::io::{Error, ErrorKind};
use ymlio_core::Problem;

pub(super) const ENTRY: Entry = Entry {
    name: "log",
    group: Some(Group::Find),
    line: "who changed a value, when and why, from git",
    summary: "Show the history of one value through git",
    text: "
Lists the commits that changed the value at PATH, or the values below it, the
newest one first. Commits that only sorted, indented or quoted in another way are
left out. It goes on if a key or the file had another name before, and if the
value came from another YAML file. These steps are guesses, and each one says so.

Without PATH, each value of the file is listed with its last change. With '' as
PATH, all changes of the whole file are listed, also what was removed.

The history is read with the program git. Nothing is changed.",
    usage: "FILE [PATH] [OPTIONS]\nFILE:LINE[:COLUMN] [OPTIONS]",
    examples: "
  ymlio log compose.yml services.web.image
  ymlio log compose.yml:4
  ymlio log compose.yml
  ymlio log compose.yml services --since '2 weeks ago' --patch",
    define,
    run,
};

fn define(command: Command) -> Command {
    let command = command
        .arg(yaml_file().help("The YAML file"))
        .arg(path_word())
        .arg(option("number", "N", "Only the newest N commits, without PATH N values").short('n'))
        .arg(option(
            "since",
            "TIME",
            "Only changes since then, such as 2026-08-01\nor \"2 weeks ago\"",
        ))
        .arg(switch("patch", "Show the lines of each change").short('p'))
        .arg(switch("comments", "List commits that only changed a comment too"))
        .arg(json_format("How to show the history"));
    Choice::flag(command)
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let named = Named::read(&word);
    if named.file == STANDARD_INPUT {
        return Err(Failure::wrong_use("standard input has no history, name a file"));
    }
    let has_json = wants_json(call)?;
    let choice = Choice::of(call)?;
    let path = call.value("path");
    let wanted = match (named.line, &path) {
        (None, None) => None,
        _ => Some(Wanted::of(call, &word, &named)?),
    };
    let mut request = Request {
        file: named.file.clone(),
        path,
        document: call.value("document"),
        since: call.value("since"),
        most: call.value("number").map(|number| read_number(&number)).transpose()?,
        has_comments: call.has("comments"),
        has_lines: call.has("patch"),
    };
    // a line and a JSON Pointer mean the same value here as in every other command
    if let Some(wanted) = wanted.as_ref().filter(|wanted| is_resolved_today(wanted)) {
        let source = Source::read(call, &named.file)?;
        let tree = source.tree()?;
        let (document, path) = choice.one(call, &source, &tree, wanted)?;
        if named.line.is_some() && tree.find(document, &path).is_err() {
            // a key is there twice, so only the line says which one is meant
            request.file = word.clone();
        } else {
            request.path = Some(path.to_string());
            request.document = Some((document + 1).to_string());
        }
    }
    let mut report = history(&request).map_err(|problem| wrong(call, &choice, &named, wanted.as_ref(), problem))?;
    if report.is_overview && request.since.is_some() {
        report.notes.extend(removed_values(call, &word, &request)?);
    }
    if has_json {
        print_bytes(to_json(&report).as_bytes())?;
        return Ok(Answer::Fine);
    }
    let layout = Layout {
        width: is_person_reading().then(width),
        has_colour: Ink::for_data().is_on(),
        has_lines: request.has_lines,
    };
    print_bytes(to_text(&report, &layout).as_bytes())?;
    if report.changes.is_empty() {
        say("nothing was changed in this time");
    }
    report.notes.iter().for_each(say_note);
    Ok(Answer::Fine)
}

/// The list without a path has only the values of today, and the one that somebody removed can be the reason for the question.
fn removed_values(call: &Call, word: &str, request: &Request) -> Result<Option<String>> {
    let everything = Request {
        path: Some(String::new()),
        most: None,
        has_lines: false,
        ..request.clone()
    };
    let report = history(&everything).map_err(Failure::from)?;
    let is_gone = |change: &&Change| change.kind == ChangeKind::Removed && change.to.is_none();
    let count = report.changes.iter().filter(is_gone).count();
    let verb = if count == 1 { "was" } else { "were" };
    let command = call.with_word_behind(word, "");
    let note = format!(
        "{} {verb} removed in this time, {command} shows it",
        plural(count, "value")
    );
    Ok((count > 0).then_some(note))
}

fn read_number(number: &str) -> Result<usize> {
    let wrong = || Failure::wrong_use(format!("--number is a number such as 5, not \"{number}\""));
    number.parse().map_err(|_| wrong())
}

fn is_resolved_today(wanted: &Wanted) -> bool {
    match wanted {
        Wanted::Line { .. } => true,
        Wanted::Path { typed, .. } => typed.starts_with('/'),
    }
}

/// The columns of the terminal.
fn width() -> usize {
    const LEAST: usize = 40;
    const USUAL: usize = 80;
    let asked = crossterm::terminal::size().ok().filter(|(columns, _)| *columns > 0);
    asked.map_or(USUAL, |(columns, _)| usize::from(columns)).max(LEAST)
}

/// The same words as in all other commands, if they fit.
fn wrong(call: &Call, choice: &Choice, named: &Named, wanted: Option<&Wanted>, problem: Problem) -> Failure {
    let typed = call.value("path").unwrap_or_default();
    let has_similar = |failure: &Failure| {
        let mut tips = failure.messages.iter().flat_map(|message| &message.tips);
        tips.any(|tip| tip.starts_with("did you mean"))
    };
    let similar = problem.hint.strip_prefix("did you mean ");
    match problem.code {
        "wrong-path" | "wrong-time" | "wrong-number" => return Failure::wrong_use(problem.message).tip(problem.hint),
        "merge-key" => {
            let tip = call.did_you_mean(&typed, similar.unwrap_or_default());
            return Failure::new(problem.message).tip(tip);
        }
        "no-such-file" => {
            let failure = explain(call, &named.file, &Error::from(ErrorKind::NotFound));
            return match similar {
                _ if has_similar(&failure) => failure,
                Some(several) if several.contains(" or ") => failure.only_tip(problem.hint),
                Some(similar) => failure.only_tip(call.did_you_mean(&named.file, similar)),
                None => failure.only_tip("check the name, git has never had such a file"),
            };
        }
        _ => {}
    }
    let is_about_path = problem.code.starts_with("no-such") || problem.code == "several-documents";
    let source = Source::read(call, &named.file).ok().filter(|_| is_about_path);
    if let (Some(source), Some(wanted)) = (source, wanted)
        && let Ok(tree) = source.tree()
    {
        let found = choice.one(call, &source, &tree, wanted).and_then(|(document, path)| {
            let found = tree.find(document, &path).map(drop);
            found.map_err(|problem| choice.explain(call, &source, &tree, wanted, problem))
        });
        if let Err(mut failure) = found {
            if let Some(message) = failure.messages.first_mut().filter(|_| problem.code == "no-such-key") {
                message.text.push_str(", and no older version has it");
            }
            return match similar {
                Some(similar) if !has_similar(&failure) => failure.only_tip(call.did_you_mean(&typed, similar)),
                _ => failure,
            };
        }
    }
    Failure::from(problem)
}
