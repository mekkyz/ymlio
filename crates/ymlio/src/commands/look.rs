//! `ymlio FILE` and only `ymlio`.

use super::ALL;
use super::paths::print_all;
use crate::command_line::{Call, corrected, help, run_entry, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, Source, check_input, explain};
use crate::places::Named;
use crate::view::{Colours, Options, choose, has_person, open};
use clap::ArgMatches;
use std::path::Path;
use ymlio_core::suggest::closest;

/// The flags of `ymlio FILE`.
const FLAGS: [&str; 3] = ["--plain", "--no-mouse", "--theme"];

/// Only `ymlio`, perhaps with flags: a person chooses a file, a script gets the help and the exit code 2.
pub(crate) fn without_file(options: &Options) -> Result<Answer> {
    if !has_person() {
        help::say_front_page();
        return Err(Failure::default());
    }
    if let Some(file) = choose(options)? {
        open(&file, options)?;
    }
    Ok(Answer::Fine)
}

/// `ymlio FILE`: the interactive view for a person, and every value with its path for a script.
pub(crate) fn file(arguments: Vec<String>) -> Result<Answer> {
    let (mut options, names) = read_words(&arguments)?;
    let Some(name) = names.first() else {
        return without_file(&options);
    };
    let is_file = is_file(name);
    if let (true, Some(word)) = (is_file, names.get(1)) {
        let message = format!("\"{word}\" is one argument too many");
        let words: Vec<_> = names.iter().map(|word| shell_word(word)).collect();
        let tip = format!("did you mean ymlio get {}", words.join(" "));
        return Err(Failure::wrong_use(message).tip(tip));
    }
    if !is_file {
        return Err(unknown_command(name, &arguments));
    }
    let named = Named::read(name);
    let call = Call::new("", arguments.clone(), ArgMatches::default());
    if has_person() {
        if named.file == STANDARD_INPUT {
            check_input(&call)?;
        } else if let Err(error) = std::fs::metadata(&named.file) {
            return Err(explain(&call, &named.file, &error));
        }
        (options.line, options.column) = named.line.map_or((None, None), |(line, column)| (Some(line), column));
        open(Path::new(&named.file), &options)?;
        return Ok(Answer::Fine);
    }
    if named.line.is_some() {
        let paths = ALL.iter().find(|entry| entry.name == "paths");
        let words = vec!["paths".to_string(), name.clone()];
        return paths.map_or(Ok(Answer::Fine), |entry| run_entry(entry, words));
    }
    print_all(&Source::read(&call, name)?)?;
    Ok(Answer::Fine)
}

/// Divides the words into the flags of the view and everything else.
fn read_words(arguments: &[String]) -> Result<(Options, Vec<String>)> {
    let (mut options, mut names) = (Options::with_history(), Vec::new());
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        let (flag, value) = match word.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_string())),
            _ => (word.as_str(), None),
        };
        match flag {
            "--plain" | "--no-mouse" if value.is_some() => {
                return Err(Failure::wrong_use(format!("{flag} takes no value")));
            }
            "--plain" => options.is_plain = true,
            "--no-mouse" => options.without_mouse = true,
            "--theme" => {
                let value = value.or_else(|| words.next().cloned()).unwrap_or_default();
                options.colours = match value.as_str() {
                    "dark" => Colours::Dark,
                    "light" => Colours::Light,
                    "terminal" => Colours::Terminal,
                    _ => {
                        let message = format!("--theme is dark, light or terminal, not \"{value}\"");
                        return Err(Failure::wrong_use(message));
                    }
                };
            }
            _ if flag.starts_with('-') && flag.len() > 1 && !is_file(word) => {
                let failure = Failure::wrong_use(format!("unknown flag: {flag}"));
                let similar = closest(flag, FLAGS);
                return Err(match similar {
                    Some(similar) => {
                        let right = word.replacen(flag, similar, 1);
                        failure.tip(format!("did you mean {}", corrected(arguments, word, &right)))
                    }
                    None => failure,
                });
            }
            _ => names.push(word.clone()),
        }
    }
    Ok((options, names))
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
