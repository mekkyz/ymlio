//! `ymlio lint`: values that programs read differently than people.

use super::findings::{findings_arguments, format, ignored, names, say_summary, with_excerpts, wrong_comment};
use super::many::is_several;
use super::{Entry, Group, dry_run, option};
use crate::broken::{Broken, Row, as_lint_reads, choices, explain, explain_written, is_conflict, is_safe};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, Source, json_of, read, settle, shown_name};
use crate::output::{Ink, is_person_reading, plural, print_bytes, say, say_line, say_note, say_notes, some_of};
use crate::writing::save;
use clap::Command;
use std::collections::HashSet;
use ymlio_core::lint::{
    Checked, Format, Rule, github_notices, likely_text, lint_as, lint_settings, lint_toml, notes_about, value_text,
};
use ymlio_core::text::{self, on_one_line};
use ymlio_core::{Json, Note, Settings, is_toml_name, parse_named, parse_only_json, parse_toml, reads_as_toml};

pub(super) const ENTRY: Entry = Entry {
    name: "lint",
    group: Some(Group::Find),
    line: "mistakes, and values that programs read differently than people",
    summary: "Find mistakes, and values that programs read differently than people",
    text: "
If a file cannot be read, the line, the reason and a possible repair are shown.
The repair is a guess, so only --repair writes it, for one file and before it is
checked. 'ymlio FILE' opens the file at the mistake, and the key r repairs it.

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
What is wrong without the template too, such as a merge conflict, is a finding.

A .toml file is checked as TOML if you name it or a pattern such as *.toml. In a
.env or .ini file, a name that is there twice is found, and a line without a name.",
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
        .arg(
            option("repair", "NUMBER", "Write the possible repair, =2 for the second one")
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value("1"),
        )
        .arg(dry_run("With --repair: only show it, write nothing"))
}

fn run(call: &Call) -> Result<Answer> {
    let words = call.values("files");
    if words.is_empty() {
        return Err(Failure::wrong_use("FILE is missing").tip("'ymlio lint .' checks everything in this folder"));
    }
    let format = format(call)?;
    let ignored = ignored::<Rule>(call)?;
    if let Some(number) = call.value("repair") {
        match words.as_slice() {
            [name] if name != STANDARD_INPUT && !is_several(name) => {
                // without a repair, the possible one is shown in any case
                if !call.has("dry-run") {
                    repair(call, name, &number)?;
                }
            }
            _ => {
                return Err(Failure::wrong_use(
                    "--repair is for one file, so that you can look at the change",
                ));
            }
        }
    }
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
        let text = text::decode(&content).ok();
        let is_toml = text.map_or_else(|| is_toml_name(name), |text| reads_as_toml(name, text));
        let settings = text.map_or_else(|| Settings::of_name(name), |text| Settings::of(name, text));
        let linted = if is_toml {
            lint_toml(&content, &ignored)
        } else if let Some(settings) = settings {
            lint_settings(&content, settings, &ignored)
        } else {
            lint_as(&content, json, &ignored)
        };
        let report = match linted {
            Ok(report) => report,
            Err(problem) => {
                failures.push(wrong_comment(&shown, problem));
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
        if !lines.is_empty() && !is_toml && settings.is_none() {
            let is_wanted = broken.len() < MOST_EXPLAINED;
            let explained = text.filter(|_| is_wanted).and_then(|text| {
                let as_json = || (json != Json::Lines).then(|| explain(&shown, &parse_only_json(text)))?;
                explain(&shown, &parse_named(name, text)).or_else(as_json)
            });
            broken.push(explained.and_then(|broken| beside_findings(broken, &lines)));
        }
        // a line of a file such as .env can have a password in it
        let has_passwords = settings.is_some_and(Settings::has_passwords);
        if format == Format::Text && is_person_reading() && !has_passwords {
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
    Ok(say_summary(&checked, names.len() - templates.len(), ""))
}

/// Writes a repair and shows it. The rest of the command looks at the file after that.
fn repair(call: &Call, name: &str, number: &str) -> Result<()> {
    let is_number = |number: &usize| *number > 0;
    let number = number.parse().ok().filter(is_number).ok_or_else(|| {
        let message = format!("--repair={number} is no number of a repair");
        Failure::wrong_use(message).tip("--repair writes the first one, and --repair=2 the second one")
    })?;
    settle(name)?;
    let source = Source::read(call, name)?;
    let json = json_of(name);
    if let Some(settings) = Settings::of(name, &source.text) {
        let language = settings.language();
        say_note(format!(
            "{name}: no repair is known for {language}, nothing was written"
        ));
        return Ok(());
    }
    let tree = if reads_as_toml(name, &source.text) {
        parse_toml(&source.text)
    } else {
        as_lint_reads(&source.text, json)
    };
    if tree.problems().is_empty() {
        say_note(format!("{name} can be read, so there is nothing to repair"));
        return Ok(());
    }
    let mut choices = choices(&tree);
    let is_known = !choices.is_empty();
    if is_known && number > choices.len() {
        let count = plural(choices.len(), "possible repair");
        return Err(Failure::new(format!("only {count} known, nothing was written")).in_file(name));
    }
    let best = is_known.then(|| choices.swap_remove(number - 1));
    let best = best.filter(|best| !is_conflict(&tree) && is_safe(&tree, best, json));
    let (Some(best), Some(written)) = (best, explain_written(name, &tree, number - 1)) else {
        let reason = if is_conflict(&tree) {
            "one side of a merge conflict would be lost, so choose one yourself"
        } else if is_known {
            "the possible repair could change a comment or leave a mistake"
        } else {
            "no repair is known"
        };
        say_note(format!("{name}: {reason}, nothing was written"));
        return Ok(());
    };
    say_explanations(vec![Some(written)]);
    save(name, &source.text, &best.text)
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
