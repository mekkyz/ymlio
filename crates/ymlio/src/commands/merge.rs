//! `ymlio merge`: bring two changed versions of a file together, by hand or as the merge of git.

use super::{Entry, Group, dry_run, file_word, force, switch};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, check_input, explain};
use crate::merging::{
    ForGit, FromGit, NO_BASE, Request, SetupPlace, SetupReport, install, merge_files, merge_for_git, uninstall,
};
use crate::output::{plural, print_bytes, print_text, say, say_note};
use clap::{Arg, Command, ValueHint};
use std::path::Path;
use ymlio_core::text::visible;

pub(super) const ENTRY: Entry = Entry {
    name: "merge",
    group: Some(Group::TakeApart),
    line: "bring two changed versions of a file together",
    summary: "Bring two changed versions of a file together, entry by entry",
    text: "
BASE is the version that both others come from. Changes at different paths are
both taken. A different change at the same path is a conflict, with the usual
marks (<<<<<<<) around this entry only. The order and the comments of OURS stay.

Nothing is written without a proof that the result is BASE with exactly the
changes of both files. Templates and broken files are merged line by line.

The result goes to standard output, the list of what came from where to standard
error. The exit code is 1 if a conflict is left.

This also brings a new version of somebody else's file into your own one: BASE is
the old version that you started from, THEIRS the new one.

--install tells git to use it for *.yml and *.yaml in this repository, with
--global in all of yours. Every line that this changes is shown, and --uninstall
takes it back. Rules about merging in .gitattributes and your own ones still
count. In one repository they are copied, so run --install again when they
change.

git does not tell a merge program about -X ours, -X theirs and the setting
merge.conflictStyle, so they do nothing for the files that ymlio merges.",
    usage: "BASE OURS THEIRS [OPTIONS]\n--install | --uninstall [--global] [--dry-run]",
    examples: "
  ymlio merge old.yml mine.yml theirs.yml -o mine.yml --dry-run
  git show main:compose.yml | ymlio merge - compose.yml other.yml
  ymlio merge --install

  helm show values CHART --version OLD > old.yaml
  helm show values CHART --version NEW > new.yaml
  ymlio merge old.yaml my-values.yaml new.yaml -o my-values.yaml",
    define,
    run,
};

fn define(command: Command) -> Command {
    command
        .arg(file_word("base", "BASE", "The version that both others come from"))
        .arg(file_word("ours", "OURS", "Your version"))
        .arg(file_word("theirs", "THEIRS", "The other version"))
        .arg(
            Arg::new("output")
                .long("output")
                .short('o')
                .value_name("FILE")
                .value_hint(ValueHint::FilePath)
                .help("Where the result goes, also OURS itself"),
        )
        .arg(dry_run("Show only the list, write nothing"))
        .arg(force("Overwrite a FILE that is none of the three"))
        .arg(switch("install", "Let git merge YAML files with ymlio"))
        .arg(switch("uninstall", "Let git merge them as before"))
        .arg(switch("global", "In all repositories of yours"))
        // git hands over its files, the size of the marks, the name and the two labels
        .arg(
            Arg::new("git")
                .long("git")
                .num_args(5..=7)
                .allow_hyphen_values(true)
                .hide(true),
        )
}

fn run(call: &Call) -> Result<Answer> {
    if call.is_given("git") {
        return run_for_git(&call.values("git"), call.value("output"));
    }
    call.only_one("install", "uninstall")?;
    if call.has("install") || call.has("uninstall") {
        return set_up(call);
    }
    if call.has("global") {
        return Err(Failure::wrong_use("--global belongs to --install or --uninstall"));
    }
    let names =
        [("base", "BASE"), ("ours", "OURS"), ("theirs", "THEIRS")].map(|(name, shown)| call.needed(name, shown));
    let [base, ours, theirs] = names;
    let (base, ours, theirs) = (base?, ours?, theirs?);
    let names = [&base, &ours, &theirs];
    if names.iter().filter(|name| **name == STANDARD_INPUT).count() > 1 {
        return Err(Failure::wrong_use("only one of the three files can be standard input"));
    }
    for name in names {
        if name == STANDARD_INPUT {
            check_input(call)?;
        } else if let Err(error) = std::fs::metadata(name) {
            let failure = explain(call, name, &error);
            if *name != base {
                return Err(failure);
            }
            // one of the other two files is never the base
            let others = [&ours, &theirs].map(|other| call.did_you_mean(&base, other));
            let tips = failure.messages.iter().flat_map(|message| &message.tips);
            let has_similar = tips
                .clone()
                .any(|tip| tip.starts_with("did you") && !others.contains(tip));
            return Err(if has_similar {
                failure
            } else {
                failure.only_tip(NO_BASE)
            });
        }
    }
    let is_trial = call.has("dry-run");
    let output = call.value("output").filter(|name| name != STANDARD_INPUT);
    let answer = merge_files(&Request {
        base: base.into(),
        ours: ours.into(),
        theirs: theirs.into(),
        output: output.as_deref().map(Into::into),
        force: call.has("force"),
        dry_run: is_trial,
    })?;
    if is_trial {
        print_bytes(answer.list.as_bytes())?;
    } else {
        say(answer.list.trim_end());
        if output.is_none() {
            print_text(&answer.text)?;
        }
    }
    answer.notes.iter().for_each(|note| say_note(note.to_string()));
    if answer.conflicts == 0 {
        return Ok(Answer::Fine);
    }
    let verb = if answer.conflicts == 1 { "is" } else { "are" };
    let place = match &output {
        _ if is_trial => String::new(),
        Some(file) => format!(", look for <<<<<<< in {file}"),
        None => ", look for <<<<<<< in the result".into(),
    };
    say(format!("{} {verb} left{place}", plural(answer.conflicts, "conflict")));
    Ok(Answer::Different)
}

fn run_for_git(words: &[String], output: Option<String>) -> Result<Answer> {
    let [base, ours, theirs, size, name, labels @ ..] = words else {
        return Err(Failure::wrong_use("git has to hand over more"));
    };
    let label = |place: usize| labels.get(place).cloned().unwrap_or_default();
    let (lines, answer) = merge_for_git(&FromGit {
        base: base.into(),
        ours: ours.into(),
        theirs: theirs.into(),
        size: size.parse().unwrap_or(7),
        name: name.clone(),
        our_label: label(0),
        their_label: label(1),
        output: output.map(Into::into),
    });
    lines.iter().for_each(say);
    match answer {
        ForGit::Merged => Ok(Answer::Fine),
        ForGit::Conflict => Ok(Answer::Different),
        // the lines say it already
        ForGit::LeftToGit => Err(Failure::default()),
    }
}

fn set_up(call: &Call) -> Result<Answer> {
    if let Some(word) = call.value("base") {
        return Err(Failure::wrong_use(format!(
            "\"{word}\" is one argument too many, this needs no file"
        )));
    }
    let (is_global, is_trial) = (call.has("global"), call.has("dry-run"));
    let (place, scope) = if is_global {
        (SetupPlace::Everywhere, "in all repositories")
    } else {
        (SetupPlace::Repository(".".into()), "in this repository")
    };
    let show = |reports: &[SetupReport]| print_bytes(reports.iter().map(shown_report).collect::<String>().as_bytes());
    if call.has("uninstall") {
        let reports = uninstall(&place, is_trial)?;
        show(&reports)?;
        say(match (reports.is_empty(), is_trial) {
            (true, _) => format!("git does not use ymlio {scope}, nothing was changed"),
            (_, true) => "this is only a trial, nothing was written".into(),
            _ => format!("git merges YAML files {scope} as before"),
        });
        return Ok(Answer::Fine);
    }
    let installed = install(&place, is_trial)?;
    show(&installed.reports)?;
    if !installed.copied.is_empty() {
        say("these rules about merging were copied, run this again when one of them changes:");
        installed
            .copied
            .iter()
            .for_each(|rule| say(format!("  {}", rule.replace('\n', "\\n"))));
    }
    let option = if is_global { " --global" } else { "" };
    let files = installed.used_for.join(" and ");
    if is_trial {
        say("this is only a trial, nothing was written");
    } else if installed.reports.is_empty() {
        say(format!("git uses ymlio {scope} already, nothing was changed"));
    } else if !files.is_empty() {
        say(format!(
            "git uses ymlio now for {files} {scope}, 'ymlio merge --uninstall{option}' takes it back"
        ));
        say(
            "git does not tell it about -X ours, -X theirs and merge.conflictStyle, so they do nothing for these files",
        );
    }
    for pattern in ["*.yml", "*.yaml"] {
        if !installed.used_for.contains(&pattern) {
            say(format!(
                "another rule about merging wins for {pattern}, so git does not use ymlio for these files"
            ));
        }
    }
    Ok(Answer::Fine)
}

fn shown_report(report: &SetupReport) -> String {
    let mut text = format!("{}\n", visible(&Path::new(&report.file).to_string_lossy()));
    let lines = |sign: char, lines: &[String]| -> String {
        lines
            .iter()
            .map(|line| format!("  {sign} {}\n", visible(line)))
            .collect()
    };
    text.push_str(&lines('-', &report.removed));
    text.push_str(&lines('+', &report.added));
    text
}
