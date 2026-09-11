//! Tab completion: commands, flags, files, and the keys of the file on the command line.

use super::{Call, command, shell_word, shells};
use crate::failure::{Answer, Failure, Result};
use crate::files::read_content;
use crate::input::{decode, is_known_name, yaml_of};
use crate::output::{one_line, plural, print_bytes};
use crate::places::{Named, document_name};
use clap::{Arg, ArgAction};
use clap_complete::CompleteEnv;
use clap_complete::engine::{ArgValueCompleter, CompletionCandidate, PathCompleter, complete};
use confq_core::program::PROGRAM;
use confq_core::text::visible;
use confq_core::{Address, Kind, NodeId, Path, Step, Tree, parse_named};
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::sync::OnceLock;

/// The scripts of version 0.1 ask with this word.
const OLD_QUESTION: &str = "__complete";
/// Reading a larger file takes too long for the tab key.
const LARGEST: u64 = 20 << 20;

/// The words that were typed after `confq`.
static WORDS: OnceLock<Vec<String>> = OnceLock::new();

/// The scripts ask with this variable.
fn variable() -> &'static str {
    if PROGRAM.is_old() {
        "YMLIO_COMPLETE"
    } else {
        "CONFQ_COMPLETE"
    }
}

fn is_asked() -> bool {
    std::env::var_os(variable()).is_some_and(|value| !value.is_empty())
}

/// zsh loads the script at the first tab key, and without this line only the second one gets an answer.
fn first_tab_of_zsh() -> String {
    format!("[ \"$funcstack[1]\" = _{PROGRAM} ] && _clap_dynamic_completer_{PROGRAM} \"$@\"\n")
}

/// Answers the script of a shell. False if no shell asks.
pub(super) fn answer_shell(arguments: &[String]) -> bool {
    if let Some((question, words)) = arguments.split_first()
        && question == OLD_QUESTION
    {
        let _ = WORDS.set(words.to_vec());
        answer_old_script(words);
        return true;
    }
    // pnpm, and npm on Windows, start both commands under one name, so the question has the right one
    let typed = PROGRAM.name();
    if !is_asked() {
        PROGRAM.set(OsStr::new(if PROGRAM.is_old() { "confq" } else { "ymlio" }));
    }
    if !is_asked() {
        PROGRAM.set(OsStr::new(typed));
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
        .var(variable())
        .bin(PROGRAM.name())
        .completer(PROGRAM.name());
    let folder = std::env::current_dir().ok();
    let words = std::iter::once("confq").chain(questions.iter().chain(&line).map(String::as_str));
    shell.try_complete(words, folder.as_deref()).unwrap_or(true)
}

/// All commands, and `confq FILE` with its flags.
fn command_with_file() -> clap::Command {
    let is_wanted = |place: &std::path::Path| place.to_str().is_some_and(is_known_name);
    let flag = |name: &'static str, help: &'static str| Arg::new(name).long(name).help(help);
    command()
        .arg(
            Arg::new("file")
                .add(ArgValueCompleter::new(PathCompleter::file().filter(is_wanted)))
                .help("A YAML file to look around in"),
        )
        .arg(flag("plain", "Questions and answers line by line").action(ArgAction::SetTrue))
        .arg(flag("no-mouse", "Leave the mouse to the terminal").action(ArgAction::SetTrue))
        .arg(flag("language", "What standard input is").add(language_completer()))
        .arg(flag("theme", "The colours").value_parser(["dark", "light", "terminal"]))
}

/// One line for each candidate, and `:0` at the end.
fn answer_old_script(words: &[String]) {
    let line: Vec<OsString> = std::iter::once("confq".into())
        .chain(words.iter().map(OsString::from))
        .collect();
    let last = line.len() - 1;
    let folder = std::env::current_dir().ok();
    let found = complete(&mut command_with_file(), line, last, folder.as_deref()).unwrap_or_default();
    let mut text = String::new();
    // the old scripts put no quotes around a name, so it could run as a command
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

pub(crate) fn print_script(call: &Call, shell: &str) -> Result<Answer> {
    let shells = shells::ALL;
    let Some(found) = shells.completer(shell) else {
        let known: Vec<&str> = shells.names().collect();
        let message = format!("SHELL is one of {}, not \"{shell}\"", known.join(", "));
        return Err(call.unknown_word(message, shell, &known));
    };
    let mut script = Vec::new();
    let name = PROGRAM.name();
    found
        .write_registration(variable(), name, name, name, &mut script)
        .map_err(|error| Failure::new(format!("the script cannot be written: {error}")))?;
    if shell == "zsh" {
        script.extend_from_slice(first_tab_of_zsh().as_bytes());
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
        on_named_file(|tree| documents_for(tree, &word)).unwrap_or_default()
    })
}

pub(crate) fn language_completer() -> ArgValueCompleter {
    ArgValueCompleter::new(|word: &OsStr| {
        let word = word.to_string_lossy().to_lowercase();
        let fitting = crate::language::words().filter(|known| known.starts_with(&word));
        fitting.map(CompletionCandidate::new).collect()
    })
}

fn documents_for(tree: &Tree, word: &str) -> Vec<CompletionCandidate> {
    let mut found = Vec::new();
    for number in 0..tree.documents().len() {
        let title = tree.document_title(number);
        let name = document_name(&title, number);
        // nobody can type a control character
        let has_control = [&title.kind, &title.name]
            .iter()
            .any(|text| text.contains(char::is_control));
        if !has_control && name.to_lowercase().starts_with(word) {
            found.push(candidate(name, &format!("line {}", title.line)));
        }
    }
    found
}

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
    let file = Named::read(name).file;
    let content = read_content(std::path::Path::new(&file)).ok()?;
    let tree = parse_named(&file, yaml_of(&file, decode(name, &content).ok()?));
    Some(with_file(&tree))
}

fn candidate(value: String, help: &str) -> CompletionCandidate {
    CompletionCandidate::new(value).help(Some(visible(help).into_owned().into()))
}

/// The paths that go on from a typed one. `ports.0` is easier to type in a shell than `ports[0]`.
fn paths_for(tree: &Tree, word: &str) -> Vec<CompletionCandidate> {
    if let Some(found) = behind_star(tree, word) {
        return found;
    }
    // a shell takes the quotes away, so a key with a dot looks like two
    let typed = typed_form(word).replace('"', "");
    let mut found = fitting(tree, &typed);
    if let [(path, value)] = found.as_slice()
        && tree.children(*value).next().is_some()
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

/// The keys that the entries of a `[*]` have, and any key below a `[**]`. `None` without a star.
fn behind_star(tree: &Tree, word: &str) -> Option<Vec<CompletionCandidate>> {
    let (start, rest) = word.split_at_checked(word.rfind("*]")? + 2)?;
    let (steps, typed) = rest.rsplit_once('.').unwrap_or((rest, ""));
    let above = format!("{start}{steps}");
    let is_any_depth = above.ends_with("[**]");
    let address: Address = above.strip_suffix("[**]").unwrap_or(&above).parse().ok()?;
    let numbers = 0..tree.documents().len();
    let places = numbers
        .filter_map(|number| tree.matches(number, &address).ok())
        .flatten();
    let values = places.filter_map(|place| tree.resolve(place.found?.value).ok());
    let maps: Vec<NodeId> = if is_any_depth {
        values.flat_map(|value| tree.below(value)).collect()
    } else {
        values.collect()
    };
    let mut found = BTreeMap::new();
    for (key, value) in maps.into_iter().flat_map(|map| tree.entries(map)) {
        if tree.node(key).kind != Kind::Scalar || tree.is_merge_key(key) {
            continue;
        }
        let key = tree.value(key);
        if key.starts_with(typed.trim_start_matches('"')) {
            found
                .entry(Path::from_iter([Step::Key(key.into_owned())]).to_string())
                .or_insert(value);
        }
    }
    let shown = found
        .into_iter()
        .map(|(key, value)| candidate(format!("{above}.{key}"), &short_value(tree, value)));
    Some(shown.collect())
}

/// All paths that start with the typed one, on the level where it ends.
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
                for (key, value) in tree.entries(value) {
                    if let Some(name) = tree.key_name(key) {
                        add(Step::Key(name.into_owned()), value);
                    }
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
        Kind::Scalar if tree.hides_values() => String::new(),
        Kind::Scalar => one_line(&tree.value(value), LONGEST),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMPOSE: &str = "name: shop\nservices:\n  web:\n    image: nginx\n    ports: [80, 443]\n  worker: {image: x}\n\"a.b\": {c: 1}\n";

    fn completed(word: &str) -> Vec<String> {
        let tree = confq_core::parse(COMPOSE);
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
            ("services[*].", vec!["services[*].image", "services[*].ports"]),
            ("services[*]", vec!["services[*].image", "services[*].ports"]),
            ("services[*].i", vec!["services[*].image"]),
            ("services[*].x", vec![]),
            ("[*].web.p", vec!["[*].web.ports"]),
            ("[**].w", vec!["[**].web", "[**].worker"]),
            ("[**].web.i", vec!["[**].web.image"]),
            ("services[**].p", vec!["services[**].ports"]),
            ("[*]", vec!["[*].c", "[*].web", "[*].worker"]),
            ("nothing[*].", vec![]),
        ] {
            assert_eq!(completed(word), expected, "{word}");
        }
    }
}
