//! `confq lint`: values that programs read differently than people.

use super::findings::{findings_arguments, format, ignored, names, say_summary, with_excerpts, wrong_comment};
use super::many::{is_several, say_without_yaml};
use super::{Entry, Group, dry_run, option, repairs};
use crate::broken::{Broken, Row, as_lint_reads, choices, explain, explain_written, is_conflict, is_safe};
use crate::command_line::{Call, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::input::{
    NO_END, ONLY_BY_PATTERN, STANDARD_INPUT, Source, language_of, note_language, read, settle, shown_name,
};
use crate::language::{is_markdown_name, parse_named};
use crate::output::{Ink, is_person_reading, plural, print_bytes, say, say_line, say_note, say_notes, some_of};
use crate::search::{is_markdown_pattern, tip_for_hcl, tip_for_toml};
use crate::writing::save;
use clap::Command;
use confq_core::lint::{
    Checked, Format, Report, Rule, github_notices, likely_text, lint_as, lint_in, notes_about, text_to_mark, value_text,
};
use confq_core::markdown::{Top, top};
use confq_core::program::PROGRAM;
use confq_core::text::{self, on_one_line};
use confq_core::{Json, Language, Note, Settings, parse_as, parse_only_json};
use std::collections::HashSet;

pub(super) const ENTRY: Entry = Entry {
    name: "lint",
    group: Some(Group::Find),
    line: "mistakes, and values that programs read differently than people",
    summary: "Find mistakes, and values that programs read differently than people",
    text: "
If a file cannot be read, the line and the reason are shown, and for YAML and JSON a
possible repair. It is a guess, so only --repair writes it, for one file and before
it is checked. 'confq FILE' opens the file at the mistake, and the key r repairs it.

It also finds values that programs read differently than people: words such as
no and on without quotes, versions such as 1.10 that become 1.1, numbers with a
zero at the start, times that become numbers, keys that appear twice, aliases
without an anchor and invisible characters. Each finding says how to fix it.

If you name a folder, all .yml and .yaml files in it and below it are checked.
A pattern such as '**/*.json' or '**/*.toml' finds JSON or TOML files.
The exit code is 1 if something is found, so a build server can stop there.
In a Markdown file, the YAML at the top is checked. In a .env or .ini file, a
name that is there twice is found, and a line without a name.

A comment allows a value that is right as it is:

  # confq: ignore boolean-word        beside a line or above it: allowed there
  # confq: ignore file boolean-word   anywhere: allowed in the whole file
  // confq: ignore duplicate-key     the same in a JSON file

Templates (Helm, Jinja) only become YAML when they run, so not everything in them
is checked. Notes name the first line that is probably a mistake, values such as
no without quotes, and keys that appear twice. They do not change the exit code.
What is wrong without the template too, such as a merge conflict, is a finding.",
    usage: "FILE... [OPTIONS]",
    examples: "
  confq lint compose.yml
  confq lint .   # all files in this folder and below it
  confq lint --ignore boolean-word,lost-zero compose.yml
  confq lint --exclude vendor,node_modules .
  confq lint 'content/**/*.md'   # the YAML at the top of Markdown files
  confq lint --format github .   # notes at the lines of a pull request
  confq lint --format gitlab . > gl-code-quality-report.json
  confq lint --format sarif . > lint.sarif || true
  helm template . | confq lint -",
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
        return Err(
            Failure::wrong_use("FILE is missing").tip(format!("'{PROGRAM} lint .' checks everything in this folder"))
        );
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
    // 1.0 found none, so a finding in one would be a new stop for a call that names other files too
    let has_markdown = words.iter().all(|word| is_markdown_pattern(word));
    for word in words.iter().filter(|word| !has_markdown && is_markdown_pattern(word)) {
        let word = shell_word(word);
        say_note(format!(
            "{word} only finds Markdown files in a call without other files"
        ));
    }
    let names = names(call, &words, has_markdown, &mut failures);
    if names.is_empty() {
        Failure::all(failures)?;
        let of_folder = |tip: fn(&str) -> Option<String>| words.iter().find_map(|word| tip(word)).unwrap_or_default();
        return Err(Failure::new("there are no .yml or .yaml files to look at")
            .tip(ONLY_BY_PATTERN)
            .tip(of_folder(tip_for_toml))
            .tip(of_folder(tip_for_hcl)));
    }
    let (mut checked, mut templates) = (Vec::new(), Vec::new());
    let mut about_templates = Vec::new();
    let (mut excerpts, mut broken, mut notes) = (Vec::new(), Vec::new(), Vec::new());
    let mut without_yaml = Vec::new();
    for name in &names {
        let content = match read(call, name) {
            Ok(content) => content,
            Err(failure) => {
                failures.push(failure);
                continue;
            }
        };
        let language = language_of(name);
        let json = language.json();
        let mut yaml = content.as_slice();
        // a named file that 1.0 could read is checked as a whole, as in 1.0
        if is_markdown_name(name)
            && (has_markdown || !is_yaml(&content, json, &ignored))
            && let Ok(text) = text::decode(&content)
        {
            match top(text) {
                Top::Yaml(end) => yaml = yaml.get(..end).unwrap_or(yaml),
                Top::NoEnd => say_note(format!("{}: {NO_END}", on_one_line(name))),
                Top::Nothing => {
                    without_yaml.push(name.clone());
                    continue;
                }
            }
        }
        let place = name;
        let name = shown_name(name);
        let shown = on_one_line(name);
        let text = text::decode(yaml).ok();
        if language.is_yaml() {
            note_language(place, text.unwrap_or_default());
        }
        let is_other = |text| {
            let tree = language.parse(text);
            tree.is_toml() || tree.is_hcl()
        };
        let is_other = matches!(language, Language::Toml | Language::Hcl(_)) && text.is_none_or(is_other);
        let is_settings = |settings: Settings| text.is_none_or(|text| settings.can_read(text));
        let is_settings = matches!(language, Language::Settings(settings) if is_settings(settings));
        let report = match lint_in(yaml, language, &ignored) {
            Ok(report) => report,
            Err(problem) => {
                failures.push(wrong_comment(&shown, problem));
                continue;
            }
        };
        if let Some(place) = report.template {
            // what looks like a mistake in YAML is right in a page
            let is_page = is_markdown_name(name) && yaml.len() == content.len();
            let unread = report.unread.filter(|_| !is_page);
            templates.push((shown.to_string(), place.line, unread.map(|place| place.line)));
            about_templates.push((shown.to_string(), checked.len()));
            notes.extend(report.notes.into_iter().map(|note| (shown.to_string(), note)));
            checked.push(Checked {
                name: name.replace('\\', "/"),
                findings: Vec::new(),
                likely: report.likely.filter(|_| !is_page),
                values: if is_page { Vec::new() } else { report.values },
                details: Vec::new(),
            });
            continue;
        }
        notes.extend(report.notes.into_iter().map(|note| (shown.to_string(), note)));
        let mistakes = report.findings.iter().filter(|finding| finding.rule == Rule::Syntax);
        let lines: Vec<usize> = mistakes.map(|finding| finding.place.line).collect();
        if !lines.is_empty() && !is_other && !is_settings {
            let is_wanted = broken.len() < MOST_EXPLAINED;
            let explained = text.filter(|_| is_wanted).and_then(|text| {
                let as_json = || (json != Json::Lines).then(|| explain(&shown, &parse_only_json(text)))?;
                explain(&shown, &parse_named(name, text)).or_else(as_json)
            });
            broken.push(explained.and_then(|broken| beside_findings(broken, &lines)));
        }
        // a line of a file such as .env can have a password in it
        let has_passwords = is_settings && language.has_passwords();
        if format == Format::Text && is_person_reading() && !has_passwords {
            excerpts.push(with_excerpts(
                &shown,
                &report.findings,
                &String::from_utf8_lossy(&content),
            ));
        }
        let details = match text {
            Some(text) if format == Format::Json && !report.findings.is_empty() => {
                let is_looked_for = !lines.is_empty() && broken.len() <= MOST_EXPLAINED;
                if is_other || is_settings {
                    repairs::details(place, &language.parse(text), &report.findings)
                } else if is_looked_for {
                    repairs::details_of_lint(place, &as_lint_reads(text, json), json, &report.findings)
                } else {
                    repairs::details(place, &parse_as(text, json), &report.findings)
                }
            }
            _ => Vec::new(),
        };
        let mut findings = report.findings;
        if let Some(text) = text {
            format.mark_lines(&text_to_mark(text, language), &mut findings);
        }
        checked.push(Checked {
            name: name.replace('\\', "/"),
            findings,
            likely: None,
            values: Vec::new(),
            details,
        });
    }
    say_templates(&templates);
    say_without_yaml(&without_yaml);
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
    let left_out = templates.len() + without_yaml.len();
    Ok(say_summary(&checked, names.len() - left_out, ""))
}

fn is_yaml(content: &[u8], json: Json, ignored: &[Rule]) -> bool {
    let is_right = |report: Report| !report.findings.iter().any(|finding| finding.rule.is_error());
    lint_as(content, json, ignored).is_ok_and(is_right)
}

/// Writes a repair and shows it. The rest of the command looks at the file after that.
fn repair(call: &Call, name: &str, number: &str) -> Result<()> {
    let is_number = |number: &usize| *number > 0;
    let number = number.parse().ok().filter(is_number).ok_or_else(|| {
        let message = format!("--repair={number} is no number of a repair");
        Failure::wrong_use(message).tip("--repair writes the first one, and --repair=2 the second one")
    })?;
    settle(name)?;
    let mut source = Source::read(call, name)?;
    let language = language_of(name);
    let json = language.json();
    if is_markdown_name(name) && !is_yaml(source.text.as_bytes(), json, &[]) {
        let Ok(only_top) = source.only_top() else {
            say_note(format!(
                "{name}: only the YAML at the top of a Markdown file can be repaired, nothing was written"
            ));
            return Ok(());
        };
        source = only_top;
    }
    let unknown = match language {
        Language::Settings(settings) if settings.can_read(&source.text) => Some(settings.language()),
        Language::Hcl(_) if language.parse(&source.text).is_hcl() => Some("HCL"),
        _ => None,
    };
    if let Some(language) = unknown {
        say_note(format!(
            "{name}: no repair is known for {language}, nothing was written"
        ));
        return Ok(());
    }
    let tree = match language {
        Language::Toml => language.parse(&source.text),
        _ => as_lint_reads(source.yaml(), json),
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
    let repaired = source.with_yaml(&best.text)?;
    say_explanations(vec![Some(written)]);
    save(name, &source.text, &repaired)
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
                    "{name}: {PROGRAM} cannot read this template from line {line} on, so its values are not checked"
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
            "{files} without an explanation here, '{PROGRAM} lint FILE' gives it"
        ));
    }
}
