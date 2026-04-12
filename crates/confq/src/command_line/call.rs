//! One use of a command: its flags and its words.

use crate::failure::{Failure, Result};
use clap::ArgMatches;
use clap::parser::ValueSource;
use confq_core::program::PROGRAM;
use confq_core::suggest::closest;
use std::cell::RefCell;
use std::iter::repeat_n;

pub(crate) struct Call {
    name: &'static str,
    /// Everything after `confq`, as it was typed.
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

    /// Such as `get`.
    pub(crate) fn name(&self) -> &'static str {
        self.name
    }

    /// Such as `confq get`.
    pub(crate) fn command(&self) -> String {
        format!("{PROGRAM} {}", self.name)
    }

    pub(crate) fn has(&self, flag: &str) -> bool {
        self.matches.get_flag(flag)
    }

    /// Also for a flag with a value.
    pub(crate) fn is_given(&self, flag: &str) -> bool {
        self.matches.value_source(flag) == Some(ValueSource::CommandLine)
    }

    pub(crate) fn value(&self, flag: &str) -> Option<String> {
        self.matches
            .get_one::<String>(flag)
            .map(|value| super::numbers::restore(value))
    }

    /// The file that a path of this command is about.
    pub(crate) fn file(&self) -> Option<String> {
        self.value(if self.name == "combine" { "into" } else { "file" })
    }

    pub(crate) fn values(&self, name: &str) -> Vec<String> {
        let values = self.matches.get_many::<String>(name).into_iter().flatten();
        values.map(|value| super::numbers::restore(value)).collect()
    }

    pub(crate) fn needed(&self, name: &str, shown: &str) -> Result<String> {
        self.value(name)
            .ok_or_else(|| Failure::wrong_use(format!("{shown} is missing")))
    }

    pub(crate) fn only_one(&self, first: &str, second: &str) -> Result<()> {
        if self.is_given(first) && self.is_given(second) {
            return Err(Failure::wrong_use(format!("use --{first} or --{second}, not both")));
        }
        Ok(())
    }

    /// The whole command with another word in place of the wrong one, or only this word if the wrong one is there twice.
    pub(crate) fn corrected(&self, wrong: &str, right: &str) -> String {
        if self.is_unclear(wrong) {
            return shell_word(right);
        }
        corrected_from(self.start_of_paths(wrong), &self.arguments, wrong, right)
    }

    /// Behind the name of the command, and behind the file if a path has the same name, because then only the path is wrong.
    fn start_of_paths(&self, wrong: &str) -> usize {
        let start = usize::from(self.arguments.first().is_some_and(|word| word == self.name));
        let words = (1..).zip(&self.arguments).skip(start);
        let mut same = words.filter(|(_, word)| *word == wrong);
        match (same.next(), same.next()) {
            (Some((file, _)), Some(_)) if std::path::Path::new(wrong).exists() => file,
            _ => start,
        }
    }

    /// True if a word is there more than once, so that nobody knows which one is wrong. A VALUE can be equal to a path.
    pub(crate) fn is_unclear(&self, wrong: &str) -> bool {
        self.count(wrong) > 1
    }

    /// How often a word is there, alone or behind a flag such as `--where=`.
    fn count(&self, wrong: &str) -> usize {
        let words = self.arguments.iter().skip(self.start_of_paths(wrong));
        words
            .filter(|word| !wrong.is_empty() && flag_before(word, wrong).is_some())
            .count()
    }

    /// The same with one more word at the end, also if that starts with a minus.
    pub(crate) fn corrected_with(&self, wrong: &str, right: &str, last: &str) -> String {
        let is_flag = last.len() > 1 && last.starts_with('-') && !super::numbers::is_value(last);
        let needs_end = is_flag && !self.arguments.iter().any(|word| word == "--");
        let end = if needs_end { "-- " } else { "" };
        format!("{} {end}{}", self.corrected(wrong, right), shell_word(last))
    }

    /// The same without one flag.
    pub(crate) fn corrected_without(&self, flag: &str, wrong: &str, right: &str) -> String {
        if self.is_unclear(wrong) {
            return shell_word(right);
        }
        let others = self.arguments.iter().filter(|word| *word != flag).cloned();
        corrected_from(self.start_of_paths(wrong), &others.collect::<Vec<_>>(), wrong, right)
    }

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
            // the wrong word is only a part of an argument
            return format!("did you mean {}", shell_word(right));
        }
        format!("did you mean {command}")
    }

    /// The whole command with the same path or condition corrected wherever it is.
    pub(crate) fn did_you_mean_everywhere(&self, wrong: &str, right: &str) -> String {
        let count = self.count(wrong);
        if count < 2 || self.is_value(wrong) {
            return self.did_you_mean(wrong, right);
        }
        let command = self.corrected_words(&vec![(wrong, right); count]);
        format!("did you mean {}", command.unwrap_or_else(|| shell_word(right)))
    }

    /// True for a VALUE of `set`.
    fn is_value(&self, word: &str) -> bool {
        if self.name != "set" {
            return false;
        }
        let words = self.values("words");
        // FILE:LINE has a value and no path
        words.iter().rev().step_by(2).any(|value| value == word)
    }

    /// The whole command with several other words, `None` if a wrong one is there more often than it is corrected.
    pub(crate) fn corrected_words(&self, words: &[(&str, &str)]) -> Option<String> {
        let mut arguments = self.arguments.clone();
        for (wrong, right) in words {
            if self.count(wrong) > words.iter().filter(|(other, _)| other == wrong).count() {
                return None;
            }
            if let Some((word, flag)) = arguments
                .iter_mut()
                .skip(self.start_of_paths(wrong))
                .find_map(|word| flag_before(word, wrong).map(str::to_string).map(|flag| (word, flag)))
            {
                *word = flag + right;
            }
        }
        Some(corrected(&arguments, "", ""))
    }

    /// The whole command with other words, each in place of the last one that is the wrong one.
    pub(crate) fn corrected_from_the_end(&self, words: &[(&str, &str)]) -> String {
        let mut arguments = self.arguments.clone();
        for (wrong, right) in words {
            if self.count(wrong) > words.iter().filter(|(other, _)| other == wrong).count() {
                return shell_word(right);
            }
            let Some(at) = arguments.iter().rposition(|word| word == wrong) else {
                continue;
            };
            arguments.remove(at);
            if right.starts_with('-') && !arguments.iter().any(|word| word == "--") {
                arguments.extend(["--".to_string(), (*right).to_string()]);
            } else {
                arguments.insert(at, (*right).to_string());
            }
        }
        corrected(&arguments, "", "")
    }

    /// The whole command with other flags and words in place of a flag and its value.
    pub(crate) fn did_you_mean_flag(&self, (flag, word): (&str, &str), right: &[&str]) -> String {
        let mut arguments = self.arguments.clone();
        let right = right.iter().map(ToString::to_string);
        let joined = format!("{flag}={word}");
        if let Some(at) = arguments.iter().position(|argument| *argument == joined) {
            arguments.splice(at..=at, right);
        } else if let Some(at) = arguments.windows(2).position(|pair| pair == [flag, word]) {
            arguments.splice(at..at + 2, right);
        }
        format!("did you mean {}", corrected(&arguments, "", ""))
    }

    /// The whole command with a flag in front of one of its words.
    pub(crate) fn did_you_mean_with(&self, flag: &str, word: &str) -> String {
        let at = self.arguments.iter().rposition(|argument| argument == word);
        let mut arguments = self.arguments.clone();
        arguments.insert(at.unwrap_or(arguments.len()), flag.to_string());
        format!("did you mean {}", corrected(&arguments, "", ""))
    }

    /// The whole command with another path and one more condition.
    pub(crate) fn with_condition(&self, typed: &str, path: &str, condition: &str) -> String {
        let correct = |word: &String| if word == typed { path } else { word }.to_string();
        let arguments: Vec<String> = self.arguments.iter().map(correct).collect();
        with_flag(&arguments, &format!("--where {}", shell_word(condition)))
    }

    /// The tip for a key that is missing, empty for `--tag`, which adds nothing.
    pub(crate) fn create_adds_it(&self) -> String {
        if self.has("tag") {
            return String::new();
        }
        format!("{} adds it", self.with("--create"))
    }

    /// The whole command with one more flag, in front of a `--`.
    pub(crate) fn with(&self, flag: &str) -> String {
        with_flag(&self.arguments, flag)
    }
}

/// What stands in front of a word: nothing, or a flag such as `--without=`.
fn flag_before<'word>(word: &'word str, wrong: &str) -> Option<&'word str> {
    let flag = word.strip_suffix(wrong)?;
    (flag.is_empty() || flag.starts_with("--") && flag.ends_with('=')).then_some(flag)
}

thread_local! {
    static SUGGESTED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static EXAMPLES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Remembers the corrected command for `--format json`, because a tip has words around it.
pub(crate) fn suggested(command: String) -> String {
    SUGGESTED.with_borrow_mut(|all| all.push(command.clone()));
    command
}

/// Remembers a tip whose command is no correction: one for the first of several documents, or one that writes in spite of a stop.
pub(crate) fn example(tip: String) -> String {
    EXAMPLES.with_borrow_mut(|all| all.push(tip.clone()));
    tip
}

/// What was typed, corrected and with all its flags, if the tip has it. `None` for any other command, because a script could run it.
pub(crate) fn command_in(tip: &str) -> Option<String> {
    if EXAMPLES.with_borrow(|all| all.iter().any(|one| one == tip)) {
        return None;
    }
    let meant = tip
        .strip_prefix("did you mean ")
        .filter(|rest| rest.starts_with(&format!("{PROGRAM} ")));
    let longest = || {
        SUGGESTED.with_borrow(|all| {
            let found = all.iter().filter(|command| tip.contains(command.as_str()));
            found.max_by_key(|command| command.len()).cloned()
        })
    };
    meant.map(str::to_string).or_else(longest)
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
    suggested(command)
}

/// The command with one word replaced, ready to paste into a shell.
pub(crate) fn corrected(arguments: &[String], wrong: &str, right: &str) -> String {
    corrected_from(0, arguments, wrong, right)
}

/// The same without a look at the words before `start`.
fn corrected_from(start: usize, arguments: &[String], wrong: &str, right: &str) -> String {
    const LONGEST: usize = 200;
    let mut is_done = wrong.is_empty();
    let mut words = vec![PROGRAM.to_string()];
    for (number, argument) in arguments.iter().enumerate() {
        let flag = argument.split_once('=').filter(|(flag, _)| flag.starts_with("--"));
        let word = match flag {
            _ if number < start => argument.clone(),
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
        suggested(command)
    }
}

/// True for a letter without a meaning of its own in a shell.
pub(super) fn is_simple(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || "._-/:@%+=,".contains(letter) || !letter.is_ascii()
}

/// Puts a word in quotes if a shell needs them, if possible in a form that PowerShell reads in the same way.
pub(crate) fn shell_word(word: &str) -> String {
    // PowerShell also takes the curly ones as quotes
    let is_single = |letter: char| "'‘’‚‛".contains(letter);
    let is_plain = |letter: char| letter.is_alphanumeric() || "._-/:@%+=,".contains(letter);
    // it splits -Da.b, and a comma at an end is an error
    let is_split = word.starts_with('-') && !word.starts_with("--") && word.contains(['.', ',']);
    let is_operator = word.starts_with(['@', ',']) || word.ends_with(',');
    if !word.is_empty() && !is_split && !is_operator && word.chars().all(is_plain) {
        word.to_string()
    } else if !word.contains(is_single) {
        format!("'{word}'")
    } else if !word.contains(|letter| "\"“”„$`\\!%".contains(letter)) {
        format!("\"{word}\"")
    } else if cfg!(windows) {
        let times = |letter| 1 + usize::from(is_single(letter));
        let doubled = word.chars().flat_map(|letter| repeat_n(letter, times(letter)));
        format!("'{}'", doubled.collect::<String>())
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_means_the_same_in_every_shell() {
        for (word, expected) in [
            ("nginx:1.29", "nginx:1.29"),
            ("boolean-word,lost-zero", "boolean-word,lost-zero"),
            ("", "''"),
            ("a b", "'a b'"),
            ("a[0]", "'a[0]'"),
            ("$HOME", "'$HOME'"),
            ("it's", "\"it's\""),
            ("don’t", "\"don’t\""),
            ("“a”", "'“a”'"),
            ("@home", "'@home'"),
            ("a@b", "a@b"),
            ("-n", "-n"),
            ("--output=a.yml", "--output=a.yml"),
            ("-Dfile.encoding=UTF-8", "'-Dfile.encoding=UTF-8'"),
            ("a,", "'a,'"),
            ("größe", "größe"),
            ("a\u{a0}b", "'a\u{a0}b'"),
        ] {
            assert_eq!(shell_word(word), expected);
        }
        let price = if cfg!(windows) { "'it''s $5'" } else { r"'it'\''s $5'" };
        assert_eq!(shell_word("it's $5"), price);
    }

    #[test]
    fn a_corrected_command_can_be_pasted() {
        let arguments = |text: &str| text.split(' ').map(str::to_string).collect::<Vec<_>>();
        for (typed, wrong, right, expected) in [
            ("get a.yml web", "web", "services.web", "confq get a.yml services.web"),
            ("get a.yml web", "web", "a[0]", "confq get a.yml 'a[0]'"),
            ("split a.yml --at=web", "web", "b", "confq split a.yml --at=b"),
            ("set a.yml x x", "x", "y", "confq set a.yml y x"),
            ("set a.yml b it's", "", "", "confq set a.yml b \"it's\""),
        ] {
            assert_eq!(corrected(&arguments(typed), wrong, right), expected);
        }
        let with = |text: &str| with_flag(&arguments(text), "--yaml");
        assert_eq!(with("set a.yml b c"), "confq set a.yml b c --yaml");
        assert_eq!(with("set a.yml b -- -c"), "confq set a.yml b --yaml -- -c");
        let long = vec!["set".to_string(), "a.yml".into(), "imgae".into(), "x".repeat(300)];
        assert_eq!(corrected(&long, "imgae", "image"), "image");
        let lines = vec!["set".to_string(), "a.yml".into(), "imgae".into(), "a\nb".into()];
        assert_eq!(corrected(&lines, "imgae", "image"), "image");
    }
}
