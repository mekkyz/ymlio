//! `confq paths`: every value with its path.

use super::json_values::{Entries, answer_as_json, without_pointer};
use super::questions::{Answered, Answers, Question};
use super::{Entry, Group, json_format, language, option, path_word, wants_json, yaml_files};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::input::Source;
use crate::output::{Colour, Ink, is_person_reading, one_line, plural, print_bytes, say_note};
use crate::places::{Choice, Named, Wanted, document_names};
use crate::spelling::Spelling;
use clap::Command;
use confq_core::program::PROGRAM;
use confq_core::text::visible;
use confq_core::{Found, Kind, NodeId, Path, Step, Tree};
use std::borrow::Cow;
use std::collections::HashSet;

pub(super) const ENTRY: Entry = Entry {
    name: "paths",
    group: Some(Group::Find),
    line: "every value with its path, made for grep and fzf",
    summary: "List every value with its path, made for grep and fzf",
    text: "
Each line has the path, a tab and the value. A line break in a value is shown as
\\n. With several documents (---), a third column names the document for
--document. With PATH, only the values below it are listed.

'--depth 2' is an outline of a large file: a map or a list that is two steps
deep is one line, with the number of its entries.

For a folder or a pattern in quotes, FILE:LINE and a tab come first. In a
terminal, the line number comes first. 'confq FILE' does the same in a pipe.

'--format json' prints a list with one entry for each value: its file, document,
path, line and type, its text and its data. An alias has the value behind it.

--where and --without choose documents. If they start with the same [*] as PATH,
they choose entries: with the path 'services[*].image', --without
'services[*].restart' leaves the services that have no restart.

TOML, INI and HCL files work too, with the same paths. Of files that often have
passwords, such as .env and .npmrc, only the names are listed.",
    usage: "FILE [PATH] [OPTIONS]",
    examples: "
  confq paths compose.yml | grep image
  confq paths compose.yml services.web
  confq paths compose.yml 'services[*].image'
  confq paths k8s '[**].image'   # all files in k8s
  confq paths compose.yml | cut -f 1   # only the paths
  confq paths compose.yml --depth 2   # an outline
  confq paths compose.yml services.web --format json   # for a script
  confq get compose.yml \"$(confq paths compose.yml | fzf | cut -f 1)\"",
    define,
    run,
};

fn define(command: Command) -> Command {
    let path = path_word().help("Only values below this path, [*] is every entry and [**] any depth");
    let depth = option(
        "depth",
        "NUMBER",
        "Only so many steps deep, with the number of entries\nof each map and list there",
    );
    let command = command.arg(yaml_files()).arg(path).arg(depth);
    Choice::flags_for_questions(command.arg(json_format("How to show the values")).arg(language()))
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let named = Named::read(&word);
    let has_json = wants_json(call)?;
    let depth = depth_of(call)?;
    if let Some(question) = Question::of(call, &named, false)? {
        return question.answer(|question| {
            if !has_json {
                return print_several(question, depth);
            }
            let mut has_names = false;
            let answer = answer_as_json(question, depth.is_some(), |entries, file| {
                entries.only_names();
                has_names |= file.tree.hides_values();
                entries.add(file.name, file.tree, &single_values(file.tree, &file.found, depth))
            });
            say_hidden(has_names);
            answer
        });
    }
    let choice = Choice::of(call)?;
    let has_place = named.line.is_some() || call.value("path").is_some() || choice.has_document();
    let wanted = if !has_place {
        None
    } else if named.line.is_none() && call.value("path").is_none() {
        Some(Wanted::path(call, "")?)
    } else {
        Some(Wanted::of(call, &word, &named)?)
    };
    let (_, text) = Source::work_on(call, &named.file, |source| {
        let tree = source.any_tree()?;
        let found = match &wanted {
            None => whole_documents(&tree),
            Some(wanted) => vec![one(call, &choice, source, &tree, wanted)?],
        };
        say_hidden(tree.hides_values());
        if has_json {
            let mut entries = Entries::new(depth.is_some());
            entries.only_names();
            let added = entries.add(source.shown_name(), &tree, &single_values(&tree, &found, depth));
            added.map_err(|problem| Failure::from(problem).in_file(source.shown_name()))?;
            return Ok(entries.into_text());
        }
        Ok(as_text(&tree, &found, depth))
    })?;
    print_bytes(text.as_bytes())?;
    Ok(Answer::Fine)
}

/// Says why there are only names.
fn say_hidden(is_hidden: bool) {
    if is_hidden {
        say_note(format!(
            "only names are listed, because the values can be passwords, '{PROGRAM} get FILE NAME' shows one"
        ));
    }
}

fn one(call: &Call, choice: &Choice, source: &Source, tree: &Tree, wanted: &Wanted) -> Result<Answered> {
    let (document, path) = choice.one(call, source, tree, wanted)?;
    let found = tree.find(document, &path);
    let found = found.map_err(|problem| choice.explain(call, source, tree, wanted, problem))?;
    Ok(Answered { document, path, found })
}

/// The single values of a text for another program.
pub(super) fn listed(
    call: &Call,
    choice: &Choice,
    source: &Source,
    tree: &Tree,
    wanted: &Wanted,
) -> Result<Vec<Answered>> {
    let Wanted::Path { typed, address } = wanted else {
        return Ok(Vec::new());
    };
    if address.is_empty() && !choice.has_document() {
        return Ok(single_values(tree, &whole_documents(tree), None));
    }
    if address.count_stars() == 0 {
        return Ok(single_values(tree, &[one(call, choice, source, tree, wanted)?], None));
    }
    let explain = |problem| choice.explain_missing(call, source, tree, wanted, problem);
    let places = choice.places(tree, None, address).map_err(explain)?;
    if let Some(problem) = places.problem {
        return Err(explain(problem));
    }
    let mut spelling = Spelling::of_path(typed, address);
    spelling.look(tree);
    if let Some(mistake) = spelling.mistake(call, &[spelling.word()], &[address]) {
        return Err(mistake.in_file(source.shown_name()));
    }
    let found = places.found.into_iter().filter_map(|(document, place)| {
        Some(Answered {
            document,
            path: place.path,
            found: place.found?,
        })
    });
    Ok(single_values(tree, &found.collect::<Vec<_>>(), None))
}

fn depth_of(call: &Call) -> Result<Option<usize>> {
    let number = |typed: String| match typed.parse() {
        Ok(number) if number > 0 => Ok(number),
        _ => Err(Failure::wrong_use(format!(
            "--depth is a number from 1, not \"{typed}\""
        ))),
    };
    call.value("depth").map(number).transpose()
}

fn print_several(question: &Question, depth: Option<usize>) -> Result<Answer> {
    let mut parts = Vec::new();
    let rest = question.ask(|file| {
        parts.append(&mut parts_of(file, question.is_folder, depth));
        Ok(())
    })?;
    let mut lines = parts.iter().flat_map(|part| &part.lines);
    say_hidden(lines.any(|line| line.value.is_none()));
    print_bytes(text_of(&parts).as_bytes())?;
    rest.finish()
}

/// What was found in one file, a part for each document and each line only once.
fn parts_of(file: &Answers, is_folder: bool, depth: Option<usize>) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let names = document_names(file.tree);
    let mut known = HashSet::new();
    let mut last_document = None;
    for found in &file.found {
        if last_document != Some(found.document) {
            last_document = Some(found.document);
            let name = names.get(found.document).filter(|_| names.len() > 1).cloned();
            let heading = match (is_folder, &name) {
                (true, Some(name)) => Some(format!("{}, document {name}", file.name)),
                (true, None) => Some(file.name.to_string()),
                (false, None) => None,
                (false, Some(name)) => Some(format!("document {name}")),
            };
            parts.push(Part {
                heading,
                file: is_folder.then(|| file.name.to_string()),
                name: name.filter(|_| !is_folder),
                lines: Vec::new(),
            });
        }
        let mut lines = lines(file.tree, found.found.value, &found.path, depth);
        // a key that is there twice has two values at the same path
        lines.retain(|line| known.insert((found.document, line.path.clone(), line.node)));
        if let Some(part) = parts.last_mut() {
            part.lines.append(&mut lines);
        }
    }
    parts
}

/// The values of all documents, as `confq paths FILE` shows them.
pub(super) fn print_all(call: &Call, name: &str) -> Result<()> {
    let (_, text) = Source::work_on(call, name, |source| {
        let tree = source.any_tree()?;
        Ok(as_text(&tree, &whole_documents(&tree), None))
    })?;
    print_bytes(text.as_bytes())
}

/// All documents that are not empty.
fn whole_documents(tree: &Tree) -> Vec<Answered> {
    let documents = tree.documents().iter().enumerate();
    let whole = documents.filter_map(|(document, about)| {
        Some(Answered {
            document,
            path: Path::default(),
            found: found_at(about.root?),
        })
    });
    whole.collect()
}

/// The same places as in the text, but a `{{ name }}` is one value.
fn single_values(tree: &Tree, found: &[Answered], depth: Option<usize>) -> Vec<Answered> {
    let mut known = HashSet::new();
    let mut values = Vec::new();
    for Answered { document, path, found } in found {
        let path = without_pointer(tree, *document, path);
        let is_action = |id| tree.bare_action(id).is_some();
        each_place(tree, found.value, &path, depth, is_action, |path, value| {
            if known.insert((*document, path.clone(), value)) {
                values.push(Answered {
                    document: *document,
                    path: path.clone(),
                    found: found_at(value),
                });
            }
        });
    }
    values
}

struct Line {
    node: NodeId,
    number: usize,
    path: String,
    /// `None` for a value that is not shown.
    value: Option<String>,
}

/// Lines that belong together.
struct Part {
    /// Above the lines in a terminal.
    heading: Option<String>,
    /// In front of the line number, for several files.
    file: Option<String>,
    /// The document as the last column.
    name: Option<String>,
    lines: Vec<Line>,
}

/// What is left to do on the way through a value.
enum Task {
    Value(NodeId),
    Down(Step),
    Up,
}

fn lines(tree: &Tree, start: NodeId, path: &Path, depth: Option<usize>) -> Vec<Line> {
    let mut found = Vec::new();
    let line = |path: &Path, value| {
        // the values of files such as .env are often passwords
        let is_shown = !tree.hides_values() || tree.node(value).is_collection();
        found.push(Line {
            node: value,
            number: tree.line_number(&found_at(value)),
            path: visible(&path.to_string()).into_owned(),
            value: is_shown.then(|| shown_value(tree, value)),
        });
    };
    each_place(tree, start, path, depth, |_| false, line);
    found
}

/// Goes to all single values below one, and to maps and lists that are empty or so many steps deep. A large file has millions.
fn each_place(
    tree: &Tree,
    start: NodeId,
    path: &Path,
    depth: Option<usize>,
    is_single: impl Fn(NodeId) -> bool,
    mut take: impl FnMut(&Path, NodeId),
) {
    let deepest = depth.map(|depth| path.steps().len() + depth);
    let mut path = path.clone();
    let mut tasks = vec![Task::Value(start)];
    while let Some(task) = tasks.pop() {
        let id = match task {
            Task::Value(id) => id,
            Task::Down(step) => {
                path.push(step);
                continue;
            }
            Task::Up => {
                path.pop();
                continue;
            }
        };
        let node = tree.node(id);
        let below: Vec<(Step, NodeId)> = match node.kind {
            _ if is_single(id) || deepest == Some(path.steps().len()) => Vec::new(),
            Kind::Map => tree
                .entries(id)
                .map(|(key, value)| (Step::Key(key_name(tree, key)), value))
                .collect(),
            Kind::List => tree
                .children(id)
                .enumerate()
                .map(|(index, item)| (Step::Index(index), item))
                .collect(),
            Kind::Scalar | Kind::Alias => Vec::new(),
        };
        // an empty file or section has nothing to list
        let is_nothing = tree.is_settings() && node.is_collection() && tree.children(id).next().is_none();
        if below.is_empty() && !is_nothing {
            take(&path, id);
        }
        for (step, value) in below.into_iter().rev() {
            tasks.extend([Task::Up, Task::Value(value), Task::Down(step)]);
        }
    }
}

fn found_at(value: NodeId) -> Found {
    Found {
        key: None,
        value,
        alias: None,
    }
}

/// No path leads to a map or a list as a key, so it is shown as it is written.
fn key_name(tree: &Tree, key: NodeId) -> String {
    let name = tree.key_name(key).map(Cow::into_owned);
    name.unwrap_or_else(|| tree.raw(tree.node(key).span).to_string())
}

fn shown_value(tree: &Tree, id: NodeId) -> String {
    let text = match tree.node(id).kind {
        Kind::Map => match tree.entries(id).count() {
            0 => "{}".into(),
            count => format!("{{{}}}", plural(count, "key")),
        },
        Kind::List => match tree.children(id).count() {
            0 => "[]".into(),
            count => format!("[{}]", plural(count, "item")),
        },
        Kind::Alias => format!("*{}", tree.alias(id)),
        Kind::Scalar => tree.value(id).into_owned(),
    };
    visible(&text.replace('\n', "\\n").replace('\t', "\\t")).into_owned()
}

fn as_text(tree: &Tree, found: &[Answered], depth: Option<usize>) -> String {
    let has_several = found.len() > 1;
    let names = if has_several { document_names(tree) } else { Vec::new() };
    let part = |found: &Answered| {
        let name = names.get(found.document).cloned();
        Part {
            heading: name.as_ref().map(|name| format!("document {name}")),
            file: None,
            name,
            lines: lines(tree, found.found.value, &found.path, depth),
        }
    };
    text_of(&found.iter().map(part).collect::<Vec<_>>())
}

fn text_of(parts: &[Part]) -> String {
    let mut text = String::new();
    if is_person_reading() {
        let ink = Ink::for_data();
        for part in parts {
            if let Some(heading) = &part.heading {
                text.push_str(&format!("{}\n", ink.paint(Colour::Heading, &visible(heading))));
            }
            text.push_str(&for_person(&part.lines, ink));
        }
        return text;
    }
    for part in parts {
        let end = part.name.as_ref().map(|name| format!("\t{name}")).unwrap_or_default();
        for line in &part.lines {
            let start = part.file.as_ref().map(|file| format!("{file}:{}\t", line.number));
            let start = start.unwrap_or_default();
            let value = line
                .value
                .as_ref()
                .map(|value| format!("\t{value}"))
                .unwrap_or_default();
            let line = format!("{start}{}{value}{end}", line.path);
            text.push_str(&line);
            text.push('\n');
        }
    }
    text
}

fn for_person(lines: &[Line], ink: Ink) -> String {
    const WIDEST: usize = 44;
    const LONGEST: usize = 60;
    let number_width = lines
        .iter()
        .map(|line| line.number)
        .max()
        .unwrap_or_default()
        .to_string()
        .len();
    let widths = lines
        .iter()
        .map(|line| line.path.chars().count())
        .filter(|width| *width <= WIDEST);
    let width = widths.max().unwrap_or_default();
    let mut text = String::new();
    for line in lines {
        let number = format!("{:>number_width$}", line.number);
        let path = &line.path;
        let space = " ".repeat(width.saturating_sub(path.chars().count()));
        text.push_str(&format!(
            "{} {}{space} {}\n",
            ink.paint(Colour::Grey, &number),
            ink.paint(Colour::Cyan, path),
            one_line(line.value.as_deref().unwrap_or_default(), LONGEST)
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use confq_core::parse;

    #[test]
    fn every_value_has_its_path() {
        let text = "a: 1\nb:\n  - x\n  - {c: d, e: []}\n  - - 5\nf: {}\n? [k, l]\n: {m: 2}\n\"g.h\": |\n  one\n  two\ni:\nj: *x\n";
        let tree = parse(text);
        let root = tree.documents()[0].root.unwrap();
        let found: Vec<String> = lines(&tree, root, &Path::default(), None)
            .into_iter()
            .map(|line| format!("{} {} = {}", line.number, line.path, line.value.unwrap()))
            .collect();
        assert_eq!(
            found,
            [
                "1 a = 1",
                "3 b[0] = x",
                "4 b[1].c = d",
                "4 b[1].e = []",
                "5 b[2][0] = 5",
                "6 f = {}",
                "8 \"[k, l]\".m = 2",
                "9 \"g.h\" = one\\ntwo\\n",
                "12 i = ",
                "13 j = *x",
            ]
        );
    }
}
