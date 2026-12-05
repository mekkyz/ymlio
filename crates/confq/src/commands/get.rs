//! `confq get`: print values.

use super::json_values::{Entries, answer_as_json};
use super::own_comments::Hidden;
use super::questions::{Answered, Answers, Question};
use super::{Entry, Group, json_format, language, path_word, switch, wants_json, yaml_files};
use crate::command_line::{Call, shell_word};
use crate::failure::{Answer, Failure, Result};
use crate::input::Source;
use crate::output::{plural, print_text, say_note, say_notes};
use crate::places::{Choice, Named, Wanted, document_name, document_names, line_of};
use clap::Command;
use confq_core::{Kind, NodeId, Note, Path, Tree};

pub(super) const ENTRY: Entry = Entry {
    name: "get",
    group: Some(Group::Change),
    line: "print values",
    summary: "Print values",
    text: "
A single value is printed without its quotes, a map or a list as it is in the
file, but with the values of its aliases. '' is the whole file without the
comments around it. Merge keys (<<) are followed. TOML, .env and INI work too.

Keys are separated by dots, and items of a list are counted from [0]: ports[0]
or ports.0, or containers[name=web] for the item with this name. Keys with dots
need double quotes. A path that starts with / is a JSON Pointer.

[*] is every entry of a map or a list, and [**] is any depth. Then, and for a
folder or a pattern in quotes as FILE, each value is one line, from all
documents. Maps and lists between them are left out, and a note says so. If a
star finds nothing, a note says that, and the exit code is 0. It is 2 if the
keys in front of it are missing or a key is most likely a typo. A text over
several lines is an error there, 'confq paths' and '--format json' can show it.

--where and --without choose documents. If they start with the same [*] as PATH,
they choose entries: with the path 'services[*].image', --without
'services[*].restart' leaves the services that have no restart.

FILE:LINE is the value on this line, and --path prints the path that leads
there. If several documents (---) have the path, --document chooses one. In a
template (Helm, Jinja), only values without a template action can be printed.",
    usage: "FILE PATH [OPTIONS]\nFILE:LINE[:COLUMN] [OPTIONS]",
    examples: "
  confq get compose.yml services.web.image
  confq get --path compose.yml:7   # the path of the value on line 7
  confq get config.yml '\"database.yml\".port'
  confq get k8s '[**].image'   # all images in the folder k8s
  confq get compose.yml 'services[*].image' --format json   # for a script
  confq get post.md title   # from the YAML at the top of a Markdown file
  kubectl get service web -o yaml | confq get - spec.clusterIP",
    define,
    run,
};

fn define(command: Command) -> Command {
    let command = command
        .arg(yaml_files())
        .arg(path_word())
        .arg(switch("path", "Print the path and not the value").id("path-only"))
        .arg(switch("comments", "Print the comments at a value too, in front of it"))
        .arg(json_format("How to show the values"))
        .arg(language());
    Choice::flags_for_questions(command)
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let named = Named::read(&word);
    let has_json = wants_json(call)?;
    if has_json && call.has("path-only") {
        let message = "--path is not needed with --format json, because each value has its path there";
        return Err(Failure::wrong_use(message));
    }
    let has_comments = call.has("comments");
    if has_comments && call.has("path-only") {
        return Err(Failure::wrong_use(
            "--comments prints the comments with a value, and --path prints no value",
        ));
    }
    if let Some(question) = Question::of(call, &named, true)? {
        return question.answer(|question| {
            if has_json {
                answer_as_json(question, false, |entries, file| {
                    entries.with_comments(has_comments);
                    add_as_json(entries, file.name, file.tree, &file.found)
                })
            } else {
                print_several(call, question)
            }
        });
    }
    let choice = Choice::of(call)?;
    let wanted = Wanted::of(call, &word, &named)?;
    let (_, answer) = Source::work_on(call, &named.file, |source| {
        let tree = source.any_tree()?;
        let (document, path) = choice.one(call, source, &tree, &wanted)?;
        let wrong = |problem| choice.explain(call, source, &tree, &wanted, problem);
        let say_doubts = |found: &[Answered]| {
            let mut doubts = Doubts::default();
            doubts.add(source.shown_name(), &tree, found);
            doubts.say();
        };
        if has_json {
            let found = tree.find(document, &path).map_err(wrong)?;
            let found = [Answered { document, path, found }];
            say_doubts(&found);
            let mut entries = Entries::default();
            entries.only_one();
            entries.with_comments(has_comments);
            add_as_json(&mut entries, source.shown_name(), &tree, &found).map_err(wrong)?;
            return Ok(entries.into_text());
        }
        if !call.has("path-only") {
            let shown = tree.get(document, &path).map_err(wrong)?;
            say_notes(source.shown_name(), &shown.notes);
            let mut hidden = Hidden::default();
            let comments = if has_comments {
                lines_of(&hidden.shown(source.shown_name(), &tree, document, &path))
            } else {
                String::new()
            };
            hidden.say();
            if let Ok(found) = tree.find(document, &path) {
                say_doubts(&[Answered { document, path, found }]);
            }
            return Ok(comments + &with_line_break(shown.single.unwrap_or(shown.text)));
        }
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
        Ok(format!("{path}\n"))
    })?;
    print_text(&answer)?;
    Ok(Answer::Fine)
}

/// Values of `.env` and INI files that programs read in different ways. One note is enough for all of them.
#[derive(Default)]
struct Doubts(Vec<(String, Note)>);

impl Doubts {
    fn add(&mut self, file: &str, tree: &Tree, found: &[Answered]) {
        let notes = found.iter().filter_map(|one| tree.doubt(one.found.value));
        self.0.extend(notes.map(|note| (file.to_string(), note)));
    }

    fn say(&self) {
        match self.0.as_slice() {
            [] => {}
            [(file, note)] => say_notes(file, [note]),
            several => say_note(format!(
                "programs read {} of these values in different ways, get for a single one says why",
                several.len()
            )),
        }
    }
}

/// A single value without its quotes, a map or a list as it is in the file.
pub(super) fn text_of(tree: &Tree, document: usize, path: &Path) -> confq_core::Result<String> {
    let shown = tree.get(document, path)?;
    Ok(shown.single.unwrap_or(shown.text))
}

/// Refuses the same values of a template as without JSON.
fn add_as_json(entries: &mut Entries, name: &str, tree: &Tree, found: &[Answered]) -> confq_core::Result<()> {
    for value in found.iter().filter(|_| tree.is_template()) {
        tree.get(value.document, &value.path)?;
    }
    entries.add(name, tree, found)
}

fn lines_of(comments: &[String]) -> String {
    comments.iter().map(|comment| format!("{comment}\n")).collect()
}

fn with_line_break(mut text: String) -> String {
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

fn print_several(call: &Call, question: &Question) -> Result<Answer> {
    let (mut text, mut left_out, mut doubts) = (String::new(), LeftOut::default(), Doubts::default());
    let mut hidden = Hidden::default();
    let mut comments = |file: &Answers, found: &Answered| match call.has("comments") {
        true => lines_of(&hidden.shown(file.name, file.tree, found.document, &found.path)),
        false => String::new(),
    };
    let mut rest = question.ask(|file| {
        if !call.has("path-only") {
            doubts.add(file.name, file.tree, &file.found);
        }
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
            say_notes(file.name, &shown.notes);
            text += &comments(file, found);
            text += &with_line_break(shown.single.unwrap_or(shown.text));
            return Ok(());
        }
        for found in &file.found {
            let value = file.tree.resolve(found.found.value);
            let value = value.map_err(|problem| Failure::from(problem).in_file(file.name))?;
            let what = file.tree.describe(value);
            match file.tree.node(value).kind {
                Kind::Map => left_out.maps += 1,
                Kind::List => left_out.lists += 1,
                Kind::Scalar | Kind::Alias => {
                    let line = one_line(file, found, value, question)?;
                    text += &comments(file, found);
                    text += &line;
                    continue;
                }
            }
            let failure = || needs_lines(file, found, question, &format!("is {what}"));
            left_out.first.get_or_insert_with(failure);
        }
        Ok(())
    })?;
    doubts.say();
    hidden.say();
    print_text(&text)?;
    match left_out.first.take() {
        Some(failure) if text.is_empty() => rest.add(failure),
        Some(_) => say_note(left_out.shown(&question.with_command("paths"))),
        None => {}
    }
    rest.finish()
}

/// Maps and lists between single values.
#[derive(Default)]
struct LeftOut {
    maps: usize,
    lists: usize,
    /// The error if there is nothing else.
    first: Option<Failure>,
}

impl LeftOut {
    fn shown(&self, command: &str) -> String {
        let parts = [(self.maps, "map"), (self.lists, "list")].into_iter();
        let parts: Vec<_> = parts
            .filter(|(count, _)| *count > 0)
            .map(|(count, word)| plural(count, word))
            .collect();
        let (verb, them) = if self.maps + self.lists == 1 {
            ("is", "it")
        } else {
            ("are", "them")
        };
        format!(
            "{} {verb} left out, {command} lists what is in {them}",
            parts.join(" and ")
        )
    }
}

/// Each path with its document, or behind the file and the line.
fn paths(file: &Answers, is_folder: bool) -> String {
    let names = match file.tree.documents() {
        [_, _, ..] if !is_folder => document_names(file.tree),
        _ => Vec::new(),
    };
    let line = |found: &Answered| {
        if is_folder {
            let line = line_of(file.tree, &found.found);
            return format!("{}:{line}\t{}\n", file.name, found.path);
        }
        match names.get(found.document) {
            Some(name) => format!("{}\t{name}\n", found.path),
            None => format!("{}\n", found.path),
        }
    };
    file.found.iter().map(line).collect()
}

/// An error for a text over several lines, because nobody could tell the values apart.
fn one_line(file: &Answers, found: &Answered, value: NodeId, question: &Question) -> Result<String> {
    // a template can have an action there
    let text = if file.tree.is_template() {
        let text = text_of(file.tree, found.document, &found.path);
        text.map_err(|problem| Failure::from(problem).in_file(file.name))?
    } else {
        file.tree.value(value).into_owned()
    };
    let line = text.strip_suffix('\n').unwrap_or(&text);
    if line.contains(['\n', '\r']) {
        return Err(needs_lines(file, found, question, "has several lines"));
    }
    Ok(format!("{line}\n"))
}

fn needs_lines(file: &Answers, found: &Answered, question: &Question, what: &str) -> Failure {
    let message = format!("{} {what}, and get prints one line for each value", found.path);
    Failure::new(message)
        .in_file(file.name)
        .tip(format!("{} shows where they are", question.with_command("get --path")))
        .tip(format!("{} lists what is in them", question.with_command("paths")))
}
