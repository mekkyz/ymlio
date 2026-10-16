//! Mistakes on the command line, in our own words.

use super::call::{corrected, without_values};
use crate::commands::Entry;
use crate::failure::Failure;
use crate::places::file_as_path;
use clap::error::{ContextKind, ContextValue, ErrorKind};
use confq_core::program::PROGRAM;
use confq_core::suggest::closest;

pub(super) fn explain(error: &clap::Error, entry: &Entry, arguments: &[String]) -> Failure {
    let context = |kind| match error.get(kind) {
        Some(ContextValue::String(text)) => text.clone(),
        Some(ContextValue::Strings(texts)) => texts.join(", "),
        _ => String::new(),
    };
    let word = context(ContextKind::InvalidArg);
    if error.kind() == ErrorKind::UnknownArgument
        && flags_of(entry).iter().any(|flag| flag == "--format")
        && let Some(failure) = json_of_others(entry.name, arguments, &word)
    {
        return with_dashes(failure, entry, &word);
    }
    let hidden = without_values(entry.name, arguments);
    let arguments = hidden.as_deref().unwrap_or(arguments);
    let is_flag = error.kind() == ErrorKind::UnknownArgument && word.starts_with('-');
    if hidden.is_some() && is_flag && closest(&word, flags_of(entry).iter().map(String::as_str)).is_none() {
        // it can be a password
        return Failure::wrong_use("one of the words is no known flag")
            .tip("put -- in front of a value that starts with -");
    }
    let failure = match error.kind() {
        ErrorKind::UnknownArgument if word.starts_with("--") => unknown_flag(&word, entry, arguments),
        ErrorKind::UnknownArgument if word.starts_with('-') && word.len() > 1 => {
            Failure::wrong_use(format!("unknown shorthand flag: {word}"))
        }
        ErrorKind::UnknownArgument => files_of_shell(entry, arguments)
            .unwrap_or_else(|| Failure::wrong_use(format!("\"{word}\" is one argument too many"))),
        ErrorKind::InvalidValue if context(ContextKind::InvalidValue).is_empty() => {
            let flag = word.split_whitespace().next().unwrap_or_default();
            Failure::wrong_use(format!("flag needs an argument: {flag}"))
        }
        ErrorKind::TooManyValues => {
            let flag = word.split_whitespace().next().unwrap_or_default();
            Failure::wrong_use(format!("{flag} takes no value"))
        }
        _ => {
            let text = error.to_string();
            let sentence = text.lines().next().unwrap_or_default();
            Failure::wrong_use(sentence.strip_prefix("error: ").unwrap_or(sentence))
        }
    };
    if error.kind() == ErrorKind::UnknownArgument && word.starts_with('-') {
        return with_dashes(failure, entry, &word);
    }
    failure
}

fn with_dashes(failure: Failure, entry: &Entry, word: &str) -> Failure {
    let what = match entry.name {
        "set" => "value",
        "rename" => "new key",
        _ => return failure,
    };
    failure.tip(format!("if {word} is the {what}, put -- in front of it"))
}

/// Other programs print JSON with `--json`, `-o json` or `--output=json`. `None` if `word` is something else.
pub(super) fn json_of_others(name: &str, arguments: &[String], word: &str) -> Option<Failure> {
    let flag = match word.split('=').next() {
        Some("-ojson") => "-o",
        flag => flag.unwrap_or(word),
    };
    let count = |(at, argument): (usize, &String)| match argument.as_str() {
        "--json" => Some((at, 1)),
        "-ojson" | "-o=json" | "--output=json" => Some((at, 1)),
        "-o" | "--output" if arguments.get(at + 1).is_some_and(|next| next == "json") => Some((at, 2)),
        _ => None,
    };
    let flags = arguments.iter().take_while(|argument| *argument != "--");
    let (at, count) = flags.enumerate().find_map(count)?;
    if !arguments.get(at)?.starts_with(flag) || !flag.starts_with('-') {
        return None;
    }
    let mut words = arguments.to_vec();
    words.splice(at..at + count, ["--format".to_string(), "json".to_string()]);
    let words = without_values(name, &words).unwrap_or(words);
    let kind = if flag.starts_with("--") {
        "flag"
    } else {
        "shorthand flag"
    };
    let failure = Failure::wrong_use(format!("unknown {kind}: {flag}"));
    Some(failure.tip(format!("did you mean {}", corrected(&words, "", ""))))
}

/// Without quotes, a shell puts several files in place of a pattern.
fn files_of_shell(entry: &Entry, arguments: &[String]) -> Option<Failure> {
    let words = arguments.iter().skip(1).filter(|word| !word.starts_with('-'));
    let words: Vec<String> = words.cloned().collect();
    let (file, others) = words.split_first()?;
    let takes_patterns = matches!(entry.name, "get" | "paths");
    let command = format!("{PROGRAM} {}", entry.name);
    takes_patterns.then(|| file_as_path(&command, file, others)).flatten()
}

fn flags_of(entry: &Entry) -> Vec<String> {
    let command = (entry.define)(clap::Command::new(entry.name));
    let names = command.get_arguments().filter_map(|argument| argument.get_long());
    names.map(|name| format!("--{name}")).collect()
}

fn unknown_flag(word: &str, entry: &Entry, arguments: &[String]) -> Failure {
    let failure = Failure::wrong_use(format!("unknown flag: {word}"));
    let flags = flags_of(entry);
    let typed = arguments
        .iter()
        .find(|argument| argument.split('=').next() == Some(word));
    // --with is the start of --without, and only looks like --path
    let is_start = |flag: &&str| word.len() > "--no".len() && flag.starts_with(word);
    // other linters call it so
    let is_other_word = |flag: &&str| word == "--fix" && *flag == "--repair";
    let known = || flags.iter().map(String::as_str);
    match (
        known()
            .find(|flag| is_start(flag) || is_other_word(flag))
            .or_else(|| closest(word, known())),
        typed,
    ) {
        // behind a -- it is no flag
        (Some(flag), Some(typed)) if flag != word => {
            let right = typed.replacen(word, flag, 1);
            failure.tip(format!("did you mean {}", corrected(arguments, typed, &right)))
        }
        _ => failure,
    }
}
