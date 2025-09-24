//! `ymlio lint`: values that programs read differently than people.

use super::{Entry, Group, option};
use crate::broken::{Broken, Row, explain};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, json_of, read, shown_name};
use crate::output::{Colour, Ink, is_person_reading, plural, print_bytes, say, say_line, say_note, say_notes, some_of};
use crate::search::find_most_yaml;
use clap::{Arg, ArgAction, Command, ValueHint};
use std::collections::HashSet;
use ymlio_core::lint::{Checked, Finding, Format, Rule, github_notices, likely_text, lint_as, notes_about, value_text};
use ymlio_core::text::{self, on_one_line, visible};
use ymlio_core::{Json, Note, Problem, parse_named, parse_only_json};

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
A pattern such as '**/*.json' finds JSON files.
The exit code is 1 if something is found, so a build server can stop there.

A comment allows a value that is right as it is:

  # ymlio: ignore boolean-word        beside a line or above it: allowed there
  # ymlio: ignore file boolean-word   anywhere: allowed in the whole file

Templates (Helm, Jinja) only become YAML when they run, so not everything in them
is checked. Notes name the first line that is probably a mistake, values such as
no without quotes, and keys that appear twice. They do not change the exit code.
What is wrong without the template too, such as a merge conflict, is a finding.",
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
    command
        .arg(
            Arg::new("files")
                .value_name("FILE")
                .num_args(0..)
                .value_hint(ValueHint::AnyPath)
                .help("Files, folders or patterns, - is standard input"),
        )
        .arg(option(
            "format",
            "FORMAT",
            "How to show it: text, json, github or sarif",
        ))
        .arg(ignore())
        .arg(
            option(
                "exclude",
                "NAME,...",
                "Leave out files and folders with these names,\nalso patterns and paths such as charts/*/templates",
            )
            .action(ArgAction::Append)
            .value_delimiter(','),
        )
}

pub(super) fn ignore() -> Arg {
    option("ignore", "RULE,...", "Leave out the findings of these rules")
        .action(ArgAction::Append)
        .value_delimiter(',')
}

fn run(call: &Call) -> Result<Answer> {
    let words = call.values("files");
    if words.is_empty() {
        return Err(Failure::wrong_use("FILE is missing").tip("'ymlio lint .' checks everything in this folder"));
    }
    let format = format(call)?;
    let ignored = ignored(call)?;
    let mut failures = Vec::new();
    let names = names(call, &words, &mut failures);
    if names.is_empty() {
        Failure::all(failures)?;
        return Err(Failure::new("there are no .yml or .yaml files to look at")
            .tip("JSON files are only found with a pattern that ends with .json, such as '**/*.json'"));
    }
    let (mut checked, mut templates) = (Vec::new(), Vec::new());
    let mut about_templates = Vec::new();
    let (mut excerpts, mut broken, mut notes) = (Vec::new(), Vec::new(), Vec::new());
    for name in &names {
        let content = match read(call, name) {
            Ok(content) => content,
            Err(failure) => {
                failures.push(failure);
                continue;
            }
        };
        let json = json_of(name);
        let name = shown_name(name);
        let shown = on_one_line(name);
        let report = match lint_as(&content, json, &ignored) {
            Ok(report) => report,
            Err(problem) => {
                let place = problem
                    .place
                    .map(|place| format!("line {}: ", place.line))
                    .unwrap_or_default();
                let message = format!("{shown}: {place}{}", problem.message);
                failures.push(Failure::new(message).tip(problem.hint));
                continue;
            }
        };
        if let Some(place) = report.template {
            templates.push((shown.to_string(), place.line, report.unread.map(|place| place.line)));
            about_templates.push((shown.to_string(), checked.len()));
            notes.extend(report.notes.into_iter().map(|note| (shown.to_string(), note)));
            checked.push(Checked {
                name: name.replace('\\', "/"),
                findings: Vec::new(),
                likely: report.likely,
                values: report.values,
            });
            continue;
        }
        notes.extend(report.notes.into_iter().map(|note| (shown.to_string(), note)));
        let mistakes = report.findings.iter().filter(|finding| finding.rule == Rule::Syntax);
        let lines: Vec<usize> = mistakes.map(|finding| finding.place.line).collect();
        if !lines.is_empty() {
            let is_wanted = broken.len() < MOST_EXPLAINED;
            let text = text::decode(&content).ok().filter(|_| is_wanted);
            let explained = text.and_then(|text| {
                let as_json = || (json != Json::Lines).then(|| explain(&shown, &parse_only_json(text)))?;
                explain(&shown, &parse_named(name, text)).or_else(as_json)
            });
            broken.push(explained.and_then(|broken| beside_findings(broken, &lines)));
        }
        if format == Format::Text && is_person_reading() {
            excerpts.push(with_excerpts(
                &shown,
                &report.findings,
                &String::from_utf8_lossy(&content),
            ));
        }
        checked.push(Checked {
            name: name.replace('\\', "/"),
            findings: report.findings,
            likely: None,
            values: Vec::new(),
        });
    }
    say_templates(&templates);
    for (name, index) in &about_templates {
        if let Some(file) = checked.get(*index) {
            say_about_template(name, file, format);
        }
    }
    notes.iter().for_each(|(name, note)| say_notes(name, [note]));
    if excerpts.is_empty() {
        print_bytes(format.write(&checked).as_bytes())?;
    } else {
        print_bytes(excerpts.concat().as_bytes())?;
    }
    say_explanations(broken);
    Failure::all(failures)?;
    Ok(say_summary(&checked, names.len() - templates.len()))
}

fn format(call: &Call) -> Result<Format> {
    let Some(name) = call.value("format") else {
        return Ok(Format::default());
    };
    let mut formats = Format::ALL.into_iter();
    formats.find(|format| format.name() == name).ok_or_else(|| {
        let message = format!("--format is text, json, github or sarif, not \"{name}\"");
        call.unknown_word(message, &name, &Format::ALL.map(Format::name))
    })
}

pub(super) fn ignored(call: &Call) -> Result<Vec<Rule>> {
    let wrong = |problem: Problem| Failure::wrong_use(format!("--ignore: {}", problem.message)).tip(problem.hint);
    let names = call.values("ignore");
    names.iter().map(|name| name.trim().parse().map_err(wrong)).collect()
}

/// Each template with its first line that is no YAML yet, and the line from which on it cannot be read.
fn say_templates(templates: &[(String, usize, Option<usize>)]) {
    const MOST_SHOWN: usize = 3;
    if templates.len() <= MOST_SHOWN {
        for (name, line, unread) in templates {
            say_note(format!(
                "{name}: template, not everything is checked (line {line} only becomes YAML when the template runs)"
            ));
            if let Some(line) = unread {
                say_note(format!(
                    "{name}: ymlio cannot read this template from line {line} on, so its values are not checked"
                ));
            }
        }
        return;
    }
    let names: Vec<_> = templates.iter().map(|(name, ..)| name.clone()).collect();
    say_note(format!(
        "not everything is checked in {} templates, because they are not YAML before they have run: {}",
        templates.len(),
        some_of(&names, MOST_SHOWN)
    ));
}

fn say_about_template(name: &str, file: &Checked, format: Format) {
    const MOST_SHOWN: usize = 20;
    let hidden = if format == Format::GitHub {
        let notices = github_notices(file, MOST_SHOWN);
        notices.iter().for_each(say);
        notes_about(file).count() - notices.len()
    } else {
        if let Some(likely) = &file.likely {
            let (line, column) = (likely.place.line, likely.place.column);
            say_note(format!("{name}:{line}:{column}: {}", likely_text(likely)));
        }
        // the same note about many lines comes only once
        let mut shown = HashSet::new();
        let mut notes = Vec::new();
        for value in &file.values {
            let kind = (value.rule, value.message.as_str());
            if shown.contains(&kind) || shown.len() < MOST_SHOWN {
                shown.insert(kind);
                notes.push(Note::new(value_text(value)).at(value.place));
            }
        }
        say_notes(name, &notes);
        file.values.len() - notes.len()
    };
    if hidden > 0 {
        say_note(format!(
            "{name}: {}, shown when the ones above are corrected",
            plural(hidden, "more note")
        ));
    }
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

/// Every file once, sorted by name. What cannot be read is a failure, but the other files are still checked.
fn names(call: &Call, words: &[String], failures: &mut Vec<Failure>) -> Vec<String> {
    let mut names = Vec::new();
    let excluded: Vec<String> = call.values("exclude").iter().map(|name| name.trim().into()).collect();
    for word in words {
        if word == STANDARD_INPUT {
            names.push(word.clone());
            continue;
        }
        let found = find_most_yaml(call, word, &excluded, failures);
        names.extend(found.into_iter().map(|file| file.place));
    }
    names.sort();
    names.dedup();
    names
}

fn say_summary(checked: &[Checked], count: usize) -> Answer {
    let findings: usize = checked.iter().map(|file| file.findings.len()).sum();
    if findings == 0 {
        say(format!("no findings in {}", plural(count, "file")));
        return Answer::Fine;
    }
    let with_findings = checked.iter().filter(|file| !file.findings.is_empty()).count();
    let place = if with_findings < count {
        format!("{with_findings} of {}", plural(count, "file"))
    } else {
        plural(with_findings, "file")
    };
    say(format!("{} in {place}", plural(findings, "finding")));
    Answer::Different
}

/// The findings with their lines, for a person at a terminal.
fn with_excerpts(name: &str, findings: &[Finding], text: &str) -> String {
    const LONGEST: usize = 100;
    let ink = Ink::for_data();
    let lines: Vec<&str> = text.lines().collect();
    let mut shown = String::new();
    for finding in findings {
        let (line, column) = (finding.place.line, finding.place.column);
        let place = format!("{}:{line}:{column}:", visible(name));
        let message = format!("{} {}", finding.message, finding.fix);
        shown.push_str(&format!(
            "{} {} ({})\n",
            ink.paint(Colour::Heading, &place),
            visible(&message).replace('\n', "\\n"),
            finding.rule
        ));
        let content = lines.get(line - 1).copied().unwrap_or_default();
        if content.chars().count() > LONGEST || visible(content) != content || content.contains('\t') {
            continue;
        }
        let length = if finding.end.line == line {
            finding.end.column.saturating_sub(column).max(1)
        } else {
            1
        };
        let number = format!("{line:>5} | ");
        let space = " ".repeat(column - 1);
        shown.push_str(&format!("{}{content}\n", ink.paint(Colour::Grey, &number)));
        shown.push_str(&format!(
            "{}{space}{}\n",
            ink.paint(Colour::Grey, "      | "),
            ink.paint(Colour::Yellow, &"^".repeat(length))
        ));
    }
    shown
}
