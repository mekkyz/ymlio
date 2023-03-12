//! `ymlio paths`: every value with its path.

use super::{Entry, Group, path_word, yaml_file};
use crate::command_line::Call;
use crate::failure::{Answer, Result};
use crate::input::Source;
use crate::output::{Colour, Ink, is_person_reading, one_line, print_bytes};
use crate::places::{Choice, Named, Wanted};
use clap::Command;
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

In a terminal, the number of the line stands in front. 'ymlio FILE' does the same
in a pipe.",
    usage: "FILE [PATH] [OPTIONS]",
    examples: "
  ymlio paths compose.yml | grep image
  ymlio paths compose.yml services.web
  ymlio paths compose.yml | cut -f 1",
    define,
    run,
};

fn define(command: Command) -> Command {
    Choice::flag(
        command
            .arg(yaml_file())
            .arg(path_word().help("Only values below this path")),
    )
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let named = Named::read(&word);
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
    let (document, path) = choice.one(call, &source, &tree, &wanted)?;
    let found = tree.find(document, &path);
    let value = found
        .map_err(|problem| choice.explain(call, &source, &tree, &wanted, problem))?
        .value;
    print(&tree, vec![(document, lines(&tree, value, &path))])?;
    Ok(Answer::Fine)
}

/// Every value of a file, for `ymlio FILE` in a pipe too.
pub(crate) fn print_all(source: &Source) -> Result<()> {
    let tree = source.tree()?;
    let documents = tree.documents().iter().enumerate();
    let all = documents.filter_map(|(number, document)| Some((number, lines(&tree, document.root?, &Path::default()))));
    print(&tree, all.collect())
}

struct Line {
    number: usize,
    path: String,
    value: String,
}

/// What is still to do on the way through a value, the last one comes first.
enum Task {
    Value(NodeId),
    Down(Step),
    Up,
}

/// All single values below one, and maps and lists with nothing in them.
fn lines(tree: &Tree, start: NodeId, path: &Path) -> Vec<Line> {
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
                path: visible(&steps.iter().cloned().collect::<Path>().to_string()).into_owned(),
                value: shown_value(tree, id),
            });
        }
        for (step, value) in below.into_iter().rev() {
            tasks.extend([Task::Up, Task::Value(value), Task::Down(step)]);
        }
    }
    found
}

/// A map or a list as a key is shown as it is written. No path leads there.
fn key_name(tree: &Tree, key: NodeId) -> String {
    let node = tree.node(key);
    if node.is_collection() {
        tree.raw(node.span).to_string()
    } else {
        tree.value(key).into_owned()
    }
}

fn shown_value(tree: &Tree, id: NodeId) -> String {
    let text = match tree.node(id).kind {
        Kind::Map => "{}".into(),
        Kind::List => "[]".into(),
        Kind::Alias => format!("*{}", tree.alias(id)),
        Kind::Scalar => tree.value(id).into_owned(),
    };
    visible(&text.replace('\n', "\\n").replace('\t', "\\t")).into_owned()
}

fn print(tree: &Tree, documents: Vec<(usize, Vec<Line>)>) -> Result<()> {
    let has_several = documents.len() > 1;
    let name = |document: usize| {
        let title = tree.document_title(document);
        if title.kind.is_empty() || title.name.is_empty() || title.name.contains('{') {
            (document + 1).to_string()
        } else {
            format!("{}/{}", title.kind, title.name)
        }
    };
    let mut text = String::new();
    if is_person_reading() {
        let ink = Ink::for_data();
        for (document, lines) in &documents {
            if has_several {
                let heading = format!("document {}", visible(&name(*document)));
                text.push_str(&format!("{}\n", ink.paint(Colour::Heading, &heading)));
            }
            text.push_str(&for_person(lines, ink));
        }
        return print_bytes(text.as_bytes());
    }
    for (document, lines) in &documents {
        let end = if has_several {
            format!("\t{}", visible(&name(*document)))
        } else {
            String::new()
        };
        for line in lines {
            text.push_str(&format!("{}\t{}{end}\n", line.path, line.value));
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
