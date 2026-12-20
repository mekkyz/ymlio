//! The words of a command line: which command is meant, with which flags, and what to say about a mistake.

mod call;
pub(crate) mod completion;
pub(crate) mod help;
mod mistakes;
mod numbers;
mod shells;

pub(crate) use call::{Call, corrected, shell_word};

use crate::commands::{ALL, Entry, look};
use crate::failure::{Answer, Failure, Result};
use crate::view::Options;
use clap::{ArgAction, Command};
use std::process::ExitCode;

/// Runs the command that stands on the command line. The exit code is 0 if everything is fine, 1 for a difference or a
/// finding, and 2 for wrong use or an error.
pub fn run() -> ExitCode {
    let arguments: std::result::Result<Vec<String>, _> = std::env::args_os()
        .skip(1)
        .map(std::ffi::OsString::into_string)
        .collect();
    let Ok(arguments) = arguments else {
        Failure::new("an argument is not UTF-8 text").show("ymlio");
        return ExitCode::from(2);
    };
    if completion::answer_shell(&arguments) {
        return ExitCode::SUCCESS;
    }
    let command = match ALL
        .iter()
        .find(|entry| arguments.first().is_some_and(|word| word == entry.name))
    {
        Some(entry) => format!("ymlio {}", entry.name),
        None => "ymlio".to_string(),
    };
    match start(arguments) {
        Ok(Answer::Fine) => ExitCode::SUCCESS,
        Ok(Answer::Different) => ExitCode::from(1),
        Err(failure) => {
            failure.show(&command);
            ExitCode::from(if failure.is_difference { 1 } else { 2 })
        }
    }
}

fn start(arguments: Vec<String>) -> Result<Answer> {
    let Some(first) = arguments.first().cloned() else {
        return look::without_file(&Options::with_history());
    };
    if let Some(entry) = ALL.iter().find(|entry| entry.name == first) {
        return run_entry(entry, arguments);
    }
    match first.as_str() {
        "help" => help::show(arguments.get(1..).unwrap_or_default()),
        "-h" | "--help" => help::show(&[]),
        "-V" | "--version" => start(vec!["version".into()]),
        _ => look::file(arguments),
    }
}

/// Reads the flags of a command and runs it.
pub(crate) fn run_entry(entry: &Entry, arguments: Vec<String>) -> Result<Answer> {
    let protected = numbers::protect(entry.name, &arguments);
    let words = std::iter::once("ymlio").chain(protected.iter().map(String::as_str));
    let matches = match command().try_get_matches_from(words) {
        Ok(matches) => matches,
        Err(error) if error.kind() == clap::error::ErrorKind::DisplayHelp => {
            return help::show(&[entry.name.to_string()]);
        }
        Err(error) => return Err(mistakes::explain(&error, entry, &arguments)),
    };
    let Some((_, matches)) = matches.subcommand() else {
        return Err(Failure::wrong_use("the command is missing"));
    };
    (entry.run)(&Call::new(entry.name, arguments, matches.clone()))
}

/// The whole command line with all commands, as the help and the tab key need it.
pub(crate) fn command() -> Command {
    let root = Command::new("ymlio")
        .disable_help_subcommand(true)
        .subcommand_required(true)
        .args_override_self(true)
        .about("Take big YAML files apart and put them together again");
    ALL.iter().fold(root, |root, entry| root.subcommand(definition(entry)))
}

/// A command with everything that all commands have in common.
fn definition(entry: &Entry) -> Command {
    let usage = entry.usage.lines().map(|line| format!("ymlio {} {line}", entry.name));
    let usage = usage.collect::<Vec<_>>().join("\n       ");
    let usage = if usage.is_empty() {
        format!("ymlio {}", entry.name)
    } else {
        usage
    };
    let command = (entry.define)(Command::new(entry.name))
        .about(format!("{}\n\n{}", entry.summary, entry.text.trim()))
        .override_usage(usage)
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
    // words are checked by the command itself, which can say more about them
    let is_hidden = entry.group.is_none();
    command.mut_args(|argument| argument.required(false)).hide(is_hidden)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_flags_are_defined_in_a_way_that_fits_together() {
        command().debug_assert();
    }
}
