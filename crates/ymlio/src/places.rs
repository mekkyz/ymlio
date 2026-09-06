//! Finds the value that is meant: by its path or its line, and in one of several documents.

use crate::command_line::{Call, completion, example, shell_word};
use crate::conditions::{Condition, Conditions, Fit};
use crate::failure::{Cause, Failure, Result};
use crate::input::{STANDARD_INPUT, Source, is_same_file, shown_name};
use crate::language::{is_toml_name, telling_name};
use crate::spelling::{
    Word, as_condition, corrected_everywhere, has_entries, instead_of, no_language, read_path, with_other_start,
};
use clap::{Arg, ArgAction, Command};
use std::collections::HashMap;
use ymlio_core::suggest::{closest, closest_address, from_other_tools, needs_language, paths};
use ymlio_core::text::visible;
use ymlio_core::{
    Address, DocumentTitle, DoubleKey, Found, Match, NodeId, Path, Problem, Settings, Step, Style, Tree,
    is_package_in_toml, is_yaml_name, with_double_quotes, with_list_names,
};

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
        /// The key on the line is meant and not the value.
        is_key: bool,
    },
}

/// The command that writes a table in place of a text in TOML, such as `serde = "1.0"`.
fn with_table(source: &Source, tree: &Tree, document: usize, typed: &str) -> Option<String> {
    let path: Path = typed.parse().ok().filter(|_| tree.is_toml())?;
    let (around, key) = path.split_last()?;
    let old = tree.find(document, &around).ok()?.value;
    if tree.node(old).is_collection() {
        return None;
    }
    let is_dependency = is_package_in_toml(&around);
    let key = Path::from_iter([Step::Key(key.as_key()?.to_string())]);
    // the workspace has the version then
    let has_version = !matches!(key.to_string().as_str(), "version" | "workspace");
    let version = if is_dependency && has_version {
        "version = \"...\", "
    } else {
        ""
    };
    let table = shell_word(&format!("{{ {version}{key} = ... }}"));
    let (file, around) = (shell_word(&source.name), shell_word(&around.to_string()));
    Some(format!("ymlio set {file} {around} {table}"))
}

/// `project.dependencies[name=click]` for `project.dependencies.click`, because Python has a list there.
fn as_requirement(tree: &Tree, address: &Address) -> Option<Address> {
    let path: Path = address.to_string().parse().ok().filter(|_| tree.is_toml())?;
    let (list, package) = path.split_last()?;
    let item: Address = format!("{list}[name={}]", package.as_key()?).parse().ok()?;
    tree.locate(0, &item).ok().map(|_| item)
}

/// For a new item, the lists with this name.
fn similar_paths(tree: &Tree, document: usize, path: &Path) -> Vec<Path> {
    match path.split_last() {
        Some((list, Step::NewItem)) => {
            let lists = paths(tree, document, &list).into_iter();
            lists.map(|list| list.join(Step::NewItem)).collect()
        }
        _ => paths(tree, document, path),
    }
}

/// The path as it is typed. For a TOML file or a pattern such as `*.toml`, a key can stand in `'`, as in the file, and for INI
/// a name such as `extension[]` needs no quotes.
pub(crate) fn with_quotes_for(file: &str, typed: &str) -> String {
    if is_toml_name(file) {
        with_double_quotes(typed)
    } else if Settings::of_name(telling_name(file)).is_some_and(|settings| !settings.is_env())
        && !typed.starts_with('/')
    {
        with_list_names(typed)
    } else {
        typed.to_string()
    }
}

impl Wanted {
    /// `None` for a line.
    pub(crate) fn address(&self) -> Option<&Address> {
        match self {
            Wanted::Path { address, .. } => Some(address),
            Wanted::Line { .. } => None,
        }
    }

    pub(crate) fn path(call: &Call, typed: &str) -> Result<Wanted> {
        let typed = with_quotes_for(&call.file().unwrap_or_default(), typed);
        Ok(Wanted::Path {
            address: read_path(call, &typed, "")?,
            typed,
        })
    }

    /// The value of `FILE:LINE`, `None` without a line.
    pub(crate) fn line(typed: &str, named: &Named) -> Option<Wanted> {
        let (line, column) = named.line?;
        Some(Wanted::Line {
            typed: typed.to_string(),
            line,
            column,
            is_key: false,
        })
    }

    /// The key of `FILE:LINE`.
    pub(crate) fn key_on_line(typed: &str, named: &Named) -> Option<Wanted> {
        let (line, column) = named.line?;
        Some(Wanted::Line {
            typed: typed.to_string(),
            line,
            column,
            is_key: true,
        })
    }

    /// The value for a command with `FILE PATH` or `FILE:LINE`.
    pub(crate) fn of(call: &Call, word: &str, named: &Named) -> Result<Wanted> {
        match (Wanted::line(word, named), call.value("path")) {
            (Some(_), Some(path)) => Err(Failure::wrong_use(format!(
                "{word} already names a value, so \"{path}\" is one argument too many"
            ))),
            (Some(line), None) => Ok(line),
            (None, Some(path)) => match Wanted::path(call, &path)? {
                Wanted::Path { address, .. } if address.count_stars() > 0 => {
                    Err(needs_one_value(call, &named.file, &address))
                }
                wanted => Ok(wanted),
            },
            (None, None) => Err(
                match word
                    .rsplit_once(':')
                    .filter(|(file, _)| std::path::Path::new(file).is_file())
                {
                    Some((_, "0")) => Failure::wrong_use(format!("{word} is not a line, the first one is 1")),
                    Some((file, end)) => Failure::wrong_use(format!("{end} is not a line of {file}"))
                        .tip(format!("a line is a number, such as {file}:{}", a_line_of(file))),
                    None => Failure::wrong_use("PATH is missing")
                        .tip(format!("ymlio paths {} lists them", shell_word(word)))
                        .tip(format!("a line works too, such as {word}:{}", a_line_of(word))),
                },
            ),
        }
    }
}

/// For a line in the text of a Markdown file.
fn below_yaml(name: &str, tree: &Tree, line: usize, end: usize) -> Failure {
    let end = tree.place(u32::try_from(end).unwrap_or(u32::MAX)).line;
    let message = format!(
        "line {line} is below the YAML at the top, which ends on line {}",
        end - 1
    );
    Failure::new(message).in_file(name)
}

/// A line for an example, which a short file has too.
fn a_line_of(file: &str) -> usize {
    const USUAL: usize = 14;
    let text = std::fs::read(file).unwrap_or_default();
    let lines = text.split_inclusive(|byte| *byte == b'\n').take(USUAL).count();
    if lines == 0 { USUAL } else { lines }
}

fn needs_one_value(call: &Call, file: &str, address: &Address) -> Failure {
    let command = call.command().replace("ymlio ", "");
    let message = format!("{address} means several values, and {command} needs one");
    Failure::new(message)
        .in_file(shown_name(file))
        .tip(lists_them(file, address))
}

pub(crate) fn lists_them(file: &str, address: &Address) -> String {
    let typed = address.to_string();
    let address = from_other_tools(&typed).filter(|_| typed.starts_with('$'));
    let address = address.map_or(typed, |address| address.to_string());
    let words = [file, &address].map(shell_word).join(" ");
    format!("ymlio get --path {words} lists them")
}

/// True for a command such as `why`, which refuses a path with `[*]`.
pub(crate) fn takes_one_value(call: &Call) -> bool {
    const WITH_STAR: [&str; 7] = ["get", "paths", "set", "delete", "rename", "move", "sort"];
    let command = call.command();
    !WITH_STAR.contains(&command.strip_prefix("ymlio ").unwrap_or(&command))
}

/// `set --tag` only changes what is there.
pub(crate) fn adds_keys(call: &Call) -> bool {
    call.command() == "ymlio set" && !call.has("tag")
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

/// The line that leads to a value, or `14:7` if the line alone leads to another one.
pub(crate) fn line_of(tree: &Tree, found: &Found) -> String {
    match tree.line_of(found) {
        (line, None) => line.to_string(),
        (line, Some(column)) => format!("{line}:{column}"),
    }
}

/// The same for a list of changes. As in 1.0, a key has no column there.
pub(crate) fn line_in_list(tree: &Tree, found: &Found) -> String {
    let is_single = tree.children(found.value).next().is_none();
    if found.key.is_some() || is_single {
        return tree.first_line_of(found).to_string();
    }
    line_of(tree, found)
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

/// The conditions that mean the same as `--document Service/web`.
pub(crate) fn kind_and_name(document: &str) -> Option<[String; 2]> {
    let (kind, name) = document.split_once('/')?;
    Some([format!("kind={kind}"), format!("metadata.name={name}")])
}

/// The name that `--document` takes: `kind/name`, or the number if a document has none.
pub(crate) fn document_name(title: &DocumentTitle, number: usize) -> String {
    if title.kind.is_empty() || title.name.is_empty() {
        (number + 1).to_string()
    } else {
        format!("{}/{}", title.kind, title.name)
    }
}

/// `kind/name` of a document, `None` if it has none or if a template makes the name.
pub(crate) fn object_name(tree: &Tree, document: usize) -> Option<String> {
    let title = tree.document_title(document);
    let is_known = !title.kind.is_empty() && !title.name.is_empty() && !title.name.contains('{');
    is_known.then(|| visible(&document_name(&title, document)).into_owned())
}

/// The names of all documents for `--document`, with the number for each one that has no name of its own.
pub(crate) fn document_names(tree: &Tree) -> Vec<String> {
    let titles: Vec<_> = (0..tree.documents().len())
        .map(|number| tree.document_title(number))
        .collect();
    let key = |title: &DocumentTitle| (title.kind.to_lowercase(), title.name.clone());
    let mut count: HashMap<_, usize> = HashMap::new();
    titles
        .iter()
        .for_each(|title| *count.entry(key(title)).or_default() += 1);
    let name = |(number, title): (usize, &DocumentTitle)| {
        // a name in a template is not known yet
        if title.name.contains('{') || count.get(&key(title)) != Some(&1) {
            (number + 1).to_string()
        } else {
            visible(&document_name(title, number)).into_owned()
        }
    };
    titles.iter().enumerate().map(name).collect()
}

/// The same command for this document if the file has several.
pub(crate) fn in_document(command: String, tree: &Tree, document: usize) -> String {
    let names = document_names(tree);
    match names.get(document).filter(|_| names.len() > 1) {
        Some(name) => format!("{command} --document {}", shell_word(name)),
        None => command,
    }
}

/// Which documents of a file are meant.
#[derive(Clone, Default, Debug)]
pub(crate) struct Choice {
    document: Option<String>,
    has_all: bool,
    conditions: Conditions,
}

/// What a path leads to in all documents of a file that are meant.
#[derive(Default)]
pub(crate) struct Places {
    /// Each with its document.
    pub(crate) found: Vec<(usize, Match)>,
    /// How many entries the conditions were asked for, or how many documents if the path has no `[*]`.
    pub(crate) looked_at: usize,
    /// The ones that only `--without` leaves out.
    pub(crate) left_out: Vec<(usize, Match)>,
    /// How many documents fit, but do not have the path, which has no `[*]`.
    pub(crate) lacking: usize,
    /// How many documents fit the conditions with `--where` about documents.
    pub(crate) documents: usize,
    /// Why no document has the part of the path in front of its first `[*]`.
    pub(crate) problem: Option<Problem>,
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
        Choice::flags_for_questions(command).arg(
            Arg::new("all-documents")
                .long("all-documents")
                .action(ArgAction::SetTrue)
                .help("Every document that has the path"),
        )
    }

    pub(crate) fn flags_for_questions(command: Command) -> Command {
        Conditions::flags(Choice::flag(command))
    }

    pub(crate) fn of(call: &Call) -> Result<Choice> {
        // the last one counts
        let document = call.values("document").pop();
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
        Ok(Choice::of_document(document))
    }

    /// Without a look at the name. Whoever searches for this document says what is wrong with it.
    pub(crate) fn of_document(document: Option<String>) -> Choice {
        Choice {
            document,
            ..Choice::default()
        }
    }

    pub(crate) fn of_changes(call: &Call) -> Result<Choice> {
        call.only_one("document", "all-documents")?;
        Ok(Choice {
            has_all: call.has("all-documents"),
            ..Choice::of_questions(call)?
        })
    }

    pub(crate) fn of_questions(call: &Call) -> Result<Choice> {
        call.only_one("document", "where")?;
        call.only_one("document", "without")?;
        Ok(Choice {
            conditions: Conditions::of(call)?,
            ..Choice::of(call)?
        })
    }

    pub(crate) fn conditions(&self) -> &Conditions {
        &self.conditions
    }

    /// All places that a path leads to and for which the conditions are true. They are about the text `before` any change.
    pub(crate) fn places(&self, tree: &Tree, before: Option<&Tree>, address: &Address) -> ymlio_core::Result<Places> {
        let numbers = match self.document.as_deref() {
            Some(wanted) => {
                let number = tree.choose_document(&Path::default(), Some(wanted))?;
                number..number + 1
            }
            None => 0..tree.documents().len(),
        };
        let mut places = Places::default();
        let (mut problem, mut has_start) = (None, false);
        for number in numbers {
            let document_fit = self.conditions.fit_document(before.unwrap_or(tree), number, address)?;
            places.documents += usize::from(document_fit > Fit::No);
            let found = match tree.matches(number, address) {
                Ok(found) => found,
                Err(missing) if missing.is_missing() => {
                    places.lacking += usize::from(address.count_stars() == 0 && document_fit == Fit::Yes);
                    problem.get_or_insert(missing);
                    continue;
                }
                Err(problem) => return Err(problem),
            };
            has_start = true;
            let is_document = address.count_stars() == 0;
            let is_empty = |place: &Match| place.found.is_some_and(|found| is_nothing(tree, found.value));
            if is_document && address.is_empty() && found.iter().any(is_empty) {
                continue;
            }
            places.looked_at += if is_document { 1 } else { found.len() };
            for place in found {
                let entry_fit = self.conditions.fit_entry((tree, before), address, (number, &place))?;
                match document_fit.min(entry_fit) {
                    Fit::Yes => places.found.push((number, place)),
                    Fit::LeftOut => places.left_out.push((number, place)),
                    Fit::No => {}
                }
            }
        }
        places.problem = problem.filter(|_| !has_start);
        Ok(places)
    }

    /// Why nothing is there, as if one value was looked for.
    pub(crate) fn explain_missing(
        &self,
        call: &Call,
        source: &Source,
        tree: &Tree,
        wanted: &Wanted,
        problem: Problem,
    ) -> Failure {
        let Wanted::Path { address, .. } = wanted else {
            return self.explain(call, source, tree, wanted, problem);
        };
        let (start, _) = address.split_before_stars();
        let start = tree.choose(&start, self.document.as_deref());
        let problem = start.err().filter(Problem::is_missing).unwrap_or(problem);
        self.explain(call, source, tree, wanted, problem)
    }

    /// A path with the flags for the same documents, for `get`, which has no `--all-documents`.
    pub(crate) fn as_words(&self, path: &Address) -> String {
        let shown = shell_word(&path.to_string());
        let all = (self.has_all && path.count_stars() == 0).then(|| format!("--where {shown}"));
        let document = self
            .document
            .as_ref()
            .map(|name| format!("--document {}", shell_word(name)));
        let conditions = self.conditions.iter().map(Condition::as_words);
        let words = [shown.clone()].into_iter().chain(document).chain(all).chain(conditions);
        words.collect::<Vec<_>>().join(" ")
    }

    /// `--document Service/web` for a folder, with the conditions that mean the same.
    pub(crate) fn no_document_of_several(&self, call: &Call) -> Failure {
        let failure = Failure::wrong_use("--document is for one file, use --where for several");
        let typed = self.document.as_deref().unwrap_or_default();
        match kind_and_name(typed) {
            Some([kind, name]) => {
                failure.tip(call.did_you_mean_flag(("--document", typed), &["--where", &kind, "--where", &name]))
            }
            None => failure,
        }
    }

    pub(crate) fn document(&self) -> Option<&str> {
        self.document.as_deref()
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

    /// The one document and the exact path that are meant.
    pub(crate) fn one(&self, call: &Call, source: &Source, tree: &Tree, wanted: &Wanted) -> Result<(usize, Path)> {
        let wrong = |problem| self.explain(call, source, tree, wanted, problem);
        let document = self.document.as_deref();
        let (typed, found) = match wanted {
            Wanted::Path { address, .. } => return tree.choose(address, document).map_err(wrong),
            Wanted::Line {
                typed,
                line,
                column,
                is_key: true,
            } => (typed, tree.locate_key(*line, *column)),
            Wanted::Line {
                typed, line, column, ..
            } => (typed, tree.locate_line(*line, *column)),
        };
        let found = found.map_err(|problem| match (wanted, source.yaml_end) {
            (Wanted::Line { line, .. }, Some(end)) if problem.code == "no-such-line" => {
                below_yaml(source.shown_name(), tree, *line, end)
            }
            _ => wrong(problem),
        })?;
        if let Some(document) = document
            && tree.choose_document(&Path::default(), Some(document)).map_err(wrong)? != found.0
        {
            let failure = Failure::new(format!("{typed} is not in document {document}"));
            let number = found.0 + 1;
            return Err(failure.tip(format!(
                "it is in document {number}, check the line or leave out --document"
            )));
        }
        Ok(found)
    }

    /// All places that a change is for, more than one only with conditions or `--all-documents`.
    /// None if `--without` leaves everything out. The conditions are about the text `before` any change.
    pub(crate) fn several(
        &self,
        call: &Call,
        source: &Source,
        (tree, before): (&Tree, &Tree),
        wanted: &Wanted,
        creates: bool,
    ) -> Result<Vec<(usize, Path)>> {
        let wrong = |problem| self.explain(call, source, tree, wanted, problem);
        let (typed, address) = match wanted {
            Wanted::Path { typed, address } => (typed, address),
            Wanted::Line { typed, .. } => {
                let found = self.one(call, source, tree, wanted)?;
                let whole = Address::default();
                let fit = self.conditions.fit_document(before, found.0, &whole).map_err(wrong)?;
                return match fit {
                    Fit::Yes => Ok(vec![found]),
                    Fit::LeftOut => Ok(Vec::new()),
                    Fit::No => {
                        let conditions = self.conditions.wanted();
                        let message = format!("{typed} is in a document without {conditions}");
                        Err(Failure::new(message).tip("check the line and the condition"))
                    }
                };
            }
        };
        let exact = |number: usize| Ok((number, tree.locate(number, address)?));
        // a new item has no value yet, so its list is looked for
        let list = address.list_of_new_item();
        let looked_for = list.as_ref().unwrap_or(address);
        let wanted_values = self.conditions.wanted();
        // a file without a document lacks everything
        if self.has_conditions() && !(tree.documents().is_empty() && wanted_values.is_empty()) {
            let matching = |fit| self.conditions.documents(before, address, fit).map_err(wrong);
            let left_out = matching(Fit::LeftOut)?;
            let matching = matching(Fit::Yes)?;
            let Some(first) = matching.first().copied() else {
                if !left_out.is_empty() {
                    return Ok(Vec::new());
                }
                let other = self.conditions.other_value_in_words(tree);
                let message = other.unwrap_or_else(|| format!("no document has {wanted_values}"));
                let tip = self.close_condition(call, tree, (typed, address));
                let tip = tip.or_else(|| self.conditions.other_value(call, tree));
                let failure = Failure::new(message).in_file(source.shown_name());
                let failure = failure.has_other_value(self.conditions.has_other_value(tree));
                return Err(failure.tip(tip.unwrap_or_default()));
            };
            let mut found = Vec::new();
            for number in matching {
                if creates || has_value(tree, number, looked_for).map_err(wrong)? {
                    found.push(exact(number).map_err(wrong)?);
                }
            }
            if found.is_empty() {
                for number in left_out {
                    if has_value(tree, number, looked_for).map_err(wrong)? {
                        return Ok(Vec::new());
                    }
                }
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
        let failure = Failure::new(self.conditions.no_document_has(typed));
        let path = tree.locate(first, address).ok().or_else(|| typed.parse().ok());
        let similar = path.map(|path| paths(tree, first, &path)).unwrap_or_default();
        match similar.first() {
            Some(similar) => failure.tip(call.did_you_mean(typed, &similar.to_string())),
            None if adds_keys(call) && !misses_star(tree, first, address) => failure.tip(call.create_adds_it()),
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
        let cause = Cause::from(&problem);
        let mut failure = self.in_words(call, source, tree, wanted, problem);
        for message in &mut failure.messages {
            if message.cause == Cause::default() {
                message.cause = cause;
            }
        }
        failure
    }

    fn in_words(&self, call: &Call, source: &Source, tree: &Tree, wanted: &Wanted, problem: Problem) -> Failure {
        let name = source.shown_name();
        // nginx.conf is one long text in YAML
        let root = tree.documents().first().and_then(|document| document.root);
        let is_one_text = root.is_some_and(|root| !tree.node(root).is_collection());
        if problem.is_missing()
            && is_one_text
            && let Some(reason) = Settings::why_not(&source.name, &source.text)
        {
            return Failure::new(reason).in_file(name);
        }
        if let Wanted::Path { typed, .. } = wanted
            && problem.is_missing()
            && matches!(call.command().as_str(), "ymlio get" | "ymlio paths")
            && let Err(failure) = refuse_files_as_paths(call, &source.name, std::slice::from_ref(typed))
        {
            return failure;
        }
        if problem.code == "several-documents" {
            return self.several_documents(call, name, tree, &problem);
        }
        if let Wanted::Path { address, .. } = wanted
            && problem.code == "several-places"
        {
            return needs_one_value(call, &source.name, address);
        }
        if let (Wanted::Line { typed, .. }, "several-values", Some(place)) = (wanted, problem.code, problem.place) {
            let with_column = format!("{typed}:{}", place.column);
            let failure = Failure::new(problem.message).in_file(name);
            return failure.tip(example(format!(
                "{} takes the first one",
                call.corrected(typed, &with_column)
            )));
        }
        if let ("ymlio rename", "double-key", Some(place)) = (call.command().as_str(), problem.code, problem.place)
            && let Some(key) = call.values("words").last()
        {
            let (file, line, key) = (shell_word(&source.name), place.line, shell_word(key));
            let failure = Failure::new(problem.message).in_file(name);
            return failure.tip(format!("ymlio rename {file}:{line} {key} takes the one on line {line}"));
        }
        if problem.code == "double-key"
            && let Some(tip) = removes_twin(source, tree, &problem)
        {
            return Failure::from(Problem { hint: tip, ..problem }).in_file(name);
        }
        if let ("ymlio delete", "double-key", Some(place)) = (call.command().as_str(), problem.code, problem.place)
            && tree.is_settings()
        {
            let (file, line) = (shell_word(&source.name), place.line);
            let failure = Failure::new(problem.message).in_file(name);
            return failure.tip(format!("ymlio delete {file}:{line} takes the one on line {line}"));
        }
        if problem.code == "no-such-document"
            && let Some(wrong) = &self.document
        {
            let names = titles_of_documents(tree);
            let similar = closest(wrong, names.iter().map(String::as_str));
            // the path can be right in another document
            let failure = Failure::new(problem.message)
                .because(Cause::of(problem.code))
                .in_file(name);
            return failure.tip(
                similar
                    .map(|similar| call.did_you_mean(wrong, similar))
                    .unwrap_or_default(),
            );
        }
        if let Wanted::Path { typed, address } = wanted
            && takes_one_value(call)
            && (problem.hint.contains("[*") || from_other_tools(typed).is_some_and(|right| right.count_stars() > 0))
        {
            // the message names the keys, but not the ones behind a $
            let hint = if typed.starts_with('$') {
                lists_them(&source.name, address)
            } else {
                String::new()
            };
            return Failure::from(Problem { hint, ..problem }).in_file(name);
        }
        let similar = match wanted {
            Wanted::Path { typed, .. }
                if problem.is_missing()
                    && let Some(right) = from_other_tools(typed)
                    && has_entries(tree, self.document_of(tree, &Address::default()), &right) =>
            {
                vec![instead_of(call, typed, &right)]
            }
            Wanted::Path { typed, .. } if problem.is_missing() && needs_language(typed) => return no_language(),
            Wanted::Path { typed, address } if problem.is_missing() && address.count_stars() > 0 => {
                let similar = closest_address(tree, address).or_else(|| with_other_start(tree, address));
                let tip = similar.map(|similar| self.did_you_mean(call, (typed, address), &similar));
                tip.into_iter().collect()
            }
            Wanted::Path { typed, address }
                if problem.code.starts_with("no-such") || problem.code.starts_with("not-a") =>
            {
                const MOST_DOCUMENTS: usize = 100;
                let similar_in = |document: usize| {
                    let exact = tree.locate(document, address).ok().or_else(|| typed.parse().ok());
                    let similar = exact.map(|path| similar_paths(tree, document, &path));
                    similar.filter(|similar| !similar.is_empty())
                };
                let others = 0..tree.documents().len().min(MOST_DOCUMENTS);
                let others = others.filter(|_| self.document.is_none());
                let similar = [self.document_of(tree, address)].into_iter().chain(others);
                let similar = similar.into_iter().find_map(similar_in).unwrap_or_default();
                let tip = |path: &Path| self.did_you_mean(call, (typed, address), &Address::from(path.clone()));
                similar.iter().map(tip).collect()
            }
            _ => Vec::new(),
        };
        let is_no_map = problem.code == "not-a-map";
        let is_no_list = problem.code == "not-a-list";
        let is_new_key = similar.is_empty() && problem.code == "no-such-key";
        let failure = Failure::from(problem).in_file(name);
        if is_new_key && let Some(tip) = self.document_for_new_key(call, tree, wanted) {
            return failure.tip(tip);
        }
        if let Wanted::Path { address, .. } = wanted
            && is_no_list
            && let Some(list) = address.list_of_new_item().filter(|list| list.count_stars() == 0)
        {
            return failure.tip(needs_a_list(source, tree, self.document_of(tree, &list), &list));
        }
        if let Wanted::Path { typed, address } = wanted
            && is_no_list
            && similar.is_empty()
            && self.document.is_none()
        {
            return failure.tip(as_condition(call, typed, address).unwrap_or_default());
        }
        if let Wanted::Path { typed, address } = wanted
            && is_no_map
            && let Some(item) = as_requirement(tree, address)
        {
            return failure.tip(self.did_you_mean(call, (typed, address), &item));
        }
        if let Wanted::Path { typed, address } = wanted
            && is_no_map
            && call.command() == "ymlio set"
            && let Some(command) = with_table(source, tree, self.document_of(tree, address), typed)
        {
            return failure.tip(format!("put a table in its place: {command}"));
        }
        match similar.split_first() {
            Some((first, more)) => more
                .iter()
                .fold(failure.only_tip(first), |failure, tip| failure.tip(tip)),
            None => failure,
        }
    }

    /// How a new key gets into one of several documents.
    fn document_for_new_key(&self, call: &Call, tree: &Tree, wanted: &Wanted) -> Option<String> {
        let address = wanted.address().filter(|address| address.count_stars() == 0)?;
        let is_open = self.document.is_none() && !self.has_all && !self.has_conditions();
        if !is_open || !adds_keys(call) || tree.documents().len() < 2 {
            return None;
        }
        match tree.documents_without_last(address).as_slice() {
            [] => None,
            [number] => Some(format!("{} adds it", call.with(&format!("--document {}", number + 1)))),
            numbers => Some(format!(
                "a new key could go into {} documents, choose one with --document",
                numbers.len()
            )),
        }
    }

    /// The command with another path, and with the same correction in its conditions.
    fn did_you_mean(&self, call: &Call, (typed, address): (&str, &Address), right: &Address) -> String {
        let everywhere = self.corrected(call, (typed, address), address, right);
        everywhere.unwrap_or_else(|| call.did_you_mean(typed, &right.to_string()))
    }

    /// The command with the closest key in the first `--where` with a key that is nowhere.
    fn close_condition(&self, call: &Call, tree: &Tree, path: (&str, &Address)) -> Option<String> {
        let mut wanted = self.conditions.iter().filter(|one| !one.is_without);
        let (wrong, right) = wanted.find_map(|one| Some((one, closest_address(tree, &one.address)?)))?;
        let alone = || call.did_you_mean(&wrong.typed, &format!("{right}{}", wrong.end()));
        Some(self.corrected(call, path, &wrong.address, &right).unwrap_or_else(alone))
    }

    fn corrected(&self, call: &Call, path: (&str, &Address), wrong: &Address, right: &Address) -> Option<String> {
        let (typed, address) = path;
        let ends: Vec<_> = self.conditions.iter().map(Condition::end).collect();
        let conditions = self.conditions.iter().zip(&ends);
        let conditions = conditions.map(|(one, end)| (one.typed.as_str(), &one.address, end.as_str()));
        let words: Vec<Word> = [(typed, address, "")].into_iter().chain(conditions).collect();
        corrected_everywhere(call, &words, wrong, right)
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
        failure.tip(example(call.with(&format!("--document {}", shell_word(first)))))
    }

    fn document_of(&self, tree: &Tree, address: &Address) -> usize {
        let wanted = self.document.as_deref();
        let chosen = wanted.map(|wanted| tree.choose_document(&Path::default(), Some(wanted)));
        tree.choose(address, wanted)
            .map(|(number, _)| number)
            .or_else(|problem| chosen.unwrap_or(Err(problem)))
            .unwrap_or_else(|_| tree.closest_document(address))
    }
}

/// The command that removes the first one of two equal keys. Most programs do not read that one.
fn removes_twin(source: &Source, tree: &Tree, problem: &Problem) -> Option<String> {
    if tree.is_template() || source.name == STANDARD_INPUT || tree.text() != source.text {
        return None;
    }
    let is_meant = |double: &DoubleKey| Some(tree.place(tree.node(double.second).span.start)) == problem.place;
    let first = tree.double_keys().into_iter().find(is_meant)?.first;
    let first = tree.place(tree.node(first).span.start);
    let leads_to = |column| tree.locate_line(first.line, column).ok();
    let place = if leads_to(None).is_some_and(|found| leads_to(Some(first.column)) == Some(found)) {
        first.line.to_string()
    } else {
        format!("{}:{}", first.line, first.column)
    };
    let file = shell_word(&source.name);
    Some(format!(
        "ymlio delete {file}:{place} removes the first one, which most programs do not read"
    ))
}

/// ymlio does not make a list of a single entry, because the program that reads the file may not take one.
fn needs_a_list(source: &Source, tree: &Tree, document: usize, list: &Address) -> String {
    if tree.is_settings() {
        return "only a name with [] at its end is a list".into();
    }
    let dash = "every item of a list has a dash in front of it";
    if source.name == STANDARD_INPUT {
        return dash.into();
    }
    let part = [&source.name, &list.to_string()].map(|word| shell_word(word)).join(" ");
    let command = in_document(format!("ymlio edit {part}"), tree, document);
    format!("{dash}, {command} opens this part")
}

fn titles_of_documents(tree: &Tree) -> Vec<String> {
    let titles = (0..tree.documents().len()).map(|number| tree.document_title(number));
    titles.map(|title| format!("{}/{}", title.kind, title.name)).collect()
}

/// True for a document without a value, such as one of only comments.
fn is_nothing(tree: &Tree, value: NodeId) -> bool {
    tree.node(value).style == Style::Empty
}

/// Without quotes, the shell puts names of files in place of a pattern.
pub(crate) fn refuse_files_as_paths(call: &Call, file: &str, words: &[String]) -> Result<()> {
    file_as_path(&call.command(), file, words).map_or(Ok(()), Err)
}

pub(crate) fn file_as_path(command: &str, file: &str, words: &[String]) -> Option<Failure> {
    let is_file =
        |word: &&String| is_yaml_name(word) && std::path::Path::new(word).is_file() && !is_same_file(word, file);
    let word = words.iter().find(is_file)?;
    let tip = format!("put a pattern for several files in quotes: {command} '*.yml' PATH …");
    Some(Failure::wrong_use(format!("{word} is a file and not a path")).tip(tip))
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
}
