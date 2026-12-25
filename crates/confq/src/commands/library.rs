//! `confq --library`: answers one request of the module for Python or JavaScript. It is no command and can change with every version.

mod language;
mod request;
mod update;
mod value;
mod words;

use super::changes::{After, Form, Request as Changes, Work, change_text};
use super::new_keys::NewKeys;
use super::questions::Answered;
use super::{paths, set};
use crate::command_line::{Call, empty_call};
use crate::failure::{Answer, Cause, Failure, Result};
use crate::files::Options;
use crate::input::{Source, settle, shown_name};
use crate::output::{keep_notes, plural, print_bytes, take_notes};
use crate::places::{Choice, Wanted, document_names, with_quotes_for};
use crate::writing::write_named;
use confq_core::reader::Meaning;
use confq_core::{
    Action, Json, Kind, NodeId, Note, Path, Problem, ReadAs, SetOptions, Tree, is_hcl_value, is_markdown_name,
    is_toml_value, json, parse_only_json,
};
use language::Language;
use request::{Request, Step, Task, Value, Way, What, has_half_character, parse_json};
use std::io::{IsTerminal, Read};
use value::{is_same, is_same_number, single_as_json, value_as_json, word_as_json};
use words::{code, error, error_text, is_key_with_dot, note, note_text, without_values};

/// Prints the answer as one line of JSON. Only a request that cannot be understood is a failure.
pub(crate) fn answer(words: &[String]) -> Result<Answer> {
    if !words.is_empty() {
        return Err(Failure::new(
            "--library reads its request from standard input and takes no words",
        ));
    }
    let mut input = std::io::stdin().lock();
    if input.is_terminal() {
        return Err(Failure::new(
            "--library is for the modules of Python and JavaScript, which send a request in a pipe",
        ));
    }
    let mut json = String::new();
    let read = input.read_to_string(&mut json);
    read.map_err(|error| Failure::new(format!("the request cannot be read: {error}")))?;
    let tree = parse_json(&json);
    let answer = if has_half_character(&tree) {
        let message = "a text has half of a character, such as \\ud800, and no file can hold that";
        error(message, None, "wrong-value")
    } else {
        let request = Request::read(&tree)?;
        keep_notes();
        request.answer().unwrap_or_else(|failure| request.explain(&failure))
    };
    print_bytes(format!("{answer}\n").as_bytes())?;
    Ok(Answer::Fine)
}

impl Request {
    fn answer(&self) -> Result<String> {
        if !matches!(self.task, Task::Save(_)) {
            self.check_comments()?;
        }
        // these functions need a call for their tips, which are not in the answer
        let call = empty_call(&set::ENTRY);
        let file = self.file.as_deref().unwrap_or_default();
        match &self.task {
            Task::Change { steps, way } => self.change(&call, steps, *way),
            Task::Get { path, is_source } => {
                let answer = self.get(&call, path, *is_source);
                answer.map_err(|failure| without_values(failure, path, file))
            }
            Task::Paths(path) => {
                let answer = self.paths(&call, path);
                answer.map_err(|failure| without_values(failure, path, file))
            }
            Task::Save(before) => self.save(before),
        }
    }

    /// In a file with a name of YAML, a comment of JSON is a part of the key below it, and a message would show it.
    fn check_comments(&self) -> Result<()> {
        let is_yaml = Json::of_name(self.file.as_deref().unwrap_or_default()) == Json::Never;
        let text = self.text.trim_start_matches('\u{FEFF}').trim_start();
        if !is_yaml || !text.starts_with(['{', '[', '/']) {
            return Ok(());
        }
        let tree = parse_only_json(&self.text);
        let comment = tree.comments().next().filter(|_| tree.problems().is_empty());
        let Some(comment) = comment.filter(|comment| tree.raw(comment.span).starts_with('/')) else {
            return Ok(());
        };
        let message = "this is JSON with comments, and that is only possible in a file with a name such as .json";
        let place = tree.place(comment.span.start);
        Err(Problem::new("json-comment", message, "").at(place).into())
    }

    /// The text as this file. Only the YAML at the top of a Markdown file is read.
    fn source(&self, text: String) -> Result<Source> {
        let name = self.file.clone().unwrap_or_default();
        let is_page = is_markdown_name(&name);
        let source = Source {
            name,
            text,
            ..Source::default()
        };
        if is_page { source.only_top() } else { Ok(source) }
    }

    fn wanted(&self, call: &Call, path: &str) -> Result<Wanted> {
        let path = with_quotes_for(self.file.as_deref().unwrap_or_default(), path);
        Wanted::path(call, &path).map_err(|failure| failure.because(Cause::of("wrong-path")))
    }

    fn choice(&self) -> Choice {
        Choice::of_document(self.document.clone())
    }

    /// Each step sees the text after the one before it, like one call of the program after the other.
    fn change(&self, call: &Call, steps: &[Step], way: Way) -> Result<String> {
        let mut source = self.source(self.text.clone())?;
        let file = self.file.as_deref().unwrap_or_default();
        if steps.is_empty() {
            source.any_tree().map_err(|failure| without_values(failure, "", file))?;
        }
        let (mut notes, mut new_keys) = (Vec::new(), NewKeys::default());
        for step in steps {
            let changed = self.make(call, &source, step, way);
            let Some(changed) = changed.map_err(|failure| without_values(failure, &step.path, file))? else {
                continue;
            };
            let said = take_notes().into_iter().map(Note::new);
            for new in said.chain(changed.notes) {
                let line = new.place.map(|place| place.line);
                let new = note(&self.named(&note_text(&new, self.language)), line);
                if !notes.contains(&new) {
                    notes.push(new);
                }
            }
            let texts = (source.text.as_str(), changed.text.as_str());
            // the text can come from anywhere, so no file that it names is read
            for unknown in new_keys.look(None, file, texts, &changed.changes) {
                notes.push(note(&self.named(&unknown.message), Some(unknown.line)));
            }
            source = self.source(changed.text)?;
        }
        let (text, notes) = (json::string(&source.text), notes.join(", "));
        Ok(format!("{{\"text\": {text}, \"notes\": [{notes}]}}"))
    }

    /// True for a value that `get` gives now. To write it again could turn 1.10 into 1.1.
    fn is_there_already(&self, call: &Call, source: &Source, tree: &Tree, wanted: &Wanted, new: &Value) -> bool {
        if wanted.address().is_none_or(|address| address.count_stars() > 0) {
            return false;
        }
        let Ok((document, path)) = self.choice().one(call, source, tree, wanted) else {
            return false;
        };
        let found = tree.find(document, &path).and_then(|found| tree.resolve(found.value));
        let Ok(old) = found else { return false };
        // a script often reads a whole map and gives all of it back
        if let Value::Several(json) = new {
            return is_same(tree, (old, &path), json, self.language);
        }
        if tree.node(old).kind != Kind::Scalar {
            return false;
        }
        match new {
            Value::Word(json) => word_as_json(json).is_some_and(|new| {
                let old = single_as_json(tree, old);
                // JavaScript cannot tell 1 from 1.0
                new == old || self.language == Language::JavaScript && is_same_number(&new, &old)
            }),
            Value::Text(_) if tree.is_hcl() => is_same(tree, (old, &path), &new.json(), self.language),
            Value::Text(text) => is_date(tree, old) && *text == tree.value(old),
            Value::Several(_) => false,
        }
    }

    /// To create `a: {b: 1}` beside a key `a.b` is never meant.
    fn check_dots(&self, call: &Call, source: &Source, tree: &Tree, wanted: &Wanted) -> Result<()> {
        if wanted.address().is_none_or(|address| address.count_stars() > 0) {
            return Ok(());
        }
        // what else is wrong is found later
        let Ok((document, path)) = self.choice().one(call, source, tree, wanted) else {
            return Ok(());
        };
        match tree.find(document, &path) {
            Err(problem) if is_key_with_dot(&problem.message) => Err(problem.into()),
            _ => Ok(()),
        }
    }

    /// `None` if nothing changes.
    fn make(&self, call: &Call, source: &Source, step: &Step, way: Way) -> Result<Option<After>> {
        let value = match &step.what {
            What::Delete => None,
            What::Set(value) => Some(value),
            What::Update(values) => return self.update(call, source, &step.path, values, way),
        };
        let tree = source.any_tree()?;
        let wanted = self.wanted(call, &step.path)?;
        let new = value.filter(|_| !way.is_yaml);
        if new.is_some_and(|new| self.is_there_already(call, source, &tree, &wanted, new)) {
            return Ok(None);
        }
        if way.creates_path {
            self.check_dots(call, source, &tree, &wanted)?;
        }
        if let Some(Value::Text(text)) = value.filter(|_| way.is_yaml) {
            let wrong = match () {
                () if tree.is_toml() && !is_toml_value(text) => Some("TOML"),
                () if tree.is_hcl() && !is_hcl_value(text) => Some("HCL"),
                () => None,
            };
            if let Some(name) = wrong {
                let message = format!("{}: the new value is not valid {name}", step.path);
                return Err(because(message, "wrong-value"));
            }
        }
        if let Some(settings) = tree.settings() {
            // PORT=8080 is a text in every program
            let is_text = match value {
                Some(Value::Several(_)) => false,
                Some(Value::Word(json)) => json != "null",
                _ => !way.is_yaml,
            };
            if !is_text {
                let message = format!("{}: {} holds only single texts", step.path, settings.language());
                return Err(because(message, "wrong-value"));
            }
        }
        let (work, read_as) = match value {
            Some(Value::Word(json)) if tree.is_settings() => {
                let value = json.clone();
                (
                    Work::Set {
                        wanted,
                        value,
                        form: Form::Asked,
                    },
                    ReadAs::Text,
                )
            }
            None => (Work::Delete { wanted }, ReadAs::Text),
            Some(Value::Text(text)) if way.is_yaml => {
                let value = text.clone();
                (
                    Work::Set {
                        wanted,
                        value,
                        form: Form::Asked,
                    },
                    ReadAs::Yaml,
                )
            }
            Some(Value::Text(text)) => {
                let (value, read_as) = as_written(&tree, text)?;
                (
                    Work::Set {
                        wanted,
                        value,
                        form: Form::Asked,
                    },
                    read_as,
                )
            }
            Some(_) if way.is_yaml => {
                let argument = self.language.switch("parse");
                let message = format!("{argument} reads a text as YAML, and the new value is no text");
                return Err(because(message, "wrong-value"));
            }
            Some(Value::Word(json) | Value::Several(json)) => {
                let value = written(&tree, &step.path, json)?;
                (
                    Work::Set {
                        wanted,
                        value,
                        form: Form::Asked,
                    },
                    ReadAs::Yaml,
                )
            }
        };
        let request = Changes {
            steps: vec![work],
            choice: self.choice(),
            options: SetOptions {
                read_as,
                creates_path: way.creates_path,
            },
            // the program shows a list of changes otherwise
            is_trial: true,
            has_json: false,
            is_secret: false,
        };
        let mut changed = change_text(call, source, &tree, &request)?;
        if let Some(new) = new {
            let mut notes = Vec::new();
            for change in &changed.changes {
                let place = (change.document, &change.path);
                if !way.changes_type && matches!(change.action, Action::Replace(_)) {
                    check_kind(&tree, place, new, self.language)?;
                }
                if notes.is_empty() && matches!(new, Value::Text(_)) {
                    notes.extend(note_about_tag(&tree, place, self.language));
                }
            }
            changed.notes.extend(notes);
        }
        Ok(Some(changed))
    }

    /// The value for the script, or the text of it.
    fn get(&self, call: &Call, path: &str, is_source: bool) -> Result<String> {
        let (source, choice) = (self.source(self.text.clone())?, self.choice());
        let tree = source.any_tree()?;
        let wanted = self.wanted(call, path)?;
        if wanted.address().is_some_and(|address| address.count_stars() > 0) {
            let message = format!("{path} means several values and get gives only one, paths lists all of them");
            return Err(because(message, "several-places"));
        }
        let (document, path) = choice.one(call, &source, &tree, &wanted)?;
        // this refuses what only a template knows
        let shown = tree.get(document, &path);
        let answer = shown.and_then(|shown| {
            if is_source {
                let text = json::string(&shown.text);
                return Ok(format!("{{\"source\": {text}}}"));
            }
            let value = value_as_json(&tree, tree.find(document, &path)?.value, &path, self.language)?;
            Ok(format!("{{\"value\": {value}}}"))
        });
        answer.map_err(|problem| choice.explain(call, &source, &tree, &wanted, problem))
    }

    fn paths(&self, call: &Call, path: &str) -> Result<String> {
        let source = self.source(self.text.clone())?;
        let tree = source.any_tree()?;
        let found = paths::listed(call, &self.choice(), &source, &tree, &self.wanted(call, path)?)?;
        let names = document_names(&tree);
        let mut entries = Vec::new();
        for Answered { document, path, found } in found {
            let name = json::string(names.get(document).map_or("", String::as_str));
            let text = |value| tree.resolve(value).map(|id| json::string(tree.raw(tree.node(id).span)));
            let is_template = |problem: &Problem| problem.code == "template-action";
            // an empty map can get entries from an action in it
            let is_open = tree.is_template()
                && tree.node(found.value).is_collection()
                && tree.get(document, &path).is_err_and(|problem| is_template(&problem));
            let value = match value_as_json(&tree, found.value, &path, self.language) {
                // only get shows a value of a .env file
                Ok(_) if tree.hides_values() => "null".into(),
                Ok(value) if !is_open => value,
                Err(problem) if !is_template(&problem) => return Err(problem.into()),
                // as for an action in a template
                _ => text(found.value)?,
            };
            let path = json::string(&path.to_string());
            let line = tree.line_number(&found);
            entries.push(format!(
                "{{\"path\": {path}, \"value\": {value}, \"line\": {line}, \"document\": {name}}}"
            ));
        }
        Ok(format!("{{\"entries\": [{}]}}", entries.join(", ")))
    }

    fn save(&self, before: &str) -> Result<String> {
        let name = self.file.as_deref().unwrap_or_default();
        let options = Options {
            force: true,
            ..Options::default()
        };
        settle(name)?;
        write_named(name, &self.text, Some(before.as_bytes()), &options)?;
        let notes: Vec<String> = take_notes().iter().map(|text| note(text, None)).collect();
        Ok(format!("{{\"notes\": [{}]}}", notes.join(", ")))
    }

    /// The text with the name of the file in front, once.
    fn named(&self, text: &str) -> String {
        let name = self.file.as_deref().unwrap_or_default();
        let text = text.strip_prefix(&format!("{}: ", shown_name(name))).unwrap_or(text);
        // the messages about writing name the file in their sentence
        if name.is_empty() || matches!(self.task, Task::Save(_)) {
            text.to_string()
        } else {
            format!("{name}: {text}")
        }
    }

    fn explain(&self, failure: &Failure) -> String {
        let texts = failure
            .messages
            .iter()
            .map(|message| self.named(&error_text(message, self.language)));
        let first = failure.messages.first();
        let cause = first.map(|message| message.cause).unwrap_or_default();
        let code = code(cause, matches!(self.task, Task::Save(_)));
        error(&texts.collect::<Vec<_>>().join("\n"), cause.line, code)
    }
}

/// The text of a new value for the editor. In TOML it stays JSON, because then confq chooses its form, and a date that comes back as a
/// text stays a date.
pub(super) fn written(tree: &Tree, path: &str, json: &str) -> confq_core::Result<String> {
    let text = tree.write_json(&parse_json(json)).map_err(|problem| {
        let message = format!("{path}: {}", problem.message);
        Problem { message, ..problem }
    })?;
    Ok(if tree.is_toml() { json.to_string() } else { text })
}

fn because(message: String, code: &'static str) -> Failure {
    Failure::new(message).because(Cause::of(code))
}

/// A text for the file. In HCL, `${var.size}` in it is an expression, because `get` gives one in this form.
pub(super) fn as_written(tree: &Tree, text: &str) -> confq_core::Result<(String, ReadAs)> {
    if tree.is_hcl() && (text.contains("${") || text.contains("%{")) {
        let written = tree.write_json(&parse_json(&json::string(text)))?;
        return Ok((written, ReadAs::Yaml));
    }
    Ok((text.to_string(), ReadAs::Text))
}

/// A text such as a password would get another meaning behind `!ENV`.
fn note_about_tag(tree: &Tree, (document, path): (usize, &Path), language: Language) -> Option<Note> {
    let old = tree.find(document, path).ok()?.value;
    let node = tree.node(old);
    if node.kind != Kind::Scalar || node.tag.is_none() || tree.tag(old).starts_with("tag:yaml.org,2002:") {
        return None;
    }
    let parse = language.switch("parse");
    let message = format!("the tag in front of the old value stays, set with {parse} writes the new value without it");
    Some(Note::new(message).at(tree.place(node.span.start)))
}

/// What a value is in YAML 1.2.
fn kind(tree: &Tree, value: NodeId) -> &'static str {
    let is = |name| tree.is_tagged(value, name);
    let in_toml = tree.meaning_in_toml(value);
    match tree.node(value).kind {
        Kind::Map => "map",
        Kind::List => "list",
        _ if matches!(in_toml, Some(Meaning::Boolean(_))) => "bool",
        _ if matches!(in_toml, Some(Meaning::Integer(_) | Meaning::Float(_))) => "number",
        _ if is("null") => "null",
        _ if is("bool") => "bool",
        _ if is("int") || is("float") => "number",
        _ => "text",
    }
}

/// YAML 1.2 has no dates, but many programs read them.
fn is_date(tree: &Tree, value: NodeId) -> bool {
    tree.meaning_in_toml(value).unwrap_or(tree.reading(value).yaml11) == Meaning::Date
        || tree.is_tagged(value, "timestamp")
}

/// Stops at what nobody would see in a script: a text in place of a number, or a single value in place of many.
fn check_kind(tree: &Tree, (document, path): (usize, &Path), new: &Value, language: Language) -> Result<()> {
    let Ok(found) = tree.find(document, path) else {
        return Ok(());
    };
    let change_type = language.change_type();
    let (is_text, is_single) = (matches!(new, Value::Text(_)), !matches!(new, Value::Several(_)));
    let old = tree.resolve(found.value).unwrap_or(found.value);
    let count = tree.children(old).count();
    let all =
        |what: String| format!("{what} and a single value would replace all of it, only {change_type} allows that");
    let is_a_text = |what: &str, way_out: String| format!("{what} and the new value is a text, {way_out}");
    let or_a_text = |what: &str| format!("so pass {what}, or a text with {change_type}");
    let problem = match kind(tree, old) {
        "map" | "list" if !is_single || count == 0 => return Ok(()),
        "map" if tree.bare_action(old).is_some() => all("a template action".into()),
        "map" => all(format!("a map with {}", plural(count / 2, "key"))),
        "list" => all(format!("a list with {}", plural(count, "item"))),
        "number" if is_text => is_a_text("a number", or_a_text("a number")),
        "bool" if is_text => is_a_text("true or false", or_a_text(language.true_or_false())),
        "text" if is_text && is_date(tree, old) => {
            let parse = language.switch("parse");
            is_a_text(
                "a date",
                format!("set with {parse} writes a date, and {change_type} a text"),
            )
        }
        _ => return Ok(()),
    };
    let path = path.to_string();
    let path = if path.is_empty() { "the document" } else { &path };
    let message = format!("{path} is {problem}");
    let place = tree.place(tree.node(found.key.unwrap_or(found.value)).outer_start);
    Err(Problem::new("other-type", message, "").at(place).into())
}
