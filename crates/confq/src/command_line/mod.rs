//! Finds the command that is meant, reads its flags and explains mistakes.

mod call;
pub(crate) mod completion;
pub(crate) mod help;
mod mistakes;
mod numbers;
mod shells;

pub(crate) use call::{Call, HIDDEN_VALUE, command_in, corrected, example, shell_word, suggested};

use crate::commands::{self, ALL, Entry, library, look, tool};
use crate::failure::{Answer, Failure, Result};
use crate::language;
use crate::output::{has_printed, print_bytes};
use crate::view::Options;
use clap::{ArgAction, Command};
use confq_core::program::PROGRAM;
use std::process::ExitCode;

/// Runs the command line. Exit codes: 0 fine, 1 a difference, a finding or a conflict, 2 wrong use or an error.
pub fn run() -> ExitCode {
    let mut given = std::env::args_os();
    PROGRAM.set(&given.next().unwrap_or_default());
    let given: Vec<_> = given.collect();
    let arguments: Vec<String> = given.iter().map(|word| word.to_string_lossy().into_owned()).collect();
    let has_json_errors = commands::prints_errors_as_json(&arguments);
    // git gives the names of a file and of its branches, and they are only shown
    let is_from_git =
        arguments.first().is_some_and(|word| word == "merge") && arguments.iter().any(|word| word == "--git");
    if !is_from_git && given.iter().any(|word| word.to_str().is_none()) {
        return show(
            &Failure::new("an argument is not UTF-8 text"),
            PROGRAM.name(),
            has_json_errors,
        );
    }
    if completion::answer_shell(&arguments) {
        return ExitCode::SUCCESS;
    }
    let command = match arguments.first().and_then(|word| commands::find(word)) {
        Some(entry) => format!("{PROGRAM} {}", entry.name),
        None => PROGRAM.to_string(),
    };
    match start(arguments) {
        Ok(Answer::Fine) => ExitCode::SUCCESS,
        Ok(Answer::Different) => ExitCode::from(1),
        Err(failure) => show(&failure, &command, has_json_errors),
    }
}

fn show(failure: &Failure, command: &str, is_json: bool) -> ExitCode {
    failure.show(command);
    if is_json && !has_printed() {
        // if standard output is closed, the text on standard error is left
        let _ = print_bytes(failure.as_json().as_bytes());
    }
    ExitCode::from(if failure.is_difference { 1 } else { 2 })
}

fn start(arguments: Vec<String>) -> Result<Answer> {
    language::remember(&arguments);
    let Some(first) = arguments.first().cloned() else {
        return look::without_file(&Options::with_history());
    };
    if let Some(entry) = commands::find(&first) {
        return run_entry(entry, arguments);
    }
    match first.as_str() {
        "help" => help::show(arguments.get(1..).unwrap_or_default()),
        "-h" | "--help" => help::show(&[]),
        "-V" | "--version" => start(vec!["version".into()]),
        "--tool" => tool::answer(arguments.get(1..).unwrap_or_default()),
        "--library" => library::answer(arguments.get(1..).unwrap_or_default()),
        _ => look::file(arguments),
    }
}

pub(crate) fn run_entry(entry: &Entry, arguments: Vec<String>) -> Result<Answer> {
    match read_call(entry, arguments)? {
        Some(call) => (entry.run)(&call),
        None => help::show(&[entry.name.to_string()]),
    }
}

/// The call with its flags and words, `None` if it asks for the help.
pub(crate) fn read_call(entry: &Entry, arguments: Vec<String>) -> Result<Option<Call>> {
    let protected = numbers::protect(entry.name, &arguments);
    let words = std::iter::once("confq").chain(protected.iter().map(String::as_str));
    let matches = match command().try_get_matches_from(words) {
        Ok(matches) => matches,
        Err(error) if error.kind() == clap::error::ErrorKind::DisplayHelp => return Ok(None),
        Err(error) => return Err(mistakes::explain(&error, entry, &arguments)),
    };
    let Some((_, matches)) = matches.subcommand() else {
        return Err(Failure::wrong_use("the command is missing"));
    };
    let call = Call::new(entry.name, arguments, matches.clone());
    language::check(&call, call.language().as_deref(), &call.files())?;
    Ok(Some(call))
}

/// A call without any words, for functions that need one for their tips.
pub(crate) fn empty_call(entry: &Entry) -> Call {
    let matches = definition(entry).try_get_matches_from([entry.name]);
    Call::new(entry.name, Vec::new(), matches.unwrap_or_default())
}

pub(crate) fn command() -> Command {
    let root = Command::new("confq")
        .disable_help_subcommand(true)
        .subcommand_required(true)
        .args_override_self(true)
        .about("Change YAML, JSON and TOML files without touching anything else in them");
    ALL.iter().fold(root, |root, entry| root.subcommand(definition(entry)))
}

/// Adds what all commands have in common.
fn definition(entry: &Entry) -> Command {
    let command = (entry.define)(Command::new(entry.name))
        .about(format!("{}\n\n{}", entry.summary, entry.text.trim()))
        .override_usage(entry.usage_lines().join("\n       "))
        .args_override_self(true)
        .disable_version_flag(true)
        .disable_help_flag(true)
        .after_help(format!("Examples:\n{}", entry.examples.trim_matches('\n')))
        .arg(
            clap::Arg::new("help")
                .long("help")
                .short('h')
                .action(ArgAction::HelpShort)
                .help("Show this help"),
        );
    command
        // the command itself can say more about a missing word
        .mut_args(|argument| argument.required(false))
        .hide(entry.group.is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_flags_are_defined_in_a_way_that_fits_together() {
        command().debug_assert();
    }
}
