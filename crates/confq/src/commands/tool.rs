//! `confq --tool NAME`: one call of a tool of `confq mcp`, which starts it in the folder of the user. It is no command and can change with
//! every version.

use super::changes::{Form, Request, Work, change};
use super::{ALL, Entry};
use crate::command_line::{Call, read_call, run_entry};
use crate::failure::{Answer, Failure, Result};
use crate::output::{keep_notes, keep_output, plural, say, say_note, take_notes, take_output};
use crate::places::{Choice, Wanted};
use crate::server::hide_the_words_of_panics;
use crate::server::message::{Field, parse};
use crate::{fence, search};
use confq_core::{ReadAs, SetOptions};
use std::collections::HashSet;
use std::io::{Read as _, Write as _};
use std::path::Path;

/// More than this would fill the memory of an agent.
const LARGEST_ANSWER: usize = 50_000;

/// Reads the arguments as JSON from standard input. The answer goes to standard output, notes and errors to standard error.
pub(crate) fn answer(words: &[String]) -> Result<Answer> {
    let [name] = words else {
        return Err(Failure::new("--tool is only for confq mcp, which starts it"));
    };
    hide_the_words_of_panics();
    let closed = fence::close();
    closed.map_err(|error| Failure::new(format!("the folder cannot be read: {error}")))?;
    let mut json = String::new();
    let read = std::io::stdin().lock().read_to_string(&mut json);
    read.map_err(|error| Failure::new(format!("the arguments cannot be read: {error}")))?;
    let tree = parse(&json);
    let map = tree.as_ref().and_then(Field::of);
    let arguments = Arguments(map.ok_or_else(|| Failure::new("the arguments are not a map in JSON"))?);
    keep_output();
    keep_notes();
    let done = match name.as_str() {
        "find" => find(arguments),
        "change" => change_all(arguments),
        "check" => check(arguments),
        "compare" => compare(arguments),
        _ => Err(Failure::new(format!("there is no tool {name}"))),
    };
    let mut known = HashSet::new();
    let notes = take_notes().into_iter().filter(|note| known.insert(note.clone()));
    notes.for_each(|note| say(format!("note: {note}")));
    print_answer(&done.map_err(in_words_of_tools)?)
}

fn print_answer(text: &str) -> Result<Answer> {
    let mut output = std::io::stdout().lock();
    let written = output.write_all(text.as_bytes()).and_then(|()| output.flush());
    written.map_err(|error| Failure::new(format!("the answer cannot be written: {error}")))?;
    Ok(Answer::Fine)
}

/// The name of a flag means nothing to a program that only knows the arguments.
fn in_words_of_tools(mut failure: Failure) -> Failure {
    let in_words = |text: &mut String| {
        *text = text
            .replace("--create", "\"create\": true")
            .replace(&format!(" {JSON} --"), "")
    };
    for message in &mut failure.messages {
        in_words(&mut message.text);
        message.tips.iter_mut().for_each(in_words);
    }
    failure.is_wrong_use = false;
    failure
}

#[derive(Clone, Copy)]
struct Arguments<'m>(Field<'m>);

impl<'m> Arguments<'m> {
    /// A wrong name would be left out without a word otherwise.
    fn only(self, known: &[&str]) -> Result<()> {
        match self.0.names().iter().find(|name| !known.contains(&name.as_str())) {
            Some(other) => Err(Failure::new(format!(
                "there is no argument {other}, only {}",
                known.join(", ")
            ))),
            None => Ok(()),
        }
    }

    fn text(self, name: &str) -> Result<Option<String>> {
        let Some(field) = self.0.get(name) else { return Ok(None) };
        let text = field.text();
        text.map(Some)
            .ok_or_else(|| Failure::new(format!("{name} has to be a text")))
    }

    fn needed(self, name: &str) -> Result<String> {
        self.text(name)?
            .ok_or_else(|| Failure::new(format!("{name} is missing")))
    }

    fn is_on(self, name: &str) -> Result<bool> {
        match self.0.get(name).map(Field::raw) {
            None | Some("false") => Ok(false),
            Some("true") => Ok(true),
            Some(_) => Err(Failure::new(format!("{name} has to be true or false"))),
        }
    }

    fn list(self, name: &str) -> Result<Vec<Field<'m>>> {
        match self.0.get(name) {
            None => Ok(Vec::new()),
            Some(field) if field.is_list() => Ok(field.items()),
            Some(_) => Err(Failure::new(format!("{name} has to be a list"))),
        }
    }

    /// The name of a file, a folder or a pattern in the folder of the user.
    fn file(self, name: &str) -> Result<String> {
        let word = self.needed(name)?;
        if word.is_empty() || word == "-" {
            return Err(Failure::new(format!("{name} has to be the name of a file")));
        }
        let start = match std::fs::symlink_metadata(&word) {
            Err(_) if search::is_pattern(&word) => {
                let parts = Path::new(&word).components();
                let plain = parts.take_while(|part| !search::is_pattern(&part.as_os_str().to_string_lossy()));
                plain.collect()
            }
            _ => Path::new(&word).to_path_buf(),
        };
        let checked = fence::check(&start);
        checked.map_err(|error| Failure::new(format!("{word} cannot be used: {error}")))?;
        Ok(word)
    }

    /// `--where` for each condition.
    fn conditions(self) -> Result<Vec<String>> {
        let mut flags = Vec::new();
        for condition in self.list("where")? {
            let text = condition.text();
            let text = text.ok_or_else(|| Failure::new("each condition of where has to be a text"))?;
            flags.push(format!("--where={text}"));
        }
        Ok(flags)
    }
}

fn entry(name: &str) -> Result<&'static Entry> {
    let mut entries = ALL.iter();
    let entry = entries.find(|entry| entry.name == name);
    entry.ok_or_else(|| Failure::new(format!("there is no command {name}")))
}

const JSON: &str = "--format=json";

fn words(name: &str, flags: &[String], rest: &[&str]) -> Vec<String> {
    let rest = [JSON, "--"].iter().chain(rest).map(ToString::to_string);
    let start = std::iter::once(name.to_string()).chain(flags.iter().cloned());
    start.chain(rest).collect()
}

/// What the command prints with `--format json`. If it could do only a part, the rest is a note.
fn run(name: &str, flags: &[String], rest: &[&str]) -> Result<String> {
    let done = run_entry(entry(name)?, words(name, flags, rest));
    let text = take_output();
    match done {
        Err(failure) if text.trim().is_empty() => Err(failure),
        Err(failure) => {
            failure.messages.iter().for_each(|message| say_note(&message.text));
            Ok(text)
        }
        Ok(_) => Ok(text),
    }
}

fn find(arguments: Arguments) -> Result<String> {
    arguments.only(&["file", "path", "where"])?;
    let (file, flags) = (arguments.file("file")?, arguments.conditions()?);
    let path = arguments.text("path")?.filter(|path| !path.is_empty());
    let rest: Vec<&str> = [file.as_str()].into_iter().chain(path.as_deref()).collect();
    let text = run(if path.is_some() { "get" } else { "paths" }, &flags, &rest)?;
    if text.len() <= LARGEST_ANSWER {
        return Ok(text);
    }
    // they are about values that the outline does not have
    take_notes();
    let outline = run("paths", &[flags, vec!["--depth=1".into()]].concat(), &rest)?;
    let (outline, left_out) = first_lines(&outline);
    let what = match left_out {
        0 => "only the first keys".into(),
        count => format!("only some of the first keys, {count} more are left out"),
    };
    say_note(format!(
        "this is too much for one answer, so here are {what}, name a file and a path to see what is below"
    ));
    Ok(outline)
}

/// As many entries of a list as fit, each of them has its own line, and how many are left out.
fn first_lines(list: &str) -> (String, usize) {
    if list.len() <= LARGEST_ANSWER {
        return (list.to_string(), 0);
    }
    let entries: Vec<&str> = list.lines().filter(|line| line.starts_with("  {")).collect();
    let mut length = 0;
    let fitting = entries.iter().take_while(|line| {
        length += line.len() + 1;
        length < LARGEST_ANSWER
    });
    let shown: Vec<&str> = fitting.map(|line| line.trim_end_matches(',')).collect();
    let left_out = entries.len() - shown.len();
    (format!("[\n{}\n]\n", shown.join(",\n")), left_out)
}

fn too_much(text: &str, tip: &str) -> Failure {
    let size = plural(text.len().div_ceil(1000), "kilobyte");
    Failure::new(format!("the answer would have {size}, and that is too much")).tip(tip)
}

fn check(arguments: Arguments) -> Result<String> {
    arguments.only(&["file"])?;
    let file = match arguments.0.get("file") {
        Some(_) => arguments.file("file")?,
        None => ".".into(),
    };
    let found = run("lint", &[], &[&file])?;
    // most files have no schema, and that is no mistake
    let compared = run("validate", &[], &[&file]).unwrap_or_else(|failure| {
        failure.messages.iter().for_each(|message| say_note(&message.text));
        "[]\n".into()
    });
    let text = format!("{{\"lint\": {}, \"validate\": {}}}\n", found.trim(), compared.trim());
    if text.len() > LARGEST_ANSWER {
        return Err(too_much(&text, "name one file, or a folder with fewer files"));
    }
    Ok(text)
}

fn compare(arguments: Arguments) -> Result<String> {
    arguments.only(&["old", "new"])?;
    let (old, new) = (arguments.file("old")?, arguments.file("new")?);
    let text = run("diff", &[], &[&old, &new])?;
    if text.len() > LARGEST_ANSWER {
        return Err(too_much(&text, "find shows the parts of each file"));
    }
    Ok(text)
}

/// All steps together are one change: if one of them does not work, no file changes.
fn change_all(arguments: Arguments) -> Result<String> {
    arguments.only(&["file", "changes", "where", "create", "dry_run"])?;
    let (file, flags) = (arguments.file("file")?, arguments.conditions()?);
    let changes = arguments.list("changes")?;
    let changes: Vec<Step> = changes.into_iter().map(Step::read).collect::<Result<_>>()?;
    if changes.is_empty() {
        return Err(Failure::new("changes is empty, so there is nothing to do"));
    }
    let call = call_for(&file, &flags, &changes)?;
    let steps = changes.into_iter().map(|step| step.work(&call));
    let is_trial = arguments.is_on("dry_run")?;
    let request = Request {
        steps: steps.collect::<Result<_>>()?,
        choice: Choice::of_changes(&call)?,
        options: SetOptions {
            read_as: ReadAs::LikeBefore,
            creates_path: arguments.is_on("create")?,
        },
        is_trial,
        has_json: true,
        is_secret: false,
    };
    change(&call, &file, &request)?;
    let text = take_output();
    if text.len() > LARGEST_ANSWER {
        let (count, what) = (
            text.matches("\"change\": ").count(),
            if is_trial { "would change" } else { "changed" },
        );
        say_note(format!("{} {what}, too many to list them", plural(count, "value")));
        return Ok(format!("{{\"written\": {}}}\n", !is_trial));
    }
    Ok(text)
}

struct Step {
    path: String,
    what: What,
}

enum What {
    Set(String, Form),
    Delete,
    Rename(String),
}

impl Step {
    fn read(field: Field) -> Result<Step> {
        if !field.is_map() {
            return Err(Failure::new("each change has to be a map with op and path"));
        }
        let arguments = Arguments(field);
        arguments.only(&["op", "path", "value"])?;
        let path = arguments.needed("path")?;
        let value = field.entry("value");
        let what = match (arguments.needed("op")?.as_str(), value) {
            ("set", Some(value)) => match value.text() {
                Some(text) => What::Set(text, Form::Text),
                None => What::Set(value.raw().to_string(), Form::Json),
            },
            ("delete", None) => What::Delete,
            ("rename", Some(value)) => match value.text() {
                Some(name) => What::Rename(name),
                None => return Err(Failure::new(format!("{path}: value has to be the new name as a text"))),
            },
            ("delete", Some(_)) => return Err(Failure::new(format!("{path}: delete takes no value"))),
            ("set" | "rename", None) => return Err(Failure::new(format!("{path}: value is missing"))),
            _ => return Err(Failure::new(format!("{path}: op has to be set, delete or rename"))),
        };
        Ok(Step { path, what })
    }

    fn work(self, call: &Call) -> Result<Work> {
        let wanted = Wanted::path(call, &self.path)?;
        Ok(match self.what {
            What::Set(value, form) => Work::Set { wanted, value, form },
            What::Delete => Work::Delete { wanted },
            What::Rename(name) => Work::Rename { wanted, name },
        })
    }
}

/// The command that does nearly the same, for the tips in a message.
fn call_for(file: &str, flags: &[String], changes: &[Step]) -> Result<Call> {
    let (mut name, mut rest) = ("delete", vec![file]);
    for step in changes {
        rest.push(&step.path);
        match &step.what {
            What::Set(value, _) => (name, rest) = ("set", [rest, vec![value]].concat()),
            What::Rename(new) if changes.len() == 1 => (name, rest) = ("rename", [rest, vec![new]].concat()),
            What::Rename(_) | What::Delete => {}
        }
    }
    let call = read_call(entry(name)?, words(name, flags, &rest))?;
    call.ok_or_else(|| Failure::new("the arguments cannot be read"))
}
