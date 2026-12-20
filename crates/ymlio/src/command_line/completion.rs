//! The tab key: commands, flags, files, and the keys of the file on the command line.

use super::{Call, command, shell_word, shells};
use crate::failure::{Answer, Failure, Result};
use crate::input::decode;
use crate::output::{one_line, plural, print_bytes};
use crate::places::Named;
use clap::{Arg, ArgAction};
use clap_complete::CompleteEnv;
use clap_complete::engine::{ArgValueCompleter, CompletionCandidate, PathCompleter, complete};
use std::ffi::{OsStr, OsString};
use std::sync::OnceLock;
use ymlio_core::text::visible;
use ymlio_core::{Address, DocumentTitle, Kind, NodeId, Step, Tree, is_yaml_name, parse};

/// The scripts ask with this variable.
const VARIABLE: &str = "YMLIO_COMPLETE";
/// The scripts of version 0.1 ask with this word.
const OLD_QUESTION: &str = "__complete";
/// zsh loads a script from its folder at the first tab key, and would only answer the second one without this line.
const FIRST_TAB_OF_ZSH: &str = "[ \"$funcstack[1]\" = _ymlio ] && _clap_dynamic_completer_ymlio \"$@\"\n";
/// Nobody wants to wait for a larger file after the tab key.
const LARGEST: u64 = 20 << 20;

/// The words of the command line that is completed.
static WORDS: OnceLock<Vec<String>> = OnceLock::new();

/// Answers the script of a shell. False if no shell asks.
pub(super) fn answer_shell(arguments: &[String]) -> bool {
    if let Some((question, words)) = arguments.split_first()
        && question == OLD_QUESTION
    {
        let _ = WORDS.set(words.to_vec());
        answer_old_script(words);
        return true;
    }
    if std::env::var_os(VARIABLE).is_none_or(|value| value.is_empty()) {
        return false;
    }
    let start = arguments.iter().take_while(|word| *word != "--").count() + 1;
    let (questions, line) = arguments.split_at_checked(start).unwrap_or((arguments, &[]));
    let line = shells::words_of_bash()
        .filter(|_| !line.is_empty())
        .unwrap_or_else(|| line.to_vec());
    let _ = WORDS.set(line.iter().skip(1).cloned().collect());
    let shell = CompleteEnv::with_factory(command_with_file)
        .shells(shells::ALL)
        .var(VARIABLE)
        .bin("ymlio")
        .completer("ymlio");
    let folder = std::env::current_dir().ok();
    let words = std::iter::once("ymlio").chain(questions.iter().chain(&line).map(String::as_str));
    shell.try_complete(words, folder.as_deref()).unwrap_or(true)
}

/// All commands, and what else can stand behind `ymlio`: a file, with the flags of the view.
fn command_with_file() -> clap::Command {
    let is_wanted = |place: &std::path::Path| place.to_str().is_some_and(is_yaml_name);
    let flag = |name: &'static str, help: &'static str| Arg::new(name).long(name).help(help);
    command()
        .arg(
            Arg::new("file")
                .add(ArgValueCompleter::new(PathCompleter::file().filter(is_wanted)))
                .help("A YAML file to look around in"),
        )
        .arg(flag("plain", "Questions and answers line by line").action(ArgAction::SetTrue))
        .arg(flag("no-mouse", "Leave the mouse to the terminal").action(ArgAction::SetTrue))
        .arg(flag("theme", "The colours").value_parser(["dark", "light", "terminal"]))
}

/// One line for each word, then a line that the old scripts need.
fn answer_old_script(words: &[String]) {
    let line: Vec<OsString> = std::iter::once("ymlio".into())
        .chain(words.iter().map(OsString::from))
        .collect();
    let last = line.len() - 1;
    let folder = std::env::current_dir().ok();
    let found = complete(&mut command_with_file(), line, last, folder.as_deref()).unwrap_or_default();
    let mut text = String::new();
    // these scripts can run a name that looks like a command
    let is_safe = |candidate: &&CompletionCandidate| {
        let value = candidate.get_value().to_string_lossy();
        shell_word(&value) == value
    };
    for candidate in found.iter().filter(is_safe) {
        let help = candidate.get_help().map(ToString::to_string).unwrap_or_default();
        let help = help.lines().next().unwrap_or_default();
        text.push_str(&format!("{}\t{help}\n", candidate.get_value().to_string_lossy()));
    }
    let _ = print_bytes(format!("{text}:0\n").as_bytes());
}

/// Prints the script for a shell.
pub(crate) fn print_script(call: &Call, shell: &str) -> Result<Answer> {
    let shells = shells::ALL;
    let Some(found) = shells.completer(shell) else {
        let known: Vec<&str> = shells.names().collect();
        let message = format!("SHELL is one of {}, not \"{shell}\"", known.join(", "));
        return Err(call.unknown_word(message, shell, &known));
    };
    let mut script = Vec::new();
    found
        .write_registration(VARIABLE, "ymlio", "ymlio", "ymlio", &mut script)
        .map_err(|error| Failure::new(format!("the script cannot be written: {error}")))?;
    if shell == "zsh" {
        script.extend_from_slice(FIRST_TAB_OF_ZSH.as_bytes());
    }
    print_bytes(&script)?;
    Ok(Answer::Fine)
}

pub(crate) fn path_completer() -> ArgValueCompleter {
    ArgValueCompleter::new(complete_path)
}

pub(crate) fn document_completer() -> ArgValueCompleter {
    ArgValueCompleter::new(|word: &OsStr| {
        let word = word.to_string_lossy().to_lowercase();
        let with_file = |tree: &Tree| {
            let titles = (0..tree.documents().len()).map(|number| (number, tree.document_title(number)));
            let is_typed = |title: &DocumentTitle| !(title.kind.clone() + &title.name).contains(char::is_control);
            let titles = titles.filter(move |(_, title)| is_typed(title));
            let names = titles.map(|(number, title)| {
                let name = format!("{}/{}", title.kind, title.name);
                let name = if title.kind.is_empty() || title.name.is_empty() {
                    (number + 1).to_string()
                } else {
                    name
                };
                candidate(name, &format!("line {}", title.line))
            });
            let fits =
                |found: &CompletionCandidate| found.get_value().to_string_lossy().to_lowercase().starts_with(&word);
            names.filter(fits).collect()
        };
        on_named_file(with_file).unwrap_or_default()
    })
}

/// The keys of the file on the command line, one level at a time.
fn complete_path(word: &OsStr) -> Vec<CompletionCandidate> {
    on_named_file(|tree| paths_for(tree, &word.to_string_lossy())).unwrap_or_default()
}

fn on_named_file<Found>(with_file: impl FnOnce(&Tree) -> Found) -> Option<Found> {
    let words = WORDS.get()?;
    let is_small = |name: &&String| {
        std::fs::metadata(Named::read(name).file).is_ok_and(|file| file.is_file() && file.len() < LARGEST)
    };
    let name = words
        .iter()
        .skip(1)
        .filter(|word| !word.starts_with('-'))
        .find(is_small)?;
    let content = std::fs::read(Named::read(name).file).ok()?;
    let tree = parse(decode(name, &content).ok()?);
    Some(with_file(&tree))
}

fn candidate(value: String, help: &str) -> CompletionCandidate {
    CompletionCandidate::new(value).help(Some(visible(help).into_owned().into()))
}

/// Values below the part of the path that is complete. `ports.0` is easier to type in a shell than `ports[0]`.
fn paths_for(tree: &Tree, word: &str) -> Vec<CompletionCandidate> {
    // a shell takes the quotes away, so a key with a dot looks like two
    let typed = typed_form(word).replace('"', "");
    let mut found = fitting(tree, &typed);
    if let [(path, value)] = found.as_slice()
        && !tree.children(*value).count().eq(&0)
    {
        // only one fits, so go on with what is in it
        let below = children(tree, path);
        if path.replace('"', "") == typed {
            found.clear();
        }
        found.extend(below);
    }
    found.sort_by(|one, two| one.0.cmp(&two.0));
    found.dedup_by(|one, two| one.0 == two.0);
    let shown = found
        .into_iter()
        .map(|(path, value)| candidate(path, &short_value(tree, value)));
    shown.collect()
}

/// Goes down as far as the typed text goes, and takes everything there that starts with it.
fn fitting(tree: &Tree, typed: &str) -> Vec<(String, NodeId)> {
    let mut above = String::new();
    loop {
        let below = children(tree, &above);
        let is_complete = |path: &str| {
            let rest = typed.strip_prefix(path.replace('"', "").as_str());
            rest.is_some_and(|rest| rest.starts_with('.'))
        };
        let next = below
            .iter()
            .find(|(path, _)| is_complete(path))
            .map(|(path, _)| path.clone());
        let starts_so = |(path, _): &(String, NodeId)| path.replace('"', "").starts_with(typed);
        let found: Vec<_> = below.into_iter().filter(starts_so).collect();
        match next {
            Some(next) if found.is_empty() => above = next,
            _ => return found,
        }
    }
}

fn typed_form(path: &str) -> String {
    if path.contains('"') {
        path.to_string()
    } else {
        path.replace('[', ".").replace(']', "")
    }
}

/// Everything directly below a path, in all documents.
fn children(tree: &Tree, above: &str) -> Vec<(String, NodeId)> {
    let Ok(address) = above.trim_end_matches('.').parse::<Address>() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for number in 0..tree.documents().len() {
        let Ok(path) = tree.locate(number, &address) else {
            continue;
        };
        let Ok(value) = tree.find(number, &path).and_then(|found| tree.resolve(found.value)) else {
            continue;
        };
        let mut add = |step: Step, value: NodeId| found.push((typed_form(&path.join(step).to_string()), value));
        match tree.node(value).kind {
            Kind::Map => {
                for (key, value) in tree
                    .entries(value)
                    .filter(|(key, _)| tree.node(*key).kind == Kind::Scalar)
                {
                    add(Step::Key(tree.value(key).into_owned()), value);
                }
            }
            Kind::List => tree
                .children(value)
                .enumerate()
                .for_each(|(index, item)| add(Step::Index(index), item)),
            Kind::Scalar | Kind::Alias => {}
        }
    }
    found
}

fn short_value(tree: &Tree, value: NodeId) -> String {
    const LONGEST: usize = 40;
    match tree.node(value).kind {
        Kind::Map => format!("map with {}", plural(tree.entries(value).count(), "key")),
        Kind::List => format!("list with {}", plural(tree.children(value).count(), "item")),
        Kind::Alias => format!("*{}", tree.alias(value)),
        Kind::Scalar => one_line(&tree.value(value), LONGEST),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMPOSE: &str = "name: shop\nservices:\n  web:\n    image: nginx\n    ports: [80, 443]\n  worker: {image: x}\n\"a.b\": {c: 1}\n";

    fn completed(word: &str) -> Vec<String> {
        let tree = parse(COMPOSE);
        let found = paths_for(&tree, word);
        found
            .iter()
            .map(|one| one.get_value().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn the_keys_come_one_level_at_a_time() {
        for (word, expected) in [
            ("", vec!["\"a.b\"", "name", "services"]),
            ("na", vec!["name"]),
            ("ser", vec!["services", "services.web", "services.worker"]),
            ("services", vec!["services.web", "services.worker"]),
            ("services.", vec!["services.web", "services.worker"]),
            ("services.web", vec!["services.web.image", "services.web.ports"]),
            (
                "services.web.ports",
                vec!["services.web.ports.0", "services.web.ports.1"],
            ),
            (
                "services.web.ports[",
                vec!["services.web.ports.0", "services.web.ports.1"],
            ),
            ("services.web.ports.1", vec!["services.web.ports.1"]),
            ("a", vec!["\"a.b\"", "\"a.b\".c"]),
            ("a.b", vec!["\"a.b\".c"]),
            ("a.b.", vec!["\"a.b\".c"]),
            ("\"a.b\".c", vec!["\"a.b\".c"]),
            ("x", vec![]),
            ("services.x.y", vec![]),
        ] {
            assert_eq!(completed(word), expected, "{word}");
        }
    }
}
