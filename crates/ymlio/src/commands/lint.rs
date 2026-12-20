//! `ymlio lint`: values that programs read in another way than people.

use super::{Entry, Group, option};
use crate::broken::{Broken, Row, explain};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, read, shown_name};
use crate::output::{Colour, Ink, is_person_reading, plural, print_bytes, say, say_line, say_note, some_of};
use crate::search::{exclude, find_yaml};
use clap::{Arg, ArgAction, Command, ValueHint};
use ymlio_core::lint::{Checked, Finding, Format, Rule, lint};
use ymlio_core::text::{self, visible};
use ymlio_core::{Problem, parse};

pub(super) const ENTRY: Entry = Entry {
    name: "lint",
    group: Some(Group::Find),
    line: "values that programs read in another way than people",
    summary: "Find values that programs read in another way than people",
    text: "
Finds traps: words such as no and on without quotes, versions such as 1.10 that
become 1.1, numbers with a zero at the start, times that become numbers, keys
that are there twice, aliases without an anchor and invisible characters.

Each finding has its line and column, says what happens and how to fix it.
Nothing is changed. A folder stands for all .yml and .yaml files in it. The exit
code is 1 if there is a finding.

  # ymlio: ignore boolean-word        beside a line or above it: allowed there
  # ymlio: ignore file boolean-word   anywhere: allowed in the whole file

Templates (Helm, Jinja) are no YAML before the template has run, so they are
named and not checked.

If a file cannot be read, a possible repair is shown, as in every other command.
It is never written by itself: in real questions from the web it was at the right
place in about 8 of 10 cases, and exactly what was meant in about 6 of 10.",
    usage: "FILE... [OPTIONS]",
    examples: "
  ymlio lint compose.yml
  ymlio lint conf k8s
  ymlio lint --format github .        notes at the lines of a pull request
  ymlio lint --format sarif . > lint.sarif || true
  ymlio lint --ignore boolean-word,lost-zero conf
  ymlio lint --exclude vendor,node_modules .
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
        .arg(option("format", "FORMAT", "text, json, github or sarif"))
        .arg(
            option("ignore", "RULE,...", "Leave out the findings of these rules")
                .action(ArgAction::Append)
                .value_delimiter(','),
        )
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

fn run(call: &Call) -> Result<Answer> {
    let words = call.values("files");
    if words.is_empty() {
        return Err(Failure::wrong_use("FILE is missing").tip("'ymlio lint .' checks everything in this folder"));
    }
    let format = match call.value("format") {
        Some(name) => Format::ALL
            .into_iter()
            .find(|format| format.name() == name)
            .ok_or_else(|| {
                let message = format!("--format is text, json, github or sarif, not \"{name}\"");
                call.unknown_word(message, &name, &Format::ALL.map(Format::name))
            })?,
        None => Format::default(),
    };
    let wrong_rule = |problem: Problem| Failure::wrong_use(format!("--ignore: {}", problem.message)).tip(problem.hint);
    let ignored = call.values("ignore");
    let ignored: Vec<Rule> = ignored
        .iter()
        .map(|name| name.trim().parse().map_err(wrong_rule))
        .collect::<Result<_>>()?;
    let mut failures = Vec::new();
    let names = names(call, &words, &mut failures);
    if names.is_empty() {
        Failure::all(failures)?;
        return Err(Failure::new("there are no .yml or .yaml files to look at"));
    }
    let (mut checked, mut templates) = (Vec::new(), Vec::new());
    let (mut excerpts, mut broken) = (Vec::new(), Vec::new());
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
    if excerpts.is_empty() {
        print_bytes(format.write(&checked).as_bytes())?;
    } else {
        print_bytes(excerpts.concat().as_bytes())?;
    }
    say_explanations(broken);
    Failure::all(failures)?;
    Ok(say_summary(&checked, names.len() - templates.len()))
}

fn say_templates(templates: &[(String, usize)]) {
    const MOST_SHOWN: usize = 3;
    if templates.len() <= MOST_SHOWN {
        for (name, line) in templates {
            say_note(format!(
                "{name}: template, not checked (line {line} is no YAML before the template has run)"
            ));
        }
        return;
    }
    let names: Vec<_> = templates.iter().map(|(name, _)| name.clone()).collect();
    say_note(format!(
        "{} templates are not checked, because they are no YAML before they have run: {}",
        templates.len(),
        some_of(&names, MOST_SHOWN)
    ));
}

/// So many broken files are explained, because each one takes a moment.
const MOST_EXPLAINED: usize = 10;

/// What an explanation says more than the findings in these lines: the cause only if it stands in another line, and the
/// possible repair. `None` if the findings say everything.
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

/// The cause and a possible repair of each broken file, for people.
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

/// Every file only once, sorted by name. What cannot be found is an error at the end, so that the rest is checked.
fn names(call: &Call, words: &[String], failures: &mut Vec<Failure>) -> Vec<String> {
    let mut names = Vec::new();
    for word in words {
        if word == STANDARD_INPUT {
            names.push(word.clone());
            continue;
        }
        match find_yaml(call, word) {
            Ok(mut found) => {
                exclude(&mut found, &call.values("exclude"));
                names.extend(found.into_iter().map(|file| file.place));
            }
            Err(failure) => failures.push(failure),
        }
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

/// The findings with the lines they are about, for a person at a terminal.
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
