//! `ymlio get`: print one value.

use super::{Entry, Group, path_word, switch, yaml_file};
use crate::command_line::{Call, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::input::Source;
use crate::output::{print_text, say_note};
use crate::places::{Choice, Named, Wanted};
use clap::Command;

pub(super) const ENTRY: Entry = Entry {
    name: "get",
    group: Some(Group::Change),
    line: "print one value",
    summary: "Print one value",
    text: "
A single value is printed without its quotes, a map or a list as it stands in the
file. Values behind aliases and merge keys (<<) are found too.

Keys are separated by dots, and items of a list are counted from [0]: ports[0] or
ports.0, or containers[name=web] for the item with this name. Keys with dots need
double quotes. A path that starts with / is a JSON Pointer.

FILE:LINE is the value in this line, and --path prints the path that leads there.
If several documents (---) have the path, --document chooses one. In a template
(Helm, Jinja), only values without a template action can be printed.",
    usage: "FILE PATH [OPTIONS]\nFILE:LINE[:COLUMN] [OPTIONS]",
    examples: "
  ymlio get compose.yml services.web.image
  ymlio get compose.yml 'services.web.ports[0]'
  ymlio get all.yml '\"database.yml\".production'
  ymlio get --path compose.yml:4
  ymlio get k8s.yml metadata.name --document 2
  kubectl get service web -o yaml | ymlio get - spec.clusterIP",
    define,
    run,
};

fn define(command: Command) -> Command {
    let command = command
        .arg(yaml_file())
        .arg(path_word())
        .arg(switch("path", "Print the path and not the value").id("path-only"));
    Choice::flag(command)
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let named = Named::read(&word);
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
            let title = tree.document_title(document);
            let name = match (title.kind.as_str(), title.name.as_str()) {
                ("", _) | (_, "") => (document + 1).to_string(),
                (kind, name) => format!("{kind}/{name}"),
            };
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
    let mut text = shown.single.unwrap_or(shown.text);
    if !text.ends_with('\n') {
        text.push('\n');
    }
    print_text(&text)?;
    Ok(Answer::Fine)
}

/// A line has to belong to one value, so a command never guesses.
pub(super) fn needs_file(name: &str) -> Result<()> {
    if name == crate::input::STANDARD_INPUT {
        return Err(Failure::wrong_use("standard input cannot be edited, name a file"));
    }
    Ok(())
}
