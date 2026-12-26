//! `confq diff`: what is different in meaning.

use super::{Entry, Group, NO_VALUES, file_word, json_format, language, no_values, wants_json};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, Source, decode, read};
use crate::language::{is_given_for, is_markdown_name};
use crate::output::{Colour, Ink, print_bytes, say, say_note};
use crate::preview::Changes;
use clap::{Arg, Command};
use confq_core::compare::{Data, Difference, MOST_DIFFERENCES, Report, Shown, What, compare};
use confq_core::program::PROGRAM;
use confq_core::text::visible;
use confq_core::{Settings, json};

pub(super) const ENTRY: Entry = Entry {
    name: "diff",
    group: Some(Group::Find),
    line: "what is different in meaning",
    summary: "Show what is different in meaning between two files",
    text: "
Comments, quotes, the order of keys and other layout do not count.

  ~ a changed value    + only in NEW    - only in OLD    > at another place

With --no-values, only the paths are shown, as for the public log of a build
server. The exit code is 1 if there is a difference.

TOML, .env and INI work too, and a pipe is read like the other file. For .env
files, only the names are shown, because the values are often passwords.

'git diff' can use it too. Put a line such as '*.yml diff=confq' or
'*.json diff=confq' into the file .gitattributes and run this once:

  git config diff.confq.command 'confq diff --'

It also compares .tf, .tfvars and .hcl files, the language of Terraform.",
    usage: "OLD NEW [OPTIONS]",
    examples: "
  confq diff compose.yml compose.new.yml
  git show main:compose.yml | confq diff - compose.yml
  confq diff old/Cargo.toml Cargo.toml
  confq diff <(helm template old) <(helm template new)",
    define,
    run,
};

fn define(command: Command) -> Command {
    command
        .arg(file_word("old", "OLD", "The old file, - is standard input"))
        .arg(file_word("new", "NEW", "The new file"))
        .arg(Arg::new("from-git").num_args(0..).allow_hyphen_values(true).hide(true))
        .arg(no_values())
        .arg(json_format("How to show the differences"))
        .arg(language())
}

fn run(call: &Call) -> Result<Answer> {
    let (has_json, has_values) = (wants_json(call)?, !call.has(NO_VALUES));
    let (old, new) = (call.needed("old", "OLD")?, call.needed("new", "NEW")?);
    let more = call.values("from-git");
    if let [old_number, _, new_file, new_number, _, ..] = more.as_slice()
        && is_object(old_number)
        && is_object(new_number)
    {
        // git adds the new name of a renamed file
        let new_name = more.get(5).unwrap_or(&old);
        return run_for_git(call, (&old, &new), (new_name, new_file));
    }
    if let Some(word) = more.first() {
        let too_many = || Failure::wrong_use(format!("\"{word}\" is one argument too many"));
        return Err(call.json_of_others(word).unwrap_or_else(too_many));
    }
    if old == STANDARD_INPUT && new == STANDARD_INPUT {
        return Err(Failure::wrong_use("only one of the two files can be standard input"));
    }
    let report = compare_any(Source::read(call, &old)?, Source::read(call, &new)?)?;
    if has_json {
        print_bytes(
            format!(
                "{{\n  \"complete\": {},\n  \"differences\": {}\n}}\n",
                report.is_complete,
                json_list(&report.differences, "    ", has_values)
            )
            .as_bytes(),
        )?;
    } else {
        print_report(&report, has_values)?;
    }
    if report.differences.is_empty() {
        say("no difference in meaning");
        return Ok(Answer::Fine);
    }
    Ok(Answer::Different)
}

/// The hash of a version, or a dot for a file that is not there.
fn is_object(word: &str) -> bool {
    word == "." || word.len() >= 40 && word.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Git calls with `NAME OLD OLD-HASH OLD-MODE NEW NEW-HASH NEW-MODE` and stops after any exit code but 0.
fn run_for_git(call: &Call, (name, old): (&str, &str), (new_name, new): (&str, &str)) -> Result<Answer> {
    let (ink, has_values) = (Ink::for_data(), !call.has(NO_VALUES));
    let heading = format!("{PROGRAM} diff {name}");
    print_bytes(format!("{}\n", ink.paint(Colour::Heading, &visible(&heading))).as_bytes())?;
    // the names from git are often those of temporary files
    let read = |name: &str, place: &str| -> Result<Source> {
        Ok(Source {
            name: name.to_string(),
            text: decode(name, &read(call, place)?)?.to_string(),
            ..Source::default()
        })
    };
    let (old, new) = match read(name, old).and_then(|old| Ok((old, read(new_name, new)?))) {
        Ok(sources) => sources,
        // git has to go on with the next file
        Err(failure) => {
            failure.show(&call.command());
            return Ok(Answer::Fine);
        }
    };
    // a change in the text of a page counts too
    if is_markdown_name(name) || is_markdown_name(new_name) {
        Changes::new(&old.text, &new.text).print_lines(name)?;
        return Ok(Answer::Fine);
    }
    match compare_files(&old, &new) {
        Ok(report) if report.differences.is_empty() => print_bytes(b"  only the layout or comments are different\n")?,
        Ok(report) => print_report(&report, has_values)?,
        Err(failure) => {
            failure.messages.iter().for_each(|message| say_note(&message.text));
            let has_passwords = |name| Settings::of_name(name).is_some_and(Settings::has_passwords);
            if has_values && !has_passwords(name) && !has_passwords(new_name) {
                Changes::new(&old.text, &new.text).print_lines(name)?;
            } else {
                print_bytes(b"  the text is different\n")?;
            }
        }
    }
    Ok(Answer::Fine)
}

/// Of a Markdown file, only the YAML at the top is compared.
fn compare_any(old: Source, new: Source) -> Result<Report> {
    // standard input is the same kind of file as the other one
    let is_markdown = |name: &str, other: &str| {
        let is_unknown = name == STANDARD_INPUT && !is_given_for(name);
        is_markdown_name(if is_unknown { other } else { name })
    };
    let (old_is, new_is) = (is_markdown(&old.name, &new.name), is_markdown(&new.name, &old.name));
    let old = if old_is { old.only_top()? } else { old };
    let new = if new_is { new.only_top()? } else { new };
    let report = compare_files(&old, &new)?;
    if old.below() != new.below() {
        say_note("only the YAML at the top is compared, the text below it is different too");
    }
    Ok(report)
}

fn compare_files(old: &Source, new: &Source) -> Result<Report> {
    let trees = (
        old.tree_beside(new)?.with_all_lists(),
        new.tree_beside(old)?.with_all_lists(),
    );
    let data = |source: &Source, tree, other| {
        let data = Data::read_beside(tree, other);
        data.map_err(|problem| Failure::from(problem).in_file(source.shown_name()))
    };
    let has_passwords = trees.0.hides_values() || trees.1.hides_values();
    let (old, new) = (data(old, &trees.0, &trees.1)?, data(new, &trees.1, &trees.0)?);
    let mut report = compare(&old, &new);
    if has_passwords {
        let differences = report.differences.into_iter();
        report.differences = differences.map(Difference::hide_values).collect();
    }
    Ok(report)
}

/// A difference in the text of an answer.
pub(super) fn one_line(difference: &Difference, has_values: bool) -> String {
    if has_values {
        difference.to_string()
    } else {
        difference.without_values()
    }
}

fn print_report(report: &Report, has_values: bool) -> Result<()> {
    let ink = Ink::for_data();
    let line = |difference: &Difference| {
        let colour = match difference.what {
            What::Changed { .. } => Colour::Yellow,
            What::Added(_) => Colour::Green,
            What::Removed(_) => Colour::Red,
            What::Moved { .. } => Colour::Cyan,
        };
        format!("{}\n", ink.paint(colour, &visible(&one_line(difference, has_values))))
    };
    print_bytes(report.differences.iter().map(line).collect::<String>().as_bytes())?;
    if !report.is_complete {
        say(format!(
            "there are more differences, only the first {MOST_DIFFERENCES} are shown"
        ));
    }
    Ok(())
}

/// A JSON list, all its lines but the first start with `space`.
pub(super) fn json_list(differences: &[Difference], space: &str, has_values: bool) -> String {
    if differences.is_empty() {
        return "[]".into();
    }
    let object = |difference: &Difference| {
        let mut fields = Vec::new();
        if let Some(document) = difference.document {
            fields.push(format!("\"document\": {}", document + 1));
        }
        fields.push(format!("\"path\": {}", json::string(&difference.path.to_string())));
        let mut add = |name: &str, shown: &Shown| {
            if has_values && !shown.text.is_empty() {
                fields.push(format!("\"{name}\": {}", json::string(&shown.text)));
            }
            if let Some(place) = shown.place {
                fields.push(format!("\"{name}_line\": {}", place.line));
            }
        };
        let what = match &difference.what {
            What::Changed { old, new } => {
                add("old", old);
                add("new", new);
                "changed"
            }
            What::Added(new) => {
                add("new", new);
                "added"
            }
            What::Removed(old) => {
                add("old", old);
                "removed"
            }
            What::Moved { to, value } => {
                add("old", value);
                fields.push(format!("\"to\": {to}"));
                "moved"
            }
        };
        fields.insert(0, format!("\"change\": \"{what}\""));
        format!("{space}{{{}}}", fields.join(", "))
    };
    let objects: Vec<_> = differences.iter().map(object).collect();
    let end = space.get(2..).unwrap_or_default();
    format!("[\n{}\n{end}]", objects.join(",\n"))
}
