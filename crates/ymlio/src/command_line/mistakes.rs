//! Mistakes on the command line, in words of our own.

use super::call::corrected;
use crate::commands::Entry;
use crate::failure::Failure;
use clap::error::{ContextKind, ContextValue, ErrorKind};
use ymlio_core::suggest::closest;

pub(super) fn explain(error: &clap::Error, entry: &Entry, arguments: &[String]) -> Failure {
    let context = |kind| match error.get(kind) {
        Some(ContextValue::String(text)) => text.clone(),
        Some(ContextValue::Strings(texts)) => texts.join(", "),
        _ => String::new(),
    };
    let word = context(ContextKind::InvalidArg);
    let failure = match error.kind() {
        ErrorKind::UnknownArgument if word.starts_with("--") => unknown_flag(&word, entry, arguments),
        ErrorKind::UnknownArgument if word.starts_with('-') && word.len() > 1 => {
            Failure::wrong_use(format!("unknown shorthand flag: {word}"))
        }
        ErrorKind::UnknownArgument => Failure::wrong_use(format!("\"{word}\" is one argument too many")),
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
    if entry.name == "set" && error.kind() == ErrorKind::UnknownArgument && word.starts_with('-') {
        return failure.tip(format!("if {word} is the value, put -- in front of it"));
    }
    failure
}

fn unknown_flag(word: &str, entry: &Entry, arguments: &[String]) -> Failure {
    let failure = Failure::wrong_use(format!("unknown flag: {word}"));
    let command = (entry.define)(clap::Command::new(entry.name));
    let flags: Vec<String> = command
        .get_arguments()
        .filter_map(|argument| argument.get_long().map(|name| format!("--{name}")))
        .collect();
    let typed = arguments
        .iter()
        .find(|argument| argument.split('=').next() == Some(word));
    match (closest(word, flags.iter().map(String::as_str)), typed) {
        (Some(flag), Some(typed)) => {
            let right = typed.replacen(word, flag, 1);
            failure.tip(format!("did you mean {}", corrected(arguments, typed, &right)))
        }
        _ => failure,
    }
}
