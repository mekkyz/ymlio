//! `ymlio diff`: what is different in meaning.

use super::{Entry, Group, file_word, json_format, wants_json};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, Source};
use crate::output::{Colour, Ink, print_bytes, say};
use clap::{Arg, Command};
use ymlio_core::compare::{Data, Difference, MOST_DIFFERENCES, Report, Shown, What, compare};
use ymlio_core::json;
use ymlio_core::text::visible;

pub(super) const ENTRY: Entry = Entry {
    name: "diff",
    group: Some(Group::Find),
    line: "what is different in meaning",
    summary: "Show what is different in meaning between two files",
    text: "
Comments, quotes, the order of keys and other layout do not count.

  ~ a changed value    + only in NEW    - only in OLD    > at another place

The exit code is 1 if there is a difference.

Git can use it for YAML files. Put the line '*.yml diff=ymlio' into the file
.gitattributes and run this once: git config diff.ymlio.command 'ymlio diff'",
    usage: "OLD NEW [OPTIONS]",
    examples: "
  ymlio diff compose.yml compose.new.yml
  git show main:compose.yml | ymlio diff - compose.yml
  ymlio diff <(helm template old) <(helm template new)",
    define,
    run,
};

fn define(command: Command) -> Command {
    command
        .arg(file_word("old", "OLD", "The old file, - is standard input"))
        .arg(file_word("new", "NEW", "The new file"))
        .arg(Arg::new("from-git").num_args(0..).allow_hyphen_values(true).hide(true))
        .arg(json_format("How to show the differences"))
}

fn run(call: &Call) -> Result<Answer> {
    let has_json = wants_json(call)?;
    let (old, new) = (call.needed("old", "OLD")?, call.needed("new", "NEW")?);
    let more = call.values("from-git");
    if let [old_number, _, new_file, new_number, _, ..] = more.as_slice()
        && is_object(old_number)
        && is_object(new_number)
    {
        return run_for_git(call, &old, &new, new_file);
    }
    if let Some(word) = more.first() {
        return Err(Failure::wrong_use(format!("\"{word}\" is one argument too many")));
    }
    if old == STANDARD_INPUT && new == STANDARD_INPUT {
        return Err(Failure::wrong_use("only one of the two files can be standard input"));
    }
    let report = compare_files(call, &old, &new)?;
    if has_json {
        print_bytes(
            format!(
                "{{\n  \"complete\": {},\n  \"differences\": {}\n}}\n",
                report.is_complete,
                json_list(&report.differences, "    ")
            )
            .as_bytes(),
        )?;
    } else {
        print_report(&report)?;
    }
    if report.differences.is_empty() {
        say("no difference in meaning");
        return Ok(Answer::Fine);
    }
    Ok(Answer::Different)
}

/// Git hands over the hash of a version, or a point for a file that is not there.
fn is_object(word: &str) -> bool {
    word == "." || word.len() >= 40 && word.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Git calls with `NAME OLD OLD-HASH OLD-MODE NEW NEW-HASH NEW-MODE`, and an exit code other than 0 would stop it.
fn run_for_git(call: &Call, name: &str, old: &str, new: &str) -> Result<Answer> {
    let ink = Ink::for_data();
    let heading = format!("ymlio diff {name}");
    print_bytes(format!("{}\n", ink.paint(Colour::Heading, &visible(&heading))).as_bytes())?;
    match compare_files(call, old, new) {
        Ok(report) if report.differences.is_empty() => print_bytes(b"  only the layout or comments are different\n")?,
        Ok(report) => print_report(&report)?,
        // the old version of a file can be broken, and git has to go on with the next one
        Err(failure) => failure.show(&call.command()),
    }
    Ok(Answer::Fine)
}

fn compare_files(call: &Call, old: &str, new: &str) -> Result<Report> {
    let sources = (Source::read(call, old)?, Source::read(call, new)?);
    let trees = (sources.0.tree()?, sources.1.tree()?);
    let data =
        |source: &Source, tree| Data::read(tree).map_err(|problem| Failure::from(problem).in_file(source.shown_name()));
    let (old, new) = (data(&sources.0, &trees.0)?, data(&sources.1, &trees.1)?);
    Ok(compare(&old, &new))
}

fn print_report(report: &Report) -> Result<()> {
    let ink = Ink::for_data();
    let line = |difference: &Difference| {
        let colour = match difference.what {
            What::Changed { .. } => Colour::Yellow,
            What::Added(_) => Colour::Green,
            What::Removed(_) => Colour::Red,
            What::Moved { .. } => Colour::Cyan,
        };
        format!("{}\n", ink.paint(colour, &visible(&difference.to_string())))
    };
    print_bytes(report.differences.iter().map(line).collect::<String>().as_bytes())?;
    if !report.is_complete {
        say(format!(
            "there are more differences, only the first {MOST_DIFFERENCES} are shown"
        ));
    }
    Ok(())
}

/// Differences as a list of objects. All lines but the first start with some spaces.
pub(super) fn json_list(differences: &[Difference], space: &str) -> String {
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
            fields.push(format!("\"{name}\": {}", json::string(&shown.text)));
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
