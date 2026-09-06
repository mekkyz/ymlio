//! What a name says about a file. A pipe has no name, so `--language` stands in for one.

use crate::command_line::Call;
use crate::failure::{Failure, Result};
use crate::input::{STANDARD_INPUT, shown_name};
use crate::places::Named;
use std::sync::OnceLock;
use ymlio_core::Tree;
use ymlio_core::suggest::closest;

/// The words for each language, the one for messages first, and a name that stands for it.
const LANGUAGES: [(&[&str], &str); 13] = [
    (&["yaml", "yml"], "input.yml"),
    (&["json"], "input.json"),
    (&["jsonc"], "input.jsonc"),
    (&["json5"], "input.json5"),
    (&["jsonl", "ndjson"], "input.jsonl"),
    (&["toml"], "input.toml"),
    (&["hcl", "nomad"], "input.hcl"),
    (&["tf", "terraform", "tofu"], "input.tf"),
    (&["tfvars"], "input.tfvars"),
    (&["env", "dotenv"], ".env"),
    (&["ini"], "input.ini"),
    (&["gitconfig", "gitmodules"], ".gitconfig"),
    (&["markdown", "md"], "input.md"),
];

/// A file whose words are not in the list, because it often has a password in it.
const NPMRC: (&str, &str) = ("npmrc", ".npmrc");

const FLAG: &str = "--language";

static GIVEN: OnceLock<&str> = OnceLock::new();

/// The first word for each language.
pub(crate) fn words() -> impl Iterator<Item = &'static str> {
    LANGUAGES.iter().filter_map(|(words, _)| words.first().copied())
}

fn name_for(word: &str) -> Option<&'static str> {
    let word = word.trim_start_matches('.').to_lowercase();
    let known = LANGUAGES
        .iter()
        .find(|(words, _)| words.contains(&word.as_str()))
        .map(|(_, name)| *name);
    known.or_else(|| (word == NPMRC.0).then_some(NPMRC.1))
}

/// Before the words are read, because no message about them can show a value of `.env`.
pub(crate) fn remember(arguments: &[String]) {
    let words: Vec<&String> = arguments.iter().take_while(|word| *word != "--").collect();
    // the last one counts
    let given = words.iter().enumerate().rev().find_map(|(place, word)| {
        let (flag, value) = word
            .split_once('=')
            .map_or((word.as_str(), None), |(flag, value)| (flag, Some(value)));
        let is_flag = flag.starts_with("--l") || closest(flag, [FLAG]).is_some();
        let next = || words.get(place + 1).map(|word| word.as_str());
        is_flag.then(|| value.or_else(next)).flatten()
    });
    if let Some(word) = given {
        // a call with a mistyped word stops, and its message hides the values too
        let _ = GIVEN.set(name_for(word).unwrap_or(".env"));
    }
}

/// Stops at a word that is no language, and at a call without a pipe.
pub(crate) fn check(call: &Call, word: Option<&str>, files: &[String]) -> Result<()> {
    let Some(word) = word else {
        return Ok(());
    };
    if name_for(word).is_none() {
        let known: Vec<&str> = words().collect();
        let message = format!("{FLAG} is one of {}, not \"{word}\"", known.join(", "));
        return Err(call.unknown_word(message, word, &known));
    }
    if !files.iter().any(|file| is_pipe(&Named::read(file).file)) {
        let message = format!("{FLAG} is only for standard input, the name of a file says what it is");
        return Err(Failure::wrong_use(message));
    }
    Ok(())
}

/// Also for `<(command)` in a shell.
fn is_pipe(name: &str) -> bool {
    const FOLDERS: [&str; 2] = ["/dev/fd/", "/proc/self/fd/"];
    name == STANDARD_INPUT || name == "/dev/stdin" || FOLDERS.iter().any(|folder| name.starts_with(folder))
}

/// The name that says how a file is read.
pub(crate) fn telling_name(name: &str) -> &str {
    let given = || GIVEN.get().copied();
    let is_shown = name == shown_name(STANDARD_INPUT);
    given().filter(|_| is_shown || is_pipe(name)).unwrap_or(name)
}

/// True for a pipe whose language is given.
pub(crate) fn is_given_for(name: &str) -> bool {
    GIVEN.get().is_some() && is_pipe(name)
}

/// For another command about the same pipe, such as `--language toml`.
pub(crate) fn flag_for(name: &str) -> Option<String> {
    let given = GIVEN.get().filter(|_| is_pipe(name))?;
    let word = LANGUAGES.iter().find(|(_, name)| name == given);
    let word = word.and_then(|(words, _)| words.first()).unwrap_or(&NPMRC.0);
    Some(format!("{FLAG} {word}"))
}

pub(crate) fn is_markdown_name(name: &str) -> bool {
    ymlio_core::is_markdown_name(telling_name(name))
}

pub(crate) fn is_toml_name(name: &str) -> bool {
    ymlio_core::is_toml_name(telling_name(name))
}

pub(crate) fn parse_named<'text>(name: &str, text: &'text str) -> Tree<'text> {
    ymlio_core::parse_named(telling_name(name), text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ymlio_core::Language;

    #[test]
    fn each_word_has_a_language() {
        for word in ["yaml", "YML", ".json", "terraform", "dotenv", ".env", "npmrc", "md"] {
            assert!(name_for(word).is_some(), "{word}");
        }
        for word in ["", "docker", "-"] {
            assert!(name_for(word).is_none(), "{word}");
        }
        let names: Vec<&str> = LANGUAGES.iter().map(|(_, name)| *name).collect();
        let other = |name: &&&str| !Language::of_name(name).is_yaml() || Language::of_name(name).json().is_named();
        assert_eq!(
            names.iter().filter(other).count(),
            names.len() - 2,
            "all but YAML and Markdown"
        );
        assert!(Language::of_name(NPMRC.1).has_passwords());
    }
}
