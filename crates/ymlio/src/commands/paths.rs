//! `ymlio paths`: every value with its path.

use super::questions::{Answers, Question};
use super::{Entry, Group, path_word, yaml_files};
use crate::command_line::Call;
use crate::failure::{Answer, Result};
use crate::input::Source;
use crate::output::{Colour, Ink, is_person_reading, one_line, print_bytes};
use crate::places::{Choice, Named, Wanted, document_names};
use crate::spelling::Spelling;
use clap::Command;
use std::collections::HashSet;
use ymlio_core::text::visible;
use ymlio_core::{Kind, NodeId, Path, Step, Tree};

pub(super) const ENTRY: Entry = Entry {
    name: "paths",
    group: Some(Group::Find),
    line: "every value with its path, made for grep and fzf",
    summary: "List every value with its path, made for grep and fzf",
    text: "
Each line has the path, a tab and the value. A line break in a value is shown as
\\n. With several documents (---), a third column names the document for
--document. With PATH, only the values below it are listed.

For a folder or a pattern in quotes, FILE:LINE and a tab come first. In a
terminal, the line number comes first. 'ymlio FILE' does the same in a pipe.

--where and --without choose documents. If they start with the same [*] as PATH,
they choose entries: with the path 'services[*].image', --without
'services[*].restart' leaves the services that have no restart.",
    usage: "FILE [PATH] [OPTIONS]",
    examples: "
  ymlio paths compose.yml | grep image
  ymlio paths compose.yml services.web
  ymlio paths compose.yml 'services[*].image'
  ymlio paths k8s '[**].image'   # all files in k8s
  ymlio paths compose.yml | cut -f 1   # only the paths
  ymlio get compose.yml \"$(ymlio paths compose.yml | fzf | cut -f 1)\"",
    define,
    run,
};

fn define(command: Command) -> Command {
    let path = path_word().help("Only values below this path, [*] is every entry and [**] any depth");
    Choice::flags_for_questions(command.arg(yaml_files()).arg(path))
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let named = Named::read(&word);
    if let Some(question) = Question::of(call, &named, false)? {
        return print_several(&question);
    }
    let choice = Choice::of(call)?;
    let source = Source::read(call, &named.file)?;
    let has_place = named.line.is_some() || call.value("path").is_some() || choice.has_document();
    if !has_place {
        print_all(&source)?;
        return Ok(Answer::Fine);
    }
    let wanted = if named.line.is_none() && call.value("path").is_none() {
        Wanted::path(call, "")?
    } else {
        Wanted::of(call, &word, &named)?
    };
    let tree = source.tree()?;
    print(&tree, vec![below(call, &choice, &source, &tree, &wanted)?])?;
    Ok(Answer::Fine)
}

/// The document of a value and all lines below it.
fn below(call: &Call, choice: &Choice, source: &Source, tree: &Tree, wanted: &Wanted) -> Result<(usize, Vec<Line>)> {
    let (document, path) = choice.one(call, source, tree, wanted)?;
    let found = tree.find(document, &path);
    let found = found.map_err(|problem| choice.explain(call, source, tree, wanted, problem))?;
    Ok((document, own_lines(tree, found.value, &path)))
}

/// The lines of a text for another program, each part with its document.
pub(super) fn listed(
    call: &Call,
    choice: &Choice,
    source: &Source,
    tree: &Tree,
    wanted: &Wanted,
) -> Result<Vec<(usize, Vec<Line>)>> {
    let Wanted::Path { typed, address } = wanted else {
        return Ok(Vec::new());
    };
    if address.is_empty() && !choice.has_document() {
        return Ok(all(tree));
    }
    if address.count_stars() == 0 {
        return Ok(vec![below(call, choice, source, tree, wanted)?]);
    }
    let explain = |problem| choice.explain_missing(call, source, tree, wanted, problem);
    let places = choice.places(tree, None, address).map_err(explain)?;
    if let Some(problem) = places.problem {
        return Err(explain(problem));
    }
    let mut spelling = Spelling::of_path(typed, address);
    spelling.look(tree);
    if let Some(mistake) = spelling.mistake(call, &[spelling.word()]) {
        return Err(mistake.in_file(source.shown_name()));
    }
    let mut known = HashSet::new();
    let found = places.found.into_iter().filter_map(|(document, place)| {
        let mut lines = own_lines(tree, place.found?.value, &place.path);
        lines.retain(|line| known.insert((document, line.path.clone())));
        Some((document, lines))
    });
    Ok(found.collect())
}

fn print_several(question: &Question) -> Result<Answer> {
    let mut parts = Vec::new();
    let rest = question.ask(|file| {
        parts.append(&mut parts_of(file, question.is_folder));
        Ok(())
    })?;
    print_parts(&parts)?;
    rest.finish()
}

/// What was found in one file, a part for each document and each line only once.
fn parts_of(file: &Answers, is_folder: bool) -> Vec<Part> {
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
        let mut lines = lines(file.tree, found.found.value, &found.path);
        lines.retain(|line| known.insert((found.document, line.path.clone())));
        if let Some(part) = parts.last_mut() {
            part.lines.append(&mut lines);
        }
    }
    parts
}

pub(crate) fn print_all(source: &Source) -> Result<()> {
    let tree = source.tree()?;
    print(&tree, all(&tree))
}

/// The lines of all documents.
fn all(tree: &Tree) -> Vec<(usize, Vec<Line>)> {
    let documents = tree.documents().iter().enumerate();
    let all =
        documents.filter_map(|(number, document)| Some((number, own_lines(tree, document.root?, &Path::default()))));
    all.collect()
}

pub(super) struct Line {
    pub(super) number: usize,
    pub(super) path: String,
    value: String,
    pub(super) id: NodeId,
}

impl Line {
    /// With escapes, so that it stays one line in a terminal.
    fn shown(self) -> Line {
        let value = self.value.replace('\n', "\\n").replace('\t', "\\t");
        Line {
            path: visible(&self.path).into_owned(),
            value: visible(&value).into_owned(),
            ..self
        }
    }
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

fn lines(tree: &Tree, start: NodeId, path: &Path) -> Vec<Line> {
    own_lines(tree, start, path).into_iter().map(Line::shown).collect()
}

/// All single values below one, and empty maps and lists.
fn own_lines(tree: &Tree, start: NodeId, path: &Path) -> Vec<Line> {
    let mut found = Vec::new();
    let mut steps = path.steps().to_vec();
    let mut tasks = vec![Task::Value(start)];
    while let Some(task) = tasks.pop() {
        let id = match task {
            Task::Value(id) => id,
            Task::Down(step) => {
                steps.push(step);
                continue;
            }
            Task::Up => {
                steps.pop();
                continue;
            }
        };
        let node = tree.node(id);
        let below: Vec<(Step, NodeId)> = match node.kind {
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
        if below.is_empty() {
            found.push(Line {
                number: tree.place(node.outer_start).line,
                path: steps.iter().cloned().collect::<Path>().to_string(),
                value: value_of(tree, id),
                id,
            });
        }
        for (step, value) in below.into_iter().rev() {
            tasks.extend([Task::Up, Task::Value(value), Task::Down(step)]);
        }
    }
    found
}

/// No path leads to a map or a list as a key, so it is shown as it is written.
fn key_name(tree: &Tree, key: NodeId) -> String {
    let node = tree.node(key);
    if node.is_collection() {
        tree.raw(node.span).to_string()
    } else {
        tree.value(key).into_owned()
    }
}

fn value_of(tree: &Tree, id: NodeId) -> String {
    match tree.node(id).kind {
        Kind::Map => "{}".into(),
        Kind::List => "[]".into(),
        Kind::Alias => format!("*{}", tree.alias(id)),
        Kind::Scalar => tree.value(id).into_owned(),
    }
}

fn print(tree: &Tree, documents: Vec<(usize, Vec<Line>)>) -> Result<()> {
    let has_several = documents.len() > 1;
    let names = if has_several { document_names(tree) } else { Vec::new() };
    let part = |(document, lines): (usize, Vec<Line>)| {
        let name = names.get(document).cloned();
        Part {
            heading: name.as_ref().map(|name| format!("document {name}")),
            file: None,
            name,
            lines: lines.into_iter().map(Line::shown).collect(),
        }
    };
    print_parts(&documents.into_iter().map(part).collect::<Vec<_>>())
}

fn print_parts(parts: &[Part]) -> Result<()> {
    let mut text = String::new();
    if is_person_reading() {
        let ink = Ink::for_data();
        for part in parts {
            if let Some(heading) = &part.heading {
                text.push_str(&format!("{}\n", ink.paint(Colour::Heading, &visible(heading))));
            }
            text.push_str(&for_person(&part.lines, ink));
        }
        return print_bytes(text.as_bytes());
    }
    for part in parts {
        let end = part.name.as_ref().map(|name| format!("\t{name}")).unwrap_or_default();
        for line in &part.lines {
            let start = part.file.as_ref().map(|file| format!("{file}:{}\t", line.number));
            let start = start.unwrap_or_default();
            text.push_str(&format!("{start}{}\t{}{end}\n", line.path, line.value));
        }
    }
    print_bytes(text.as_bytes())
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
            one_line(&line.value, LONGEST)
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use ymlio_core::parse;

    #[test]
    fn every_value_has_its_path() {
        let text = "a: 1\nb:\n  - x\n  - {c: d, e: []}\n  - - 5\nf: {}\n? [k, l]\n: {m: 2}\n\"g.h\": |\n  one\n  two\ni:\nj: *x\n";
        let tree = parse(text);
        let root = tree.documents()[0].root.unwrap();
        let found: Vec<String> = lines(&tree, root, &Path::default())
            .into_iter()
            .map(|line| format!("{} {} = {}", line.number, line.path, line.value))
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
