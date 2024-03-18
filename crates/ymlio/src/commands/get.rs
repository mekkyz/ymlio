//! `ymlio get`: print values.

use super::questions::{Answers, Found, Question};
use super::{Entry, Group, path_word, switch, yaml_files};
use crate::command_line::{Call, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::input::Source;
use crate::output::{print_text, say_note};
use crate::places::{Choice, Named, Wanted, document_name, document_names};
use clap::Command;
use ymlio_core::Kind;

pub(super) const ENTRY: Entry = Entry {
    name: "get",
    group: Some(Group::Change),
    line: "print values",
    summary: "Print values",
    text: "
A single value is printed without its quotes, a map or a list as it is in the
file. Values that come from aliases and merge keys (<<) are found too. If an
alias in a map leads out of it, its value is written out in full.

Keys are separated by dots, and items of a list are counted from [0]: ports[0]
or ports.0, or containers[name=web] for the item with this name. Keys with dots
need double quotes. A path that starts with / is a JSON Pointer.

[*] is every entry of a map or a list, and [**] is any depth. Then, and for a
folder or a pattern in quotes as FILE, each value is one line, from all
documents. If nothing is found, a note says so, and the exit code is 0.

FILE:LINE is the value on this line, and --path prints the path that leads
there. If several documents (---) have the path, --document chooses one. In a
template (Helm, Jinja), only values without a template action can be printed.",
    usage: "FILE PATH [OPTIONS]\nFILE:LINE[:COLUMN] [OPTIONS]",
    examples: "
  ymlio get compose.yml services.web.image
  ymlio get compose.yml 'services.web.ports[0]'
  ymlio get --path compose.yml:7   # the path of the value on line 7
  ymlio get k8s.yml metadata.name --document 2
  ymlio get config.yml '\"database.yml\".port'
  ymlio get k8s '[**].image'   # all images in the folder k8s
  ymlio get --path compose.yml 'services[*]' --without 'services[*].restart'
  kubectl get service web -o yaml | ymlio get - spec.clusterIP",
    define,
    run,
};

fn define(command: Command) -> Command {
    let command = command
        .arg(yaml_files())
        .arg(path_word())
        .arg(switch("path", "Print the path and not the value").id("path-only"));
    Choice::flags_for_questions(command)
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let named = Named::read(&word);
    if let Some(question) = Question::of(call, &named, true)? {
        return print_several(call, &question);
    }
    let choice = Choice::of(call)?;
    let wanted = Wanted::of(call, &word, &named)?;
    let source = Source::read(call, &named.file)?;
    let tree = source.tree()?;
    let (document, path) = choice.one(call, &source, &tree, &wanted)?;
    let wrong = |problem| choice.explain(call, &source, &tree, &wanted, problem);
    if call.has("path-only") {
        tree.find(document, &path).map_err(wrong)?;
        let others = tree.documents_with(&path).map_err(wrong)?;
        if others.len() > 1 {
            let name = document_name(&tree.document_title(document), document);
            say_note(format!(
                "{} documents have this path, this is --document {}",
                others.len(),
                shell_word(&name)
            ));
        }
        print_text(&format!("{path}\n"))?;
        return Ok(Answer::Fine);
    }
    let shown = tree.get(document, &path).map_err(wrong)?;
    print_text(&with_line_break(shown.single.unwrap_or(shown.text)))?;
    Ok(Answer::Fine)
}

fn with_line_break(mut text: String) -> String {
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

fn print_several(call: &Call, question: &Question) -> Result<Answer> {
    let mut text = String::new();
    let rest = question.ask(|file| {
        if call.has("path-only") {
            text += &paths(file, question.is_folder);
            return Ok(());
        }
        // conditions for the whole document can leave one value
        if let [found] = file.found.as_slice()
            && !question.is_folder
            && question.address.count_stars() == 0
        {
            let shown = file.tree.get(found.document, &found.path);
            let shown = shown.map_err(|problem| Failure::from(problem).in_file(file.name))?;
            text += &with_line_break(shown.single.unwrap_or(shown.text));
            return Ok(());
        }
        for found in &file.found {
            text += &one_line(file, found, question)?;
        }
        Ok(())
    })?;
    print_text(&text)?;
    rest.finish()
}

/// Each path with its document, or behind the file and the line.
fn paths(file: &Answers, is_folder: bool) -> String {
    let names = match file.tree.documents() {
        [_, _, ..] if !is_folder => document_names(file.tree),
        _ => Vec::new(),
    };
    let line = |found: &Found| {
        if is_folder {
            let line = file.tree.place(file.tree.node(found.value).outer_start).line;
            return format!("{}:{line}\t{}\n", file.name, found.path);
        }
        match names.get(found.document) {
            Some(name) => format!("{}\t{name}\n", found.path),
            None => format!("{}\n", found.path),
        }
    };
    file.found.iter().map(line).collect()
}

/// An error for everything that needs more than one line, because nobody could tell the values apart.
fn one_line(file: &Answers, found: &Found, question: &Question) -> Result<String> {
    let wrong = |problem| Failure::from(problem).in_file(file.name);
    let value = file.tree.resolve(found.value).map_err(wrong)?;
    let what = match file.tree.node(value).kind {
        Kind::Map | Kind::List => format!("is {}", file.tree.describe(value)),
        Kind::Scalar | Kind::Alias => {
            // a template can have an action there
            let text = if file.tree.is_template() {
                let shown = file.tree.get(found.document, &found.path).map_err(wrong)?;
                shown.single.unwrap_or(shown.text)
            } else {
                file.tree.value(value).into_owned()
            };
            let line = text.strip_suffix('\n').unwrap_or(&text);
            if !line.contains(['\n', '\r']) {
                return Ok(format!("{line}\n"));
            }
            "has several lines".into()
        }
    };
    let message = format!("{} {what}, and get prints one line for each value", found.path);
    Err(Failure::new(message)
        .in_file(file.name)
        .tip(format!("{} shows where they are", question.with_command("get --path")))
        .tip(format!("{} lists what is in them", question.with_command("paths"))))
}
