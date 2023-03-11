//! One use of a command: its flags and its words.

use crate::failure::{Failure, Result};
use clap::ArgMatches;
use clap::parser::ValueSource;
use ymlio_core::suggest::closest;

pub(crate) struct Call {
    name: &'static str,
    /// Everything behind `ymlio`, as it was typed.
    arguments: Vec<String>,
    matches: ArgMatches,
}

impl Call {
    pub(crate) fn new(name: &'static str, arguments: Vec<String>, matches: ArgMatches) -> Call {
        Call {
            name,
            arguments,
            matches,
        }
    }

    /// Such as `ymlio get`.
    pub(crate) fn command(&self) -> String {
        format!("ymlio {}", self.name)
    }

    pub(crate) fn has(&self, flag: &str) -> bool {
        self.matches.get_flag(flag)
    }

    /// True if the flag stands on the command line, with or without a value.
    pub(crate) fn is_given(&self, flag: &str) -> bool {
        self.matches.value_source(flag) == Some(ValueSource::CommandLine)
    }

    pub(crate) fn value(&self, flag: &str) -> Option<String> {
        self.matches
            .get_one::<String>(flag)
            .map(|value| super::numbers::restore(value))
    }

    pub(crate) fn values(&self, name: &str) -> Vec<String> {
        let values = self.matches.get_many::<String>(name).into_iter().flatten();
        values.map(|value| super::numbers::restore(value)).collect()
    }

    /// The word at a place, or an error that names what is missing.
    pub(crate) fn needed(&self, name: &str, shown: &str) -> Result<String> {
        self.value(name)
            .ok_or_else(|| Failure::wrong_use(format!("{shown} is missing")))
    }

    /// Refuses two flags that contradict each other.
    pub(crate) fn only_one(&self, first: &str, second: &str) -> Result<()> {
        if self.is_given(first) && self.is_given(second) {
            return Err(Failure::wrong_use(format!("use --{first} or --{second}, not both")));
        }
        Ok(())
    }

    /// The whole command with another word in place of a wrong one.
    pub(crate) fn corrected(&self, wrong: &str, right: &str) -> String {
        corrected(&self.arguments, wrong, right)
    }

    /// Refuses a word that is none of the known ones, with the command that was probably meant.
    pub(crate) fn unknown_word(&self, message: String, typed: &str, known: &[&str]) -> Failure {
        let failure = Failure::wrong_use(message);
        match closest(typed, known.iter().copied()) {
            Some(similar) => failure.tip(self.did_you_mean(typed, similar)),
            None => failure,
        }
    }

    pub(crate) fn did_you_mean(&self, wrong: &str, right: &str) -> String {
        let command = self.corrected(wrong, right);
        if command == self.corrected("", "") {
            // the wrong word is only a part of one that was typed
            return format!("did you mean {}", shell_word(right));
        }
        format!("did you mean {command}")
    }

    /// The whole command with a flag in front of one of its words.
    pub(crate) fn did_you_mean_with(&self, flag: &str, word: &str) -> String {
        let at = self.arguments.iter().rposition(|argument| argument == word);
        let mut arguments = self.arguments.clone();
        arguments.insert(at.unwrap_or(arguments.len()), flag.to_string());
        format!("did you mean {}", corrected(&arguments, "", ""))
    }

    /// The whole command with one more word behind another one.
    pub(crate) fn with_word_behind(&self, word: &str, new: &str) -> String {
        let at = self.arguments.iter().position(|argument| argument == word);
        let mut arguments = self.arguments.clone();
        arguments.insert(at.map_or(arguments.len(), |at| at + 1), new.to_string());
        corrected(&arguments, "", "")
    }

    /// The whole command with one more flag, which has to stand before a `--`.
    pub(crate) fn with(&self, flag: &str) -> String {
        with_flag(&self.arguments, flag)
    }
}

fn with_flag(arguments: &[String], flag: &str) -> String {
    let end = arguments
        .iter()
        .position(|word| word == "--")
        .unwrap_or(arguments.len());
    let (before, behind) = arguments.split_at_checked(end).unwrap_or((arguments, &[]));
    let mut command = format!("{} {flag}", corrected(before, "", ""));
    for word in behind {
        command.push(' ');
        command.push_str(&shell_word(word));
    }
    command
}

/// Puts another word in place of a wrong one and writes everything as a person can paste it into a shell.
pub(crate) fn corrected(arguments: &[String], wrong: &str, right: &str) -> String {
    const LONGEST: usize = 200;
    let mut is_done = wrong.is_empty();
    let mut words = vec!["ymlio".to_string()];
    for argument in arguments {
        let flag = argument.split_once('=').filter(|(flag, _)| flag.starts_with("--"));
        let word = match flag {
            _ if !is_done && argument == wrong => {
                is_done = true;
                right.to_string()
            }
            Some((flag, value)) if !is_done && value == wrong => {
                is_done = true;
                format!("{flag}={right}")
            }
            _ => argument.clone(),
        };
        words.push(shell_word(&word));
    }
    let command = words.join(" ");
    let is_long = command.chars().count() > LONGEST || command.contains(char::is_control);
    if is_long && !right.is_empty() {
        shell_word(right)
    } else {
        command
    }
}

/// True for a letter that means only itself in a shell.
pub(super) fn is_simple(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || "._-/:@%+=,".contains(letter) || !letter.is_ascii()
}

/// Puts a word in quotes if a shell would read it in another way.
pub(crate) fn shell_word(word: &str) -> String {
    if !word.is_empty() && word.chars().all(is_simple) {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_corrected_command_can_be_pasted() {
        let arguments = |text: &str| text.split(' ').map(str::to_string).collect::<Vec<_>>();
        for (typed, wrong, right, expected) in [
            ("get a.yml web", "web", "services.web", "ymlio get a.yml services.web"),
            ("get a.yml web", "web", "a[0]", "ymlio get a.yml 'a[0]'"),
            ("split a.yml --at=web", "web", "b", "ymlio split a.yml --at=b"),
            ("set a.yml x x", "x", "y", "ymlio set a.yml y x"),
            ("set a.yml b it's", "", "", r"ymlio set a.yml b 'it'\''s'"),
        ] {
            assert_eq!(corrected(&arguments(typed), wrong, right), expected);
        }
        let with = |text: &str| with_flag(&arguments(text), "--yaml");
        assert_eq!(with("set a.yml b c"), "ymlio set a.yml b c --yaml");
        assert_eq!(with("set a.yml b -- -c"), "ymlio set a.yml b --yaml -- -c");
        let long = vec!["set".to_string(), "a.yml".into(), "imgae".into(), "x".repeat(300)];
        assert_eq!(corrected(&long, "imgae", "image"), "image");
        let lines = vec!["set".to_string(), "a.yml".into(), "imgae".into(), "a\nb".into()];
        assert_eq!(corrected(&lines, "imgae", "image"), "image");
    }
}
