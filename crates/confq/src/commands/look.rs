//! `confq FILE` and `confq` alone.

use super::ALL;
use super::paths::print_all;
use crate::command_line::{Call, corrected, help, run_entry, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, Source, check_input, explain, is_settings_file, refuse_other_file};
use crate::language::{self, is_markdown_name};
use crate::output::{is_person_reading, say};
use crate::places::Named;
use crate::view::{Colours, Options, choose, open};
use clap::ArgMatches;
use confq_core::program::PROGRAM;
use confq_core::suggest::closest;
use std::path::Path;

/// The flags of `confq FILE`.
const FLAGS: [&str; 4] = ["--plain", "--no-mouse", "--theme", "--language"];

/// `confq` alone: a person chooses a file, a script gets the help and the exit code 2.
pub(crate) fn without_file(options: &Options) -> Result<Answer> {
    if !is_person_reading() {
        help::say_front_page();
        if has_pipe() {
            say(format!("\n'{PROGRAM} -' reads the file that comes through the pipe."));
        }
        return Err(Failure::default());
    }
    if let Some(file) = choose(options)? {
        open(&file, options)?;
    }
    Ok(Answer::Fine)
}

/// `confq FILE`: the view for a person, every value with its path for a script.
pub(crate) fn file(arguments: Vec<String>) -> Result<Answer> {
    // without this, a wrong command would be blamed on its flags
    if let Some(first) = arguments
        .first()
        .filter(|word| !word.starts_with('-') && !is_file(word))
    {
        return Err(unknown_command(first, &arguments));
    }
    if arguments.iter().skip(1).any(|word| word == "--help" || word == "-h") {
        return help::show(&[]);
    }
    let (mut options, names, language) = read_words(&arguments)?;
    let call = Call::new("", arguments.clone(), ArgMatches::default());
    language::check(&call, language.as_deref(), &names)?;
    let Some(name) = names.first() else {
        return without_file(&options);
    };
    let is_file = is_file(name);
    if let (true, Some(word)) = (is_file, names.get(1)) {
        let message = format!("\"{word}\" is one argument too many");
        if Path::new(word).is_file() {
            let failure = Failure::wrong_use("only one file can be opened at a time");
            let words = [name, word].map(|word| shell_word(word)).join(" ");
            return Err(failure.tip(if name == word {
                String::new()
            } else {
                format!("{PROGRAM} diff {words} compares them")
            }));
        }
        let words: Vec<_> = names.iter().map(|word| shell_word(word)).collect();
        let tip = format!("did you mean {PROGRAM} get {}", words.join(" "));
        return Err(Failure::wrong_use(message).tip(tip));
    }
    if !is_file {
        return Err(unknown_command(name, &arguments));
    }
    let named = Named::read(name);
    // the view would show the values
    if is_person_reading() && !is_settings_file(&named.file) {
        refuse_other_file(&named.file)?;
        if named.file == STANDARD_INPUT {
            check_input(&call)?;
        } else if let Err(error) = std::fs::metadata(&named.file) {
            return Err(explain(&call, &named.file, &error));
        }
        if is_markdown_name(&named.file) {
            Source::read(&call, &named.file)?.check_for_view()?;
        }
        (options.line, options.column) = named.line.map_or((None, None), |(line, column)| (Some(line), column));
        open(Path::new(&named.file), &options)?;
        return Ok(Answer::Fine);
    }
    if named.line.is_some() {
        return run_entry(&super::paths::ENTRY, vec!["paths".to_string(), name.clone()]);
    }
    print_all(&call, name)?;
    Ok(Answer::Fine)
}

/// Takes the flags of the view out of the words.
fn read_words(arguments: &[String]) -> Result<(Options, Vec<String>, Option<String>)> {
    let (mut options, mut names, mut language) = (Options::with_history(), Vec::new(), None);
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
            "--language" => language = value.or_else(|| words.next().cloned()),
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
    Ok((options, names, language))
}

#[cfg(unix)]
fn has_pipe() -> bool {
    let found = rustix::fs::fstat(std::io::stdin());
    found.is_ok_and(|found| rustix::fs::FileType::from_raw_mode(found.st_mode) == rustix::fs::FileType::Fifo)
}

#[cfg(not(unix))]
fn has_pipe() -> bool {
    false
}

/// Also true for a name that looks like a file, so that the message is about a missing file and not about a command.
fn is_file(name: &str) -> bool {
    let file = Named::read(name).file;
    file == "-" || Path::new(&file).exists() || file.contains(['.', '/', '\\'])
}

/// Names that other programs have for a command.
const OTHER_NAMES: [(&str, &[&str]); 10] = [
    ("delete", &["rm", "remove", "del", "unset"]),
    ("rename", &["mv"]),
    ("set", &["add", "put", "change", "update", "replace"]),
    ("get", &["read", "query", "eval"]),
    ("paths", &["list", "ls", "keys", "search", "find", "grep"]),
    ("patch", &["insert"]),
    ("log", &["blame", "history"]),
    ("lint", &["verify", "test", "fix", "repair"]),
    ("combine", &["join", "concat", "cat"]),
    ("", &["view", "open", "show", "look"]),
];

fn unknown_command(name: &str, arguments: &[String]) -> Failure {
    let other = OTHER_NAMES
        .iter()
        .find(|(_, names)| names.contains(&name))
        .map(|(command, _)| *command);
    if let Some(command) = other {
        let failure = Failure::wrong_use(format!("there is no command {name}"));
        // only YAML and JSON files can be opened or patched
        let is_other = arguments.get(1).is_some_and(|file| refuse_other_file(file).is_err());
        let command = match command {
            "" if is_other => "paths",
            "patch" if is_other => "set",
            _ => command,
        };
        let words: Vec<_> = arguments.iter().skip(1).map(|word| shell_word(word)).collect();
        let words: Vec<_> = [PROGRAM.name(), command]
            .into_iter()
            .map(String::from)
            .chain(words)
            .filter(|word| !word.is_empty())
            .collect();
        return failure.tip(format!("did you mean {}", words.join(" ")));
    }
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
