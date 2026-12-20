//! `ymlio FILE` and only `ymlio`.

use super::ALL;
use super::paths::print_all;
use crate::command_line::{Call, corrected, help, run_entry, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::input::Source;
use crate::places::Named;
use clap::ArgMatches;
use std::path::Path;
use ymlio_core::suggest::closest;

/// Only `ymlio`: a script gets the help and the exit code 2.
pub(crate) fn without_file() -> Result<Answer> {
    help::say_front_page();
    Err(Failure::default())
}

/// `ymlio FILE`: every value with its path.
///
/// The interactive view belongs here: it opens if `is_person_reading()` and if there is no `--plain`.
pub(crate) fn file(arguments: Vec<String>) -> Result<Answer> {
    let is_flag = |word: &&String| word.starts_with('-') && word.len() > 1;
    if let Some(flag) = arguments.iter().find(|word| is_flag(word) && *word != "--plain") {
        return Err(Failure::wrong_use(format!("unknown flag: {flag}")));
    }
    let names: Vec<&String> = arguments.iter().filter(|word| !is_flag(word)).collect();
    let Some(name) = names.first() else {
        return without_file();
    };
    let is_file = is_file(name);
    if let (true, Some(word)) = (is_file, names.get(1)) {
        let message = format!("\"{word}\" is one argument too many");
        return Err(Failure::wrong_use(message).tip(format!("did you mean ymlio get {}", words(&names))));
    }
    if !is_file {
        return Err(unknown_command(name, &arguments));
    }
    let call = Call::new("", arguments.clone(), ArgMatches::default());
    if Named::read(name).line.is_some() {
        let mut arguments = arguments;
        arguments.retain(|word| word != "--plain");
        arguments.insert(0, "paths".into());
        let paths = ALL.iter().find(|entry| entry.name == "paths");
        return paths.map_or(Ok(Answer::Fine), |entry| run_entry(entry, arguments));
    }
    print_all(&Source::read(&call, name)?)?;
    Ok(Answer::Fine)
}

fn words(words: &[&String]) -> String {
    let quoted: Vec<_> = words.iter().map(|word| shell_word(word)).collect();
    quoted.join(" ")
}

/// A word that looks like a file gets the message about a missing file, and not the one about commands.
fn is_file(name: &str) -> bool {
    let file = Named::read(name).file;
    file == "-" || Path::new(&file).exists() || file.contains(['.', '/', '\\'])
}

fn unknown_command(name: &str, arguments: &[String]) -> Failure {
    let names = ALL.iter().filter(|entry| entry.group.is_some()).map(|entry| entry.name);
    let failure = Failure::wrong_use(format!(
        "unknown command \"{name}\", and there is no file with this name"
    ));
    match closest(name, names.chain(["help"])) {
        Some(similar) => {
            let right = corrected(arguments, name, similar);
            failure.tip(format!("did you mean {right}"))
        }
        None => failure,
    }
}
