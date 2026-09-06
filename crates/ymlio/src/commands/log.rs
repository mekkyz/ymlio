//! `ymlio log`: the history of one value through git.

use super::{Entry, Group, NO_VALUES, json_format, no_values, option, path_word, switch, wants_json, yaml_file};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::history::{Layout, Report, Request, has_key_number, history, to_json, to_text};
use crate::input::{STANDARD_INPUT, Source, explain, needs_whole};
use crate::language::is_markdown_name;
use crate::output::{Ink, is_person_reading, plural, print_bytes, say, say_note, some_of};
use crate::places::{Choice, Named, Wanted, document_names, has_value, with_quotes_for};
use clap::Command;
use std::io::{Error, ErrorKind};
use std::time::{SystemTime, UNIX_EPOCH};
use ymlio_core::text::excerpt;
use ymlio_core::{Problem, Settings, Tree};

pub(super) const ENTRY: Entry = Entry {
    name: "log",
    group: Some(Group::Find),
    line: "who changed a value, when and why, from git",
    summary: "Show the history of one value through git",
    text: "
Lists the commits that changed the value at PATH, or the values below it, the
newest one first. Commits that only sorted or formatted the file are left out.
It goes on if a key or the file had another name before, and if the value came
from another YAML file. These steps are guesses, and each one says so.

Without PATH, each value of the file is listed with its last change. A value
that was removed is not in this list. With '' as PATH, every change of the whole
file is listed.

A .toml file is read as TOML. If it was a YAML file before, its older versions
are read as YAML. For a .env file, no value is shown, only its name. INI and HCL
work too.

The history is read with the program git. Nothing is changed.",
    usage: "FILE [PATH] [OPTIONS]\nFILE:LINE[:COLUMN] [OPTIONS]",
    examples: "
  ymlio log compose.yml services.web.image
  ymlio log compose.yml:3 --patch   # the value on line 3
  ymlio log compose.yml   # every value with its last change
  ymlio log compose.yml services --since '2 weeks ago'
  ymlio log Cargo.toml dependencies   # which versions were changed
  ymlio log compose.yml '' --since yesterday   # every change of the file",
    define,
    run,
};

fn define(command: Command) -> Command {
    let command = command
        .arg(yaml_file().help("The YAML, TOML, .env or INI file"))
        .arg(path_word())
        .arg(option("number", "N", "The newest N commits, or N values without PATH").short('n'))
        .arg(option(
            "since",
            "TIME",
            "Only changes since then, such as 2026-08-01\nor \"2 weeks ago\"",
        ))
        .arg(switch("patch", "Show the lines of each change").short('p'))
        .arg(switch("comments", "List commits that only changed a comment too"))
        .arg(no_values())
        .arg(json_format("How to show the history"));
    Choice::flag(command)
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let named = Named::read(&word);
    if named.file == STANDARD_INPUT {
        return Err(Failure::wrong_use("standard input has no history, name a file"));
    }
    let (has_json, hides_values) = (wants_json(call)?, call.has(NO_VALUES));
    if hides_values && call.has("patch") {
        return Err(Failure::wrong_use(
            "--patch shows the lines with the values, so it does not go with --no-values",
        ));
    }
    let choice = Choice::of(call)?;
    let path = call.value("path").map(|path| with_quotes_for(&named.file, &path));
    let wanted = match (named.line, &path) {
        (None, None) => None,
        (None, Some(path)) if has_key_number(path) => None,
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
        hides_values,
    };
    // looked up in the file of today, so that they mean the same as in every other command
    let in_sections = Settings::of_name(&named.file).is_some();
    if let Some(wanted) = wanted.as_ref().filter(|_| in_sections && named.line.is_none())
        && let Ok(source) = Source::read(call, &named.file)
        && let Ok(tree) = source.any_tree()
        && let Ok((_, path)) = choice.one(call, &source, &tree, wanted)
    {
        // s.t.log.level can be a key with a dot, and a removed one stays as it is typed
        request.path = Some(path.to_string());
    } else if let Some(wanted) = wanted.as_ref().filter(|wanted| is_resolved_today(wanted)) {
        let source = Source::read(call, &named.file)?;
        let tree = source.any_tree();
        let tree = tree.map_err(|failure| source.or_needs_whole(failure, &call.command()))?;
        let (document, path) = choice.one(call, &source, &tree, wanted)?;
        if named.line.is_some() && tree.find(document, &path).is_err() {
            // the key appears twice, so only the line is exact
            request.file = word.clone();
        } else {
            request.path = Some(path.to_string());
            request.document = Some((document + 1).to_string());
        }
    }
    let mut report = history(&request).map_err(|problem| wrong(call, &choice, &named, wanted.as_ref(), problem))?;
    let time = explain_time(call, &report);
    let removed = explain_removed(call, &report);
    report.notes.extend(time.into_iter().chain(removed));
    if request.has_lines && report.has_hidden_values() {
        let message = "the lines of this file are not shown, because they can have passwords in them";
        report.notes.push(message.into());
    }
    if has_json {
        print_bytes(to_json(&report).as_bytes())?;
        return Ok(Answer::Fine);
    }
    let layout = Layout {
        width: is_person_reading().then(width),
        has_colour: Ink::for_data().is_on(),
        has_lines: request.has_lines,
        now: now(),
    };
    print_bytes(to_text(&report, &layout).as_bytes())?;
    if report.changes.is_empty() {
        say("nothing was changed in this time");
    }
    report.notes.iter().for_each(say_note);
    Ok(Answer::Fine)
}

/// Git takes nearly every text as a time.
fn explain_time(call: &Call, report: &Report) -> Option<String> {
    let (time, typed) = report.unclear_time.as_ref().zip(call.value("since"))?;
    let commit = time.committed.as_ref().map(|date| {
        let right = call.did_you_mean_flag(("--since", &typed), &["--since", date]);
        format!(", {} starts at this commit", right.trim_start_matches("did you mean "))
    });
    let (typed, read_as) = (excerpt(&typed), &time.read_as);
    Some(format!(
        "--since {typed} is read as {read_as}{}",
        commit.unwrap_or_default()
    ))
}

fn explain_removed(call: &Call, report: &Report) -> Option<String> {
    let (verb, them) = if report.removed == 1 {
        ("was", "it")
    } else {
        ("were", "them")
    };
    let values = plural(report.removed, "value");
    let everything = call.with("''");
    (report.removed > 0).then(|| format!("{values} {verb} removed in this time, {everything} shows {them}"))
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

/// Seconds since 1970.
fn now() -> Option<i64> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(now.as_secs()).ok()
}

fn width() -> usize {
    const LEAST: usize = 40;
    const USUAL: usize = 80;
    let asked = crossterm::terminal::size().ok().filter(|(columns, _)| *columns > 0);
    asked.map_or(USUAL, |(columns, _)| usize::from(columns)).max(LEAST)
}

/// The command for the only other document that has the path, or the names of all that have it.
fn in_other_documents(call: &Call, tree: &Tree, wanted: &Wanted) -> Option<String> {
    const MOST_SHOWN: usize = 5;
    let address = wanted.address()?;
    let names = document_names(tree).into_iter().enumerate();
    let has_path = |number: usize| has_value(tree, number, address).unwrap_or_default();
    let names: Vec<String> = names
        .filter(|(number, _)| has_path(*number))
        .map(|(_, name)| name)
        .collect();
    match names.as_slice() {
        [] => None,
        [name] => Some(call.did_you_mean_flag(("--document", &call.value("document")?), &["--document", name])),
        _ => Some(format!("these documents have it: {}", some_of(&names, MOST_SHOWN))),
    }
}

/// Explains a problem in the same words as the other commands, if possible.
fn wrong(call: &Call, choice: &Choice, named: &Named, wanted: Option<&Wanted>, problem: Problem) -> Failure {
    let typed = call.value("path").unwrap_or_default();
    let has_similar = |failure: &Failure| {
        let mut tips = failure.messages.iter().flat_map(|message| &message.tips);
        tips.any(|tip| tip.starts_with("did you mean"))
    };
    let similar = problem.hint.strip_prefix("did you mean ");
    match problem.code {
        "wrong-path" | "wrong-time" | "wrong-number" => return Failure::wrong_use(problem.message).tip(problem.hint),
        "unreadable" if is_markdown_name(&named.file) => {
            return needs_whole(&call.command(), &named.file).in_file(&named.file);
        }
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
        && let Ok(tree) = source.any_tree()
    {
        let found = choice.one(call, &source, &tree, wanted).and_then(|(document, path)| {
            let found = tree.find(document, &path).map(drop);
            found.map_err(|problem| choice.explain(call, &source, &tree, wanted, problem))
        });
        if let Err(mut failure) = found {
            if let Some(message) = failure.messages.first_mut().filter(|_| problem.code == "no-such-key") {
                message.text.push_str(", and no older version has it");
            }
            if similar == Some(typed.as_str()) {
                return failure.only_tip(in_other_documents(call, &tree, wanted).unwrap_or_default());
            }
            return match similar {
                Some(similar) if !has_similar(&failure) => failure.only_tip(call.did_you_mean(&typed, similar)),
                _ => failure,
            };
        }
    }
    Failure::from(problem)
}
