//! `confq merge`: two changed versions of a file into one, by hand or for git.

use super::merge_open::{Listing, choices, run_unmerged};
use super::{Entry, Group, dry_run, file_word, json_format, language, option, switch, wants_json};
use crate::command_line::{Call, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::files::Options;
use crate::input::{STANDARD_INPUT, check_input, explain, is_same_file, read, refuse_other_languages, shown_name};
use crate::merging::{
    Choices, Merged, Outcome, Reading, Report, Scope, Solved, UNKNOWN, Version, file_with_lines, install, is_installed,
    merge_with_choices, show_changes, uninstall,
};
use crate::output::{plural, print_bytes, print_text, say, say_note, say_tip};
use crate::writing::{STOPPING, listen, past, private_mode, write_named};
use clap::{Arg, ArgAction, Command, ValueHint};
use confq_core::Json;
use confq_core::program::PROGRAM;
use confq_core::text::visible;
use confq_core::three_way::Side;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

/// There is no --force here.
const NEW_FILE: &str = "-o takes the name of a new file, or the one of OURS";

pub(super) const ENTRY: Entry = Entry {
    name: "merge",
    group: Some(Group::TakeApart),
    line: "two changed versions of a file into one, also for git",
    summary: "Merge two changed versions of a file",
    text: "
In the middle of a git conflict, give it only the file. confq looks at the
entries and takes the changes of both sides, if it can prove that they do not
touch each other. Otherwise it names the places where both sides changed the
same, and writes nothing until --ours PATH or --theirs PATH says what to take for
each of them. In a rebase, theirs is your own commit.

With three files, BASE is the version that OURS and THEIRS come from. The result
goes to standard output, with the marks of git (<<<<<<<) if a conflict is left.
confq also names a place that neither side wrote, such as a key that is there
twice. The exit code is 1 then, and if a conflict is left.

In JSON, each entry has to be on a line of its own. The comments stay.

--install lets git merge *.yml and *.yaml with confq in this repository, with
--json also *.json and *.jsonc, with --global in all of yours. Your own rules in
.gitattributes still count. Every line that changes is shown, and --uninstall
takes the settings back.",
    usage: "FILE [--ours PATH]... [--theirs PATH]...\nBASE OURS THEIRS [-o FILE]\n--install [--json] | --uninstall [--global]",
    examples: "
  confq merge compose.yml
  confq merge compose.yml --theirs services.web.image --ours services.db
  confq merge base.yml ours.yml theirs.yml -o ours.yml
  git show $(git merge-base main cache):a.yml | confq merge - my.yml new.yml
  confq merge --install --global --dry-run",
    define,
    run,
};

fn define(command: Command) -> Command {
    command
        .arg(file_word("base", "BASE", "The version that both others come from"))
        .arg(file_word("ours", "OURS", "Your version"))
        .arg(file_word(
            "theirs",
            "THEIRS",
            "The other version, one of the three can be -",
        ))
        .arg(
            Arg::new("output")
                .long("output")
                .short('o')
                .value_name("FILE")
                .value_hint(ValueHint::FilePath)
                .help("Write the result into a new file, or into OURS"),
        )
        .arg(
            option("take-ours", "PATH", "Take ours where both sides changed PATH")
                .long("ours")
                .action(ArgAction::Append),
        )
        .arg(
            option("take-theirs", "PATH", "Take theirs there")
                .long("theirs")
                .action(ArgAction::Append),
        )
        .arg(json_format("How to show the open places"))
        .arg(language())
        .arg(switch("install", "Let git merge YAML files with confq"))
        .arg(switch("uninstall", "Let git merge them alone again"))
        .arg(switch("json", "With --install, JSON files too"))
        .arg(switch("global", "In all repositories of yours"))
        .arg(dry_run("Write nothing, only show what is open or would change"))
        // base, ours, theirs, the length of the marks, the name of the file and the labels
        .arg(
            Arg::new("git")
                .long("git")
                .num_args(5..=8)
                .allow_hyphen_values(true)
                .hide(true),
        )
}

fn run(call: &Call) -> Result<Answer> {
    if call.is_given("git") {
        return run_for_git(call);
    }
    call.only_one("install", "uninstall")?;
    if call.has("json") && !call.has("install") {
        return Err(Failure::wrong_use("--json needs --install"));
    }
    if call.has("install") || call.has("uninstall") {
        return set_up(call);
    }
    if call.has("global") {
        return Err(Failure::wrong_use("--global needs --install or --uninstall"));
    }
    if let (Some(file), None) = (call.value("base"), call.value("ours")) {
        return run_unmerged(call, &file);
    }
    let (has_json, is_trial, choices) = (wants_json(call)?, call.has("dry-run"), choices(call)?);
    let [base, ours, theirs] =
        [("base", "BASE"), ("ours", "OURS"), ("theirs", "THEIRS")].map(|(name, shown)| call.needed(name, shown));
    let names = [base?, ours?, theirs?];
    if names.iter().filter(|name| *name == STANDARD_INPUT).count() > 1 {
        return Err(Failure::wrong_use("only one of the three files can be standard input"));
    }
    let output = call.value("output").filter(|output| output != STANDARD_INPUT);
    let is_ours = |output: &String| is_same_file(output, &names[1]);
    if let Some(output) = output
        .as_ref()
        .filter(|output| !is_ours(output) && Path::new(output).exists())
    {
        return Err(Failure::new(format!("{output} exists, so it stays as it is")).tip(NEW_FILE));
    }
    let [base, ours, theirs] = names.each_ref().map(|name| version(call, name));
    let versions = [base?, ours?, theirs?];
    let is_empty = |version: &Version| version.content.is_empty();
    let mut pipes = versions.iter().zip(&names).filter(|(_, name)| *name == STANDARD_INPUT);
    if pipes.any(|(version, _)| is_empty(version)) && !versions.iter().all(is_empty) {
        return Err(Failure::new("standard input is empty, so nothing was merged")
            .tip("look at the command in front of the |, it could have failed"));
    }
    let is_unknown = |(name, version): (&String, &Version)| {
        std::str::from_utf8(&version.content).is_ok_and(|text| refuse_other_languages(name, text).is_err())
    };
    let reading = if names.iter().zip(&versions).any(is_unknown) {
        Reading::NotAtAll(UNKNOWN)
    } else {
        reading_of(&names)
    };
    // a copy for git would stay if a signal ended the program
    let has_copies = versions.iter().any(|version| version.file.is_none());
    let stop = has_copies.then(|| listen(STOPPING));
    let solved = merge_with_choices(&versions, None, reading, &choices)?;
    if stop.is_some_and(|stop| stop.load(Ordering::Relaxed)) {
        return Err(Failure::new("stopped"));
    }
    let name = shown_name(output.as_ref().unwrap_or(&names[1]));
    let merged = &solved.merged;
    let tip = tip(&merged.outcome, &names).unwrap_or_default();
    say(format!("{}: {}{tip}", one_line(name), told(&merged.outcome)));
    if let Some(tip) = choice_tip(call, &solved) {
        say_tip(tip);
    }
    let written = output.as_ref().filter(|_| !is_trial);
    if let Some(output) = written {
        write(
            output,
            merged,
            is_ours(output).then_some(versions[1].content.as_slice()),
            &names,
        )?;
    }
    if has_json {
        let json = match reading_of(&names) {
            Reading::As(json) => json,
            Reading::NotAtAll(_) => Json::Never,
        };
        let listing = Listing::new(name, &versions, json, &solved);
        print_text(&listing.as_json(written.is_some(), is_trial))?;
    } else if written.is_none() {
        match std::str::from_utf8(&merged.content) {
            Ok(text) => print_text(text)?,
            Err(_) => print_bytes(&merged.content)?,
        }
    }
    Ok(answer(merged))
}

/// The first open place, with the flag for it.
fn choice_tip(call: &Call, solved: &Solved) -> Option<String> {
    let (first, others) = solved.open.split_first().filter(|_| solved.rest.is_none())?;
    let command = call.with(&format!("--ours {}", shell_word(&first.place.to_string())));
    let more = match others.len() {
        0 => String::new(),
        count => format!(
            " and a side for {} more, --format json names all",
            plural(count, "place")
        ),
    };
    Some(format!("take ours there: {command}{more}"))
}

/// The first name that says something, because the base can have any name.
fn reading_of([base, ours, theirs]: &[String; 3]) -> Reading {
    let readings = [ours, theirs, base].map(|name| Reading::of(name));
    let is_known = |reading: &&Reading| **reading != Reading::As(Json::IfClear);
    let known = readings.iter().find(is_known);
    known.copied().unwrap_or(Reading::As(Json::IfClear))
}

pub(super) fn answer(merged: &Merged) -> Answer {
    if merged.outcome.is_fine() {
        Answer::Fine
    } else {
        Answer::Different
    }
}

fn version(call: &Call, name: &str) -> Result<Version> {
    if name == STANDARD_INPUT {
        check_input(call)?;
    }
    let is_file = std::fs::metadata(name).map_err(|error| explain(call, name, &error));
    let is_file = name != STANDARD_INPUT && is_file?.is_file();
    Ok(Version {
        content: read(call, name)?,
        file: file_for_git(name).filter(|_| is_file),
        label: shown_name(name).into(),
    })
}

/// `None` for a name that is another file in another program, such as `/dev/stdin`.
fn file_for_git(name: &str) -> Option<PathBuf> {
    if !cfg!(unix) {
        return Some(name.into());
    }
    let real = std::fs::canonicalize(name).ok()?;
    let is_own = |path: &Path| ["/dev", "/proc"].iter().any(|folder| path.starts_with(folder));
    (!is_own(Path::new(name)) && !is_own(&real)).then_some(real)
}

fn write(output: &str, merged: &Merged, before: Option<&[u8]>, names: &[String; 3]) -> Result<()> {
    let options = Options {
        force: before.is_some(),
        new_mode: private_mode(names.iter().map(String::as_str)),
        ..Options::default()
    };
    let action = write_named(output, &merged.content, before, &options).map_err(|mut failure| {
        // somebody else can have written it in the meantime
        let tips = failure.messages.iter_mut().flat_map(|message| &mut message.tips);
        for tip in tips.filter(|tip| tip.contains("--force")) {
            *tip = NEW_FILE.into();
        }
        failure
    })?;
    let marks = if matches!(merged.outcome, Outcome::Conflict(_)) {
        ", look for <<<<<<< in it"
    } else {
        ""
    };
    say(format!("{} {}{marks}", past(action), one_line(output)));
    Ok(())
}

/// What happened, for somebody who called it by hand.
pub(super) fn told(outcome: &Outcome) -> String {
    match outcome {
        Outcome::OneSide(None) => "nobody changed anything".into(),
        Outcome::OneSide(Some(Side::Both)) => "both sides are the same".into(),
        Outcome::OneSide(Some(Side::Ours)) => "only ours changed something".into(),
        Outcome::OneSide(Some(Side::Theirs)) => "only theirs changed something".into(),
        Outcome::Lines => "git joined the lines without a conflict".into(),
        Outcome::Look(place) => format!("git joined the lines, have a look: {place}"),
        Outcome::NotAll(reason) => format!("git joined the lines, and {PROGRAM} could not check all of them: {reason}"),
        Outcome::Unchecked(reason) => format!("git joined the lines, and {PROGRAM} could not check them: {reason}"),
        Outcome::Conflict(reason) => format!("a conflict is left: {reason}"),
        Outcome::Entries(changes) => {
            format!(
                "solved a conflict of git, all changes are in the file: {}",
                show_changes(changes)
            )
        }
        Outcome::Chosen { chosen, others } if others.is_empty() => {
            format!("solved with your choice: {}", show_changes(chosen))
        }
        Outcome::Chosen { chosen, others } => format!(
            "solved with your choice: {}, and all other changes are in the file: {}",
            show_changes(chosen),
            show_changes(others)
        ),
        Outcome::Mistake(mistake) => format!("git joined the lines, but {mistake}"),
        Outcome::Binary => "this is binary data, so nothing was merged".into(),
    }
}

/// The command that explains a mistake in one of the versions.
fn tip(outcome: &Outcome, names: &[String; 3]) -> Option<String> {
    let Outcome::Conflict(reason) = outcome else {
        return None;
    };
    let has_mistake = |side: &str| reason.starts_with(&format!("{side} has a mistake"));
    let mut sides = ["the base", "ours", "theirs"].into_iter().zip(names);
    let (_, name) = sides.find(|(side, _)| has_mistake(side))?;
    (name != STANDARD_INPUT).then(|| format!(", {PROGRAM} lint {} explains it", shell_word(name)))
}

/// A name can have a line break.
fn one_line(name: &str) -> String {
    name.replace('\n', "\\n")
}

/// git says itself that there is a conflict.
fn run_for_git(call: &Call) -> Result<Answer> {
    let words = call.values("git");
    let [base, ours, theirs, size, name, labels @ ..] = words.as_slice() else {
        return Err(Failure::wrong_use("git has to give more than that"));
    };
    let output = call.needed("output", "-o FILE")?;
    // a git before 2.44 leaves %S, %X and %Y as they are
    let label = |place: usize, usual: &str| {
        let given = labels
            .get(place)
            .filter(|label| !label.is_empty() && !label.starts_with('%'));
        given.map_or(usual, String::as_str).to_string()
    };
    let version = |file: &String, label: String| -> Result<Version> {
        Ok(Version {
            content: read(call, file)?,
            file: Some(file.into()),
            label,
        })
    };
    let versions = [
        version(base, label(0, "base"))?,
        version(ours, label(1, "ours"))?,
        version(theirs, label(2, "theirs"))?,
    ];
    let solved = merge_with_choices(&versions, size.parse().ok(), Reading::of(name), &Choices::default())?;
    let merged = &solved.merged;
    write_whole(&output, &merged.content)
        .map_err(|error| Failure::new(format!("the result cannot be written: {error}")))?;
    let shown = one_line(name);
    let [base, ours, _] = &versions;
    match &merged.outcome {
        // rerere asks about the texts with marks that it has kept
        Outcome::Unchecked(_) if has_conflict(base) && has_conflict(ours) => {}
        Outcome::Entries(_) | Outcome::Look(_) | Outcome::NotAll(_) | Outcome::Unchecked(_) | Outcome::Binary => {
            say(format!("{shown}: {}", told(&merged.outcome)))
        }
        Outcome::Mistake(_) => {
            say(format!("{shown}: {}", told(&merged.outcome)));
            // git gives the name from the top of the repository, and says in which folder it was called
            let is_below = std::env::var_os("GIT_PREFIX").is_some_and(|folder| !folder.is_empty());
            let file = if is_below { format!(":/{shown}") } else { shown };
            say(format!(
                "  repair the file or leave it as it is, then: git add {}",
                shell_word(&file)
            ));
        }
        Outcome::Conflict(_) if !solved.open.is_empty() && solved.rest.is_none() => {
            let called_in = std::env::var("GIT_PREFIX").unwrap_or_default();
            let up = "../".repeat(called_in.matches('/').count()) + &shown;
            let from_here = shown.strip_prefix(&called_in).unwrap_or(&up);
            say(format!(
                "{shown}: both sides changed {} in different ways, this names them: {PROGRAM} merge {}",
                plural(solved.open.len(), "place"),
                shell_word(from_here)
            ));
        }
        _ => {}
    }
    Ok(answer(merged))
}

/// On some disks, an error only comes when everything has to be there.
fn write_whole(file: &str, content: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::File::create(file)?;
    file.write_all(content)?;
    file.sync_all()
}

/// True if git has left the marks of a conflict in it.
fn has_conflict(version: &Version) -> bool {
    let mut lines = version.content.split(|byte| *byte == b'\n');
    lines.any(|line| line.starts_with(b"<<<<<<<")) && lines.any(|line| line.starts_with(b">>>>>>>"))
}

fn set_up(call: &Call) -> Result<Answer> {
    if let Some(word) = call.value("base").or(call.value("output")) {
        return Err(Failure::wrong_use(format!(
            "\"{word}\" is one word too many, this needs no file"
        )));
    }
    let is_trial = call.has("dry-run");
    let (scope, place, flag) = if call.has("global") {
        (Scope::Everywhere, "in all repositories of yours", " --global")
    } else {
        (Scope::Repository, "in this repository", "")
    };
    if call.has("uninstall") {
        let reports = uninstall(scope, is_trial)?;
        show(&reports)?;
        say(match (reports.is_empty(), is_trial) {
            (true, _) => format!("{PROGRAM} is not set up {place}, nothing was changed"),
            (_, true) => "nothing was changed, this only shows it".into(),
            _ => format!("git merges without {PROGRAM} {place} again"),
        });
        if scope == Scope::Repository && !is_trial {
            if is_installed()? {
                say_note(format!(
                    "git still uses {PROGRAM} here, because it is set up for all of your repositories"
                ));
            } else if let Some(file) = file_with_lines()? {
                say_note(format!(
                    "the lines of {PROGRAM} in {} stay for your other repositories, '{PROGRAM} merge --uninstall --global' takes them out",
                    visible(&file.to_string_lossy())
                ));
            }
        }
        return Ok(Answer::Fine);
    }
    let installed = install(scope, call.has("json"), is_trial)?;
    show(&installed.reports)?;
    if is_trial && !installed.reports.is_empty() {
        say("nothing was changed, this only shows it");
        return Ok(Answer::Fine);
    }
    let start = if installed.reports.is_empty() {
        "git already merges"
    } else {
        "git now merges"
    };
    let patterns = installed.patterns.join(", ");
    let patterns = patterns
        .rsplit_once(", ")
        .map_or(patterns.clone(), |(others, last)| format!("{others} and {last}"));
    say(format!(
        "{start} {patterns} with {PROGRAM} {place}, '{PROGRAM} merge --uninstall{flag}' takes it back"
    ));
    for pattern in installed.not_used {
        say_note(format!(
            "another rule for {pattern} wins here, so git does not use {PROGRAM} for these files"
        ));
    }
    Ok(Answer::Fine)
}

fn show(reports: &[Report]) -> Result<()> {
    let mut text = String::new();
    for report in reports {
        text.push_str(&format!("{}\n", visible(&report.file.to_string_lossy())));
        for (sign, lines) in [('-', &report.removed), ('+', &report.added)] {
            for line in lines {
                text.push_str(&format!("{sign} {}\n", visible(line)));
            }
        }
    }
    print_bytes(text.as_bytes())
}
