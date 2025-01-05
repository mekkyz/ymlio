//! `ymlio lint`: values that programs read differently than people.

use super::findings::{findings_arguments, format, ignored, names, say_summary, with_excerpts};
use super::{Entry, Group};
use crate::broken::{Broken, Row, explain};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::input::{read, shown_name};
use crate::output::{Ink, is_person_reading, plural, print_bytes, say, say_line, say_note, say_notes, some_of};
use clap::Command;
use ymlio_core::lint::{Checked, Format, Rule, lint};
use ymlio_core::{parse, text};

pub(super) const ENTRY: Entry = Entry {
    name: "lint",
    group: Some(Group::Find),
    line: "mistakes, and values that programs read differently than people",
    summary: "Find mistakes, and values that programs read differently than people",
    text: "
If a file cannot be read, the line, the reason and a possible repair are shown.
The repair is a guess, so it is not written here. 'ymlio FILE' opens the file at
the mistake, and the key r makes the repair there.

In all other files it finds values that programs read differently than people:
words such as no and on without quotes, versions such as 1.10 that become 1.1,
numbers with a zero at the start, times that become numbers, keys that appear
twice, aliases without an anchor and invisible characters. Each finding says
what happens and how to fix it.

If you name a folder, all .yml and .yaml files in it and below it are checked.
The exit code is 1 if something is found, so a build server can stop there.

A comment allows a value that is right as it is:

  # ymlio: ignore boolean-word        beside a line or above it: allowed there
  # ymlio: ignore file boolean-word   anywhere: allowed in the whole file

Templates (Helm, Jinja) only become YAML when they run, so they are named and
only checked for a merge conflict.",
    usage: "FILE... [OPTIONS]",
    examples: "
  ymlio lint compose.yml
  ymlio lint .   # all files in this folder and below it
  ymlio lint --ignore boolean-word,lost-zero compose.yml
  ymlio lint --exclude vendor,node_modules .
  ymlio lint --format github .   # notes at the lines of a pull request
  ymlio lint --format sarif . > lint.sarif || true
  helm template . | ymlio lint -",
    define,
    run,
};

fn define(command: Command) -> Command {
    findings_arguments(command)
}

fn run(call: &Call) -> Result<Answer> {
    let words = call.values("files");
    if words.is_empty() {
        return Err(Failure::wrong_use("FILE is missing").tip("'ymlio lint .' checks everything in this folder"));
    }
    let format = format(call)?;
    let ignored = ignored::<Rule>(call)?;
    let mut failures = Vec::new();
    let names = names(call, &words, &mut failures);
    if names.is_empty() {
        Failure::all(failures)?;
        return Err(Failure::new("there are no .yml or .yaml files to look at"));
    }
    let (mut checked, mut templates) = (Vec::new(), Vec::new());
    let (mut excerpts, mut broken, mut notes) = (Vec::new(), Vec::new(), Vec::new());
    for name in &names {
        let content = match read(call, name) {
            Ok(content) => content,
            Err(failure) => {
                failures.push(failure);
                continue;
            }
        };
        let name = shown_name(name);
        let report = match lint(&content, &ignored) {
            Ok(report) => report,
            Err(problem) => {
                let place = problem
                    .place
                    .map(|place| format!("line {}: ", place.line))
                    .unwrap_or_default();
                let message = format!("{name}: {place}{}", problem.message);
                failures.push(Failure::new(message).tip(problem.hint));
                continue;
            }
        };
        if let Some(place) = report.template {
            templates.push((name.to_string(), place.line));
            continue;
        }
        notes.extend(report.notes.into_iter().map(|note| (name.to_string(), note)));
        let mistakes = report.findings.iter().filter(|finding| finding.rule == Rule::Syntax);
        let lines: Vec<usize> = mistakes.map(|finding| finding.place.line).collect();
        if !lines.is_empty() {
            let is_wanted = broken.len() < MOST_EXPLAINED;
            let text = text::decode(&content).ok().filter(|_| is_wanted);
            let explained = text.and_then(|text| explain(name, &parse(text)));
            broken.push(explained.and_then(|broken| beside_findings(broken, &lines)));
        }
        if format == Format::Text && is_person_reading() {
            excerpts.push(with_excerpts(
                name,
                &report.findings,
                &String::from_utf8_lossy(&content),
            ));
        }
        checked.push(Checked {
            name: name.replace('\\', "/"),
            findings: report.findings,
        });
    }
    say_templates(&templates);
    notes.iter().for_each(|(name, note)| say_notes(name, [note]));
    if excerpts.is_empty() {
        print_bytes(format.write(&checked).as_bytes())?;
    } else {
        print_bytes(excerpts.concat().as_bytes())?;
    }
    say_explanations(broken);
    Failure::all(failures)?;
    Ok(say_summary(&checked, names.len() - templates.len(), ""))
}

fn say_templates(templates: &[(String, usize)]) {
    const MOST_SHOWN: usize = 3;
    if templates.len() <= MOST_SHOWN {
        for (name, line) in templates {
            say_note(format!(
                "{name}: template, not checked (line {line} only becomes YAML when the template runs)"
            ));
        }
        return;
    }
    let names: Vec<_> = templates.iter().map(|(name, _)| name.clone()).collect();
    say_note(format!(
        "{} templates are not checked, because they are not YAML before they have run: {}",
        templates.len(),
        some_of(&names, MOST_SHOWN)
    ));
}

/// Looking for a repair takes a moment for each file.
const MOST_EXPLAINED: usize = 10;

/// The part of an explanation that the findings in these lines do not say. `None` if there is nothing more.
fn beside_findings(mut broken: Broken, lines: &[usize]) -> Option<Broken> {
    broken.rows.retain(|row| !matches!(row, Row::Tip(_) | Row::Stop(_)));
    if lines.contains(&broken.line) {
        let is_sentence = matches!(broken.rows.first(), Some(Row::Text(_)));
        let Some(Row::Text(first)) = is_sentence.then(|| broken.rows.remove(0)) else {
            return None;
        };
        broken.message = format!("{}: {first}", broken.place);
    }
    Some(broken)
}

fn say_explanations(broken: Vec<Option<Broken>>) {
    let hidden = broken.len().saturating_sub(MOST_EXPLAINED);
    for broken in broken.into_iter().flatten() {
        say(&broken.message);
        let explained = Failure::from(broken);
        let lines = explained
            .messages
            .iter()
            .flat_map(|message| message.lines(Ink::for_messages()));
        lines.for_each(|line| say_line(&line));
        say("");
    }
    if hidden > 0 {
        let files = plural(hidden, "more broken file");
        say(format!(
            "{files} without an explanation here, 'ymlio lint FILE' gives it"
        ));
    }
}
