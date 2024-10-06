//! Finds the value that is meant: by its path or its line, and in one of several documents.

use crate::command_line::{Call, completion};
use crate::failure::{Failure, Result};
use crate::files::read_content;
use crate::input::{Source, is_same_file};
use clap::{Arg, ArgAction, Command};
use std::borrow::Cow;
use ymlio_core::suggest::{closest, from_other_tools, paths};
use ymlio_core::{Address, DocumentTitle, Kind, Path, Problem, Tree, is_yaml_name};

/// A file with a line and a column if they are given, as in `compose.yml:14:7`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Named {
    pub(crate) file: String,
    pub(crate) line: Option<(usize, Option<usize>)>,
}

impl Named {
    /// An existing file with exactly this name wins.
    pub(crate) fn read(text: &str) -> Named {
        Named::read_with(text, |name| std::fs::symlink_metadata(name).is_ok())
    }

    fn read_with(text: &str, exists: impl Fn(&str) -> bool) -> Named {
        let whole = Named {
            file: text.to_string(),
            line: None,
        };
        let with_line = |file: &str, line| Named {
            file: file.to_string(),
            line: Some(line),
        };
        let Some((before, last)) = split_number(text).filter(|_| !exists(text)) else {
            return whole;
        };
        match split_number(before).filter(|_| !exists(before)) {
            Some((file, line)) => with_line(file, (line, Some(last))),
            None => with_line(before, (last, None)),
        }
    }
}

/// Takes `:14` off the end.
fn split_number(text: &str) -> Option<(&str, usize)> {
    let (before, digits) = text.rsplit_once(':')?;
    let is_number = !before.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
    let number = digits.parse().ok().filter(|number| is_number && *number > 0)?;
    Some((before, number))
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Wanted {
    Path {
        typed: String,
        address: Address,
    },
    Line {
        typed: String,
        line: usize,
        column: Option<usize>,
    },
}

impl Wanted {
    pub(crate) fn path(call: &Call, typed: &str) -> Result<Wanted> {
        let address = typed.parse().map_err(|problem| {
            let failure = wrong_path(problem);
            match in_named_file(call, typed) {
                Some(path) => failure.only_tip(call.did_you_mean(typed, &path.to_string())),
                None => failure,
            }
        })?;
        Ok(Wanted::Path {
            typed: typed.to_string(),
            address,
        })
    }

    /// The value of `FILE:LINE`, `None` without a line.
    pub(crate) fn line(typed: &str, named: &Named) -> Option<Wanted> {
        let (line, column) = named.line?;
        Some(Wanted::Line {
            typed: typed.to_string(),
            line,
            column,
        })
    }

    /// The value for a command with `FILE PATH` or `FILE:LINE`.
    pub(crate) fn of(call: &Call, word: &str, named: &Named) -> Result<Wanted> {
        match (Wanted::line(word, named), call.value("path")) {
            (Some(_), Some(path)) => Err(Failure::wrong_use(format!(
                "{word} already names a value, so \"{path}\" is one argument too many"
            ))),
            (Some(line), None) => Ok(line),
            (None, Some(path)) => Wanted::path(call, &path),
            (None, None) => Err(
                match word
                    .rsplit_once(':')
                    .filter(|(file, _)| std::path::Path::new(file).is_file())
                {
                    Some((_, "0")) => Failure::wrong_use(format!("{word} is not a line, the first one is 1")),
                    Some((file, end)) => Failure::wrong_use(format!("{end} is not a line of {file}"))
                        .tip(format!("a line is a number, such as {file}:14")),
                    None => Failure::wrong_use("PATH is missing").tip(format!("a line works too, such as {word}:14")),
                },
            ),
        }
    }
}

/// A path as other tools write it, if the file on the command line has a value there.
fn in_named_file(call: &Call, typed: &str) -> Option<Path> {
    let path = from_other_tools(typed)?;
    let content = read_content(std::path::Path::new(&Named::read(&call.value("file")?).file)).ok()?;
    let tree = ymlio_core::parse(std::str::from_utf8(&content).ok()?);
    let is_there = |number| tree.find(number, &path).is_ok();
    (0..tree.documents().len()).any(is_there).then_some(path)
}

/// A mistake in a path is wrong use and no problem of the file.
pub(crate) fn wrong_path(problem: Problem) -> Failure {
    Failure::wrong_use(problem.message).tip(problem.hint)
}

/// An error if it is not clear, such as for a key that appears twice.
pub(crate) fn has_value(tree: &Tree, document: usize, address: &Address) -> ymlio_core::Result<bool> {
    match tree
        .locate(document, address)
        .and_then(|path| tree.find(document, &path))
    {
        Ok(_) => Ok(true),
        Err(problem) if problem.is_missing() => Ok(false),
        Err(problem) => Err(problem),
    }
}

/// True if a key `*` is missing. Whoever types it hardly wants a new key with this name.
pub(crate) fn misses_star(tree: &Tree, document: usize, address: &Address) -> bool {
    let path = tree.locate(document, address).unwrap_or_default();
    let mut around = Path::default();
    for step in path.steps() {
        around = around.join(step.clone());
        if tree.find(document, &around).is_err() {
            return step.as_key() == Some("*");
        }
    }
    false
}

/// The name that `--document` takes: `kind/name`, or the number if a document has none.
pub(crate) fn document_name(title: &DocumentTitle, number: usize) -> String {
    if title.kind.is_empty() || title.name.is_empty() {
        (number + 1).to_string()
    } else {
        format!("{}/{}", title.kind, title.name)
    }
}

/// Which documents of a file are meant.
#[derive(Clone, Default, Debug)]
pub(crate) struct Choice {
    document: Option<String>,
    has_all: bool,
    conditions: Vec<Condition>,
}

/// `--where kind=Deployment`.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Condition {
    typed: String,
    address: Address,
    value: String,
}

impl Choice {
    pub(crate) fn flag(command: Command) -> Command {
        command.arg(
            Arg::new("document")
                .long("document")
                .value_name("NUMBER|NAME")
                .allow_hyphen_values(true)
                .add(completion::document_completer())
                .help("One of several documents: a number, or a\nname such as Deployment/web"),
        )
    }

    pub(crate) fn flags_for_changes(command: Command) -> Command {
        Choice::flag(command)
            .arg(
                Arg::new("where")
                    .long("where")
                    .value_name("PATH=VALUE")
                    .action(ArgAction::Append)
                    .allow_hyphen_values(true)
                    .help("All documents with this value, such as\nkind=Deployment. It can be given again"),
            )
            .arg(
                Arg::new("all-documents")
                    .long("all-documents")
                    .action(ArgAction::SetTrue)
                    .help("Every document that has the path"),
            )
    }

    pub(crate) fn of(call: &Call) -> Result<Choice> {
        let document = call.value("document");
        if let Some(wanted) = &document {
            let is_number = wanted.bytes().all(|byte| byte.is_ascii_digit()) && !wanted.is_empty();
            let has_name = wanted
                .split_once('/')
                .is_some_and(|(kind, name)| !kind.is_empty() && !name.is_empty());
            if !is_number && !has_name {
                return Err(Failure::wrong_use(format!(
                    "--document is a number or kind/name such as Deployment/web, not \"{wanted}\""
                )));
            }
        }
        Ok(Choice {
            document,
            ..Choice::default()
        })
    }

    pub(crate) fn of_changes(call: &Call) -> Result<Choice> {
        call.only_one("document", "all-documents")?;
        call.only_one("document", "where")?;
        let conditions = call
            .values("where")
            .iter()
            .map(|text| Condition::read(text))
            .collect::<Result<_>>()?;
        Ok(Choice {
            has_all: call.has("all-documents"),
            conditions,
            ..Choice::of(call)?
        })
    }

    pub(crate) fn has_document(&self) -> bool {
        self.document.is_some()
    }

    pub(crate) fn has_all(&self) -> bool {
        self.has_all
    }

    pub(crate) fn has_conditions(&self) -> bool {
        !self.conditions.is_empty()
    }

    pub(crate) fn shown_conditions(&self) -> String {
        let typed: Vec<_> = self
            .conditions
            .iter()
            .map(|condition| condition.typed.as_str())
            .collect();
        typed.join(" and ")
    }

    /// The whole command with another value for `--where`, if a document has one that is close to it.
    pub(crate) fn similar_condition(&self, call: &Call, tree: &Tree) -> Option<String> {
        let documents = 0..tree.documents().len();
        self.conditions.iter().find_map(|condition| {
            let values: Vec<_> = documents
                .clone()
                .filter_map(|number| condition.value_in(tree, number).ok()?)
                .collect();
            let value = closest(&condition.value, values.iter().map(|value| value.as_ref()))?;
            let path = condition.typed.strip_suffix(condition.value.as_str())?;
            (value != condition.value).then(|| call.did_you_mean(&condition.typed, &format!("{path}{value}")))
        })
    }

    /// The documents where all conditions are true.
    pub(crate) fn matching(&self, tree: &Tree) -> ymlio_core::Result<Vec<usize>> {
        let mut found = Vec::new();
        for number in 0..tree.documents().len() {
            let mut is_meant = true;
            for condition in &self.conditions {
                is_meant = is_meant && condition.is_true(tree, number)?;
            }
            if is_meant {
                found.push(number);
            }
        }
        Ok(found)
    }

    /// The one document and the exact path that are meant.
    pub(crate) fn one(&self, call: &Call, source: &Source, tree: &Tree, wanted: &Wanted) -> Result<(usize, Path)> {
        let wrong = |problem| self.explain(call, source, tree, wanted, problem);
        let document = self.document.as_deref();
        let (typed, line, column) = match wanted {
            Wanted::Line { typed, line, column } => (typed, line, column),
            Wanted::Path { address, .. } => return tree.choose(address, document).map_err(wrong),
        };
        let found = tree.locate_line(*line, *column).map_err(wrong)?;
        if let Some(document) = document
            && tree.choose_document(&Path::default(), Some(document)).map_err(wrong)? != found.0
        {
            return Err(Failure::new(format!("{typed} is not in document {document}")));
        }
        Ok(found)
    }

    /// All places that a change is for, more than one only with `--where` or `--all-documents`.
    pub(crate) fn several(
        &self,
        call: &Call,
        source: &Source,
        tree: &Tree,
        wanted: &Wanted,
        creates: bool,
    ) -> Result<Vec<(usize, Path)>> {
        let wrong = |problem| self.explain(call, source, tree, wanted, problem);
        let (typed, address) = match wanted {
            Wanted::Path { typed, address } => (typed, address),
            Wanted::Line { typed, .. } => {
                let found = self.one(call, source, tree, wanted)?;
                if !self.matching(tree).map_err(wrong)?.contains(&found.0) {
                    let conditions = self.shown_conditions();
                    return Err(Failure::new(format!("{typed} is in a document without {conditions}")));
                }
                return Ok(vec![found]);
            }
        };
        let exact = |number: usize| Ok((number, tree.locate(number, address)?));
        // a new item has no value yet, so its list is looked for
        let list = address.list_of_new_item();
        let looked_for = list.as_ref().unwrap_or(address);
        if self.has_conditions() {
            let matching = self.matching(tree).map_err(wrong)?;
            let Some(first) = matching.first().copied() else {
                let message = format!("no document has {}", self.shown_conditions());
                let similar = self.similar_condition(call, tree).unwrap_or_default();
                return Err(Failure::new(message).in_file(source.shown_name()).tip(similar));
            };
            let mut found = Vec::new();
            for number in matching {
                if creates || has_value(tree, number, looked_for).map_err(wrong)? {
                    found.push(exact(number).map_err(wrong)?);
                }
            }
            if found.is_empty() {
                let failure = self.nothing_to_change(call, tree, first, typed, looked_for);
                return Err(failure.in_file(source.shown_name()));
            }
            return Ok(found);
        }
        if self.has_all {
            let found = tree.locate_all(looked_for).map_err(wrong)?;
            let found = found.into_iter().map(|(number, _)| exact(number));
            return found.collect::<ymlio_core::Result<_>>().map_err(wrong);
        }
        if self.document.is_none() && list.is_some() {
            let (number, _) = tree.choose(looked_for, None).map_err(wrong)?;
            return Ok(vec![exact(number).map_err(wrong)?]);
        }
        Ok(vec![self.one(call, source, tree, wanted)?])
    }

    /// None of the documents that `--where` chooses has the value.
    fn nothing_to_change(&self, call: &Call, tree: &Tree, first: usize, typed: &str, address: &Address) -> Failure {
        let failure = Failure::new(format!("no document with {} has {typed}", self.shown_conditions()));
        let path = tree.locate(first, address).ok().or_else(|| typed.parse().ok());
        let similar = path.map(|path| paths(tree, first, &path)).unwrap_or_default();
        match similar.first() {
            Some(similar) => failure.tip(call.did_you_mean(typed, &similar.to_string())),
            None if call.command() == "ymlio set" && !misses_star(tree, first, address) => {
                failure.tip(format!("{} adds it", call.with("--create")))
            }
            None => failure,
        }
    }

    /// Adds to a problem the command that was probably meant.
    pub(crate) fn explain(
        &self,
        call: &Call,
        source: &Source,
        tree: &Tree,
        wanted: &Wanted,
        problem: Problem,
    ) -> Failure {
        let name = source.shown_name();
        if problem.code == "several-documents" {
            return self.several_documents(call, name, tree, &problem);
        }
        if let (Wanted::Line { typed, .. }, "several-values", Some(place)) = (wanted, problem.code, problem.place) {
            let with_column = format!("{typed}:{}", place.column);
            let failure = Failure::new(problem.message).in_file(name);
            return failure.tip(format!("{} takes the first one", call.corrected(typed, &with_column)));
        }
        if problem.code == "no-such-document"
            && let Some(wrong) = &self.document
        {
            let names = document_names(tree);
            let similar = closest(wrong, names.iter().map(String::as_str));
            let failure = Failure::new(problem.message).in_file(name);
            return failure.tip(
                similar
                    .map(|similar| call.did_you_mean(wrong, similar))
                    .unwrap_or_default(),
            );
        }
        let similar = match wanted {
            Wanted::Path { typed, .. }
                if problem.is_missing()
                    && let Some(path) = from_other_tools(typed)
                    && tree.find(self.document_of(tree, &Address::default()), &path).is_ok() =>
            {
                vec![call.did_you_mean(typed, &path.to_string())]
            }
            Wanted::Path { typed, address }
                if problem.code.starts_with("no-such") || problem.code.starts_with("not-a") =>
            {
                let document = self.document_of(tree, address);
                let exact = tree.locate(document, address).ok().or_else(|| typed.parse().ok());
                let similar = exact.map(|path| paths(tree, document, &path)).unwrap_or_default();
                similar
                    .iter()
                    .map(|path| call.did_you_mean(typed, &path.to_string()))
                    .collect()
            }
            _ => Vec::new(),
        };
        let failure = Failure::from(problem).in_file(name);
        match similar.split_first() {
            Some((first, more)) => more
                .iter()
                .fold(failure.only_tip(first), |failure, tip| failure.tip(tip)),
            None => failure,
        }
    }

    fn several_documents(&self, call: &Call, name: &str, tree: &Tree, problem: &Problem) -> Failure {
        let (sentence, list) = problem.message.split_once(":\n").unwrap_or((&problem.message, ""));
        if self.document.is_some() {
            return Failure::new(&problem.message).in_file(name);
        }
        let failure = Failure::new(format!("{sentence}, choose one with --document:\n{list}")).in_file(name);
        let mut words = list.lines().next().unwrap_or_default().split_whitespace();
        let number = words.next().unwrap_or("1");
        // several documents can have the same name, and only a part of it stands here if it has a space
        let leads_there = |name: &&str| {
            let found = tree.choose_document(&Path::default(), Some(name));
            found.is_ok_and(|found| (found + 1).to_string() == number)
        };
        let name = words.next().filter(|word| word.contains('/') && !word.contains('{'));
        let first = name.filter(leads_there).unwrap_or(number);
        failure.tip(call.with(&format!("--document {}", crate::command_line::shell_word(first))))
    }

    fn document_of(&self, tree: &Tree, address: &Address) -> usize {
        let wanted = self.document.as_deref();
        let chosen = tree.choose_document(&Path::default(), wanted.or(Some("1")));
        tree.choose(address, wanted)
            .map(|(number, _)| number)
            .or(chosen)
            .unwrap_or_default()
    }
}

fn document_names(tree: &Tree) -> Vec<String> {
    let titles = (0..tree.documents().len()).map(|number| tree.document_title(number));
    titles.map(|title| format!("{}/{}", title.kind, title.name)).collect()
}

impl Condition {
    fn read(typed: &str) -> Result<Condition> {
        // brackets of the path can hold an = of their own
        let end = typed.rfind(']').unwrap_or(0);
        let split = typed.get(end..).and_then(|rest| rest.find('=')).map(|at| end + at);
        let parts = split.and_then(|at| Some((typed.get(..at)?, typed.get(at + 1..)?)));
        let Some((path, value)) = parts.filter(|(path, _)| !path.is_empty()) else {
            return Err(Failure::wrong_use(format!(
                "--where needs a path and a value such as kind=Deployment, not \"{typed}\""
            )));
        };
        Ok(Condition {
            typed: typed.to_string(),
            address: path.parse().map_err(wrong_path)?,
            value: value.to_string(),
        })
    }

    fn is_true(&self, tree: &Tree, number: usize) -> ymlio_core::Result<bool> {
        Ok(self.value_in(tree, number)?.is_some_and(|value| value == self.value))
    }

    fn value_in<'tree>(&self, tree: &'tree Tree, number: usize) -> ymlio_core::Result<Option<Cow<'tree, str>>> {
        let found = tree.locate(number, &self.address);
        let value = found.and_then(|path| tree.resolve(tree.find(number, &path)?.value));
        match value {
            Ok(value) => Ok((tree.node(value).kind == Kind::Scalar).then(|| tree.value(value))),
            Err(problem) if problem.is_missing() => Ok(None),
            Err(problem) => Err(problem),
        }
    }
}

/// Without quotes, the shell puts names of files in place of a pattern.
pub(crate) fn refuse_files_as_paths(call: &Call, file: &str, words: &[String]) -> Result<()> {
    let is_file =
        |word: &&String| is_yaml_name(word) && std::path::Path::new(word).is_file() && !is_same_file(word, file);
    let Some(word) = words.iter().find(is_file) else {
        return Ok(());
    };
    let command = call.command();
    Err(
        Failure::wrong_use(format!("{word} is a file and not a path")).tip(format!(
            "put a pattern for several files in quotes: {command} '*.yml' PATH …"
        )),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_taken_off_the_name() {
        let files = ["a.yml", "odd:7", r"C:\x.yml", "-"];
        let exists = |name: &str| files.contains(&name);
        for (text, file, line) in [
            ("a.yml", "a.yml", None),
            ("a.yml:14", "a.yml", Some((14, None))),
            ("a.yml:14:3", "a.yml", Some((14, Some(3)))),
            ("odd:7", "odd:7", None),
            ("odd:7:2", "odd:7", Some((2, None))),
            (r"C:\x.yml:3", r"C:\x.yml", Some((3, None))),
            ("gone.yml:3:4", "gone.yml", Some((3, Some(4)))),
            ("gone.yml:0", "gone.yml:0", None),
            ("-:2", "-", Some((2, None))),
            (":3", ":3", None),
        ] {
            let found = Named::read_with(text, exists);
            assert_eq!((found.file.as_str(), found.line), (file, line), "{text}");
        }
    }

    #[test]
    fn conditions_are_split_behind_their_path() {
        for (typed, path, value) in [
            ("kind=Deployment", "kind", "Deployment"),
            ("a.b=c=d", "a.b", "c=d"),
            ("list[name=web].on=x", "list[name=web].on", "x"),
            ("a=", "a", ""),
        ] {
            let condition = Condition::read(typed).unwrap();
            assert_eq!(
                (condition.address.to_string().as_str(), condition.value.as_str()),
                (path, value)
            );
        }
        assert!(Condition::read("kind").is_err() && Condition::read("=x").is_err());
    }
}
