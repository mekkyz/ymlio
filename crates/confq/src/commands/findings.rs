//! What `lint` and `validate` have in common: their words, and how they show findings.

use super::{language, option};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::input::STANDARD_INPUT;
use crate::output::{Colour, Ink, plural, say};
use crate::search::find_most_yaml;
use clap::{Arg, ArgAction, Command, ValueHint};
use confq_core::Problem;
use confq_core::lint::{AnyRule, Checked, Finding, Format};
use confq_core::text::visible;
use std::str::FromStr;

pub(super) fn findings_arguments(command: Command) -> Command {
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
            "How to show it: text, json, github, gitlab or sarif",
        ))
        .arg(language())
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

pub(super) fn format(call: &Call) -> Result<Format> {
    let Some(name) = call.value("format") else {
        return Ok(Format::default());
    };
    let mut formats = Format::ALL.into_iter();
    formats.find(|format| format.name() == name).ok_or_else(|| {
        let message = format!("--format is text, json, github, gitlab or sarif, not \"{name}\"");
        call.unknown_word(message, &name, &Format::ALL.map(Format::name))
    })
}

/// The rules behind `--ignore`.
pub(super) fn ignored<Rule: FromStr<Err = Problem>>(call: &Call) -> Result<Vec<Rule>> {
    let wrong = |problem: Problem| Failure::wrong_use(format!("--ignore: {}", problem.message)).tip(problem.hint);
    let names = call.values("ignore");
    names.iter().map(|name| name.trim().parse().map_err(wrong)).collect()
}

/// Every file once, sorted by name. What cannot be read is a failure, but the other files are still checked.
pub(super) fn names(call: &Call, words: &[String], has_markdown: bool, failures: &mut Vec<Failure>) -> Vec<String> {
    let mut names = Vec::new();
    let excluded: Vec<String> = call.values("exclude").iter().map(|name| name.trim().into()).collect();
    for word in words {
        if word == STANDARD_INPUT {
            names.push(word.clone());
            continue;
        }
        let found = find_most_yaml(call, word, &excluded, has_markdown, failures);
        names.extend(found.into_iter().map(|file| file.place));
    }
    names.sort();
    names.dedup();
    names
}

/// For a comment such as `# confq: ignore` with a wrong name behind it.
pub(super) fn wrong_comment(name: &str, problem: Problem) -> Failure {
    let line = problem.place.map(|place| format!("line {}: ", place.line));
    let message = format!("{name}: {}{}", line.unwrap_or_default(), problem.message);
    Failure::new(message).tip(problem.hint)
}

/// `how` can say what the files were compared with.
pub(super) fn say_summary<Rule: AnyRule>(checked: &[Checked<Rule>], count: usize, how: &str) -> Answer {
    let findings: usize = checked.iter().map(|file| file.findings.len()).sum();
    if findings == 0 {
        say(format!("no findings in {}{how}", plural(count, "file")));
        return Answer::Fine;
    }
    let with_findings = checked.iter().filter(|file| !file.findings.is_empty()).count();
    let place = if with_findings < count {
        format!("{with_findings} of {}", plural(count, "file"))
    } else {
        plural(with_findings, "file")
    };
    say(format!("{} in {place}{how}", plural(findings, "finding")));
    Answer::Different
}

/// The findings with their lines, for a person at a terminal.
pub(super) fn with_excerpts<Rule: AnyRule>(name: &str, findings: &[Finding<Rule>], text: &str) -> String {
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
