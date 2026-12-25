//! Reads the request. Everything in it has to be there, so that a mistake of the module is noticed at once.

use super::language::Language;
use crate::failure::{Failure, Result};
use confq_core::program::PROGRAM;
use confq_core::reader::Meaning;
use confq_core::{Kind, NodeId, Path, Step as Key, Style, TokenKind, Tree, json, parse_only_json};

const VERSION: &str = env!("CARGO_PKG_VERSION");

pub(super) struct Request {
    pub(super) language: Language,
    /// The name for messages, and the place to write.
    pub(super) file: Option<String>,
    pub(super) text: String,
    pub(super) document: Option<String>,
    pub(super) task: Task,
}

pub(super) enum Task {
    Change {
        steps: Vec<Step>,
        way: Way,
    },
    Get {
        path: String,
        is_source: bool,
    },
    Paths(String),
    /// With the text that the file had when it was read.
    Save(String),
}

/// What a change may do.
#[derive(Clone, Copy)]
pub(super) struct Way {
    pub(super) creates_path: bool,
    /// A text is read as YAML.
    pub(super) is_yaml: bool,
    /// Another type, or a single value in place of a whole map.
    pub(super) changes_type: bool,
}

pub(super) struct Step {
    pub(super) path: String,
    pub(super) what: What,
}

pub(super) enum What {
    Delete,
    Set(Value),
    /// Keys of the map at the path with their values.
    Update(Vec<(String, Value)>),
}

pub(super) enum Value {
    Text(String),
    /// A number, true, false or null.
    Word(String),
    /// A list or a map as JSON.
    Several(String),
}

impl Value {
    pub(super) fn json(&self) -> String {
        match self {
            Value::Text(text) => json::string(text),
            Value::Word(json) | Value::Several(json) => json.clone(),
        }
    }
}

pub(super) fn parse_json(text: &str) -> Tree<'_> {
    parse_only_json(text)
}

/// Python and JavaScript can have half of a character in a text, and JSON writes it as `\ud800`.
pub(super) fn has_half_character(tree: &Tree) -> bool {
    let first = tree.problems().first().filter(|problem| problem.code == "wrong-escape");
    let escape = first.and_then(|problem| tree.text().get(problem.place?.offset..));
    escape.is_some_and(|escape| escape.starts_with("\\ud") || escape.starts_with("\\uD"))
}

fn lacks(what: &str) -> Failure {
    Failure::new(format!("the request has no {what}"))
}

impl Request {
    pub(super) fn read(tree: &Tree) -> Result<Request> {
        let root = tree.documents().first().and_then(|document| document.root);
        let Some(map) = root.filter(|root| tree.problems().is_empty() && tree.node(*root).kind == Kind::Map) else {
            return Err(Failure::new("the request is not a map in JSON"));
        };
        let fields = Fields { tree, map };
        let version = fields.text("version")?;
        if version != VERSION {
            let message = format!("the module has the version {version}, and the program has {VERSION}");
            return Err(Failure::new(message).tip(format!("install {PROGRAM} again")));
        }
        let language = Language::read(&fields.text("language")?).ok_or_else(|| lacks("language of a module"))?;
        let task = match fields.text("do")?.as_str() {
            "change" => Task::Change {
                steps: fields.steps()?,
                way: Way {
                    creates_path: fields.switch("create")?,
                    is_yaml: fields.switch("parse")?,
                    changes_type: fields.switch("change_type")?,
                },
            },
            word @ ("get" | "source") => Task::Get {
                path: fields.path("path")?,
                is_source: word == "source",
            },
            "paths" => Task::Paths(fields.path("path")?),
            "save" => Task::Save(fields.text("before")?),
            other => {
                let message =
                    format!("the request wants {other}, but there is only change, get, source, paths and save");
                return Err(Failure::new(message));
            }
        };
        let file = fields.text_or_null("file")?;
        if file.is_none() && matches!(task, Task::Save(_)) {
            return Err(lacks("file to write"));
        }
        // all of them have the version, the language and what to do
        let count = 3 + 3 + if matches!(task, Task::Change { .. }) { 4 } else { 1 };
        let (text, document) = (fields.text("text")?, fields.text_or_null("document")?);
        fields.has_only(count)?;
        Ok(Request {
            language,
            file,
            text,
            document,
            task,
        })
    }
}

/// A map in the request.
struct Fields<'json> {
    tree: &'json Tree<'json>,
    map: NodeId,
}

impl Fields<'_> {
    fn find(&self, name: &str) -> Result<NodeId> {
        let mut entries = self.tree.entries(self.map);
        let found = entries.find(|(key, _)| self.tree.value(*key) == name);
        found.map(|(_, value)| value).ok_or_else(|| lacks(name))
    }

    fn text(&self, name: &str) -> Result<String> {
        let text = self.text_or_null(name)?;
        text.ok_or_else(|| lacks(&format!("text for {name}")))
    }

    fn text_or_null(&self, name: &str) -> Result<Option<String>> {
        let value = self.find(name)?;
        match self.tree.node(value).style {
            Style::Double => Ok(Some(self.tree.value(value).into_owned())),
            _ if self.tree.is_tagged(value, "null") => Ok(None),
            _ => Err(lacks(&format!("text for {name}"))),
        }
    }

    /// A path as a text, or as a list of keys in which nothing has a meaning of its own.
    fn path(&self, name: &str) -> Result<String> {
        let value = self.find(name)?;
        if self.tree.node(value).kind != Kind::List {
            return self.text(name);
        }
        let keys = self.tree.children(value);
        let keys = keys.map(|key| Key::Key(self.tree.value(key).into_owned()));
        // a path of TOML can have ' as quotes
        let written = keys.map(|key| match Path::from_iter([key]).to_string() {
            key if key.starts_with('\'') => format!("\"{key}\""),
            key => key,
        });
        Ok(written.collect::<Vec<_>>().join("."))
    }

    fn switch(&self, name: &str) -> Result<bool> {
        match self.tree.reading(self.find(name)?).yaml12 {
            Meaning::Boolean(is_on) => Ok(is_on),
            _ => Err(lacks(&format!("true or false for {name}"))),
        }
    }

    fn steps(&self) -> Result<Vec<Step>> {
        let list = self.find("steps")?;
        if self.tree.node(list).kind != Kind::List {
            return Err(lacks("list for steps"));
        }
        let steps = self.tree.children(list);
        steps.map(|map| Fields { tree: self.tree, map }.step()).collect()
    }

    /// An error if there are other fields than the ones that were read.
    fn has_only(&self, count: usize) -> Result<()> {
        if self.tree.entries(self.map).count() == count {
            Ok(())
        } else {
            Err(Failure::new("the request has a field too many"))
        }
    }

    fn step(&self) -> Result<Step> {
        if self.find("delete").is_ok() {
            self.has_only(1)?;
            let path = self.path("delete")?;
            let what = What::Delete;
            return Ok(Step { path, what });
        }
        if self.find("update").is_ok() {
            let (path, map) = (self.path("update")?, self.find("values")?);
            self.has_only(2)?;
            if self.tree.node(map).kind != Kind::Map {
                return Err(lacks("map for values"));
            }
            let entries = self.tree.entries(map);
            let values = entries.map(|(key, value)| (self.tree.value(key).into_owned(), self.value(value)));
            let what = What::Update(values.collect());
            return Ok(Step { path, what });
        }
        let (path, value) = (self.path("set")?, self.find("value")?);
        self.has_only(2)?;
        let what = What::Set(self.value(value));
        Ok(Step { path, what })
    }

    fn value(&self, id: NodeId) -> Value {
        match (self.tree.node(id).kind, self.tree.node(id).style) {
            (Kind::Map | Kind::List, _) => Value::Several(self.json(id)),
            (_, Style::Double) => Value::Text(self.tree.value(id).into_owned()),
            _ => Value::Word(self.json(id)),
        }
    }

    /// The part of the request with this value.
    fn json(&self, value: NodeId) -> String {
        let (span, tokens) = (self.tree.node(value).span, self.tree.tokens());
        let first = tokens.partition_point(|token| token.span.start < span.start);
        let inside = tokens.iter().skip(first).take_while(|token| token.span.end <= span.end);
        let written = inside.map(|token| match token.kind {
            TokenKind::Plain => with_point(self.tree.raw(token.span)),
            _ => self.tree.raw(token.span).to_string(),
        });
        written.collect()
    }
}

/// PyYAML reads `1e-05` as a text and `1.0e-05` as a number.
fn with_point(word: &str) -> String {
    let is_number = word.ends_with(|last: char| last.is_ascii_digit());
    let Some((number, exponent)) = word.split_once(['e', 'E']).filter(|_| is_number) else {
        return word.to_string();
    };
    let point = if number.contains('.') { "" } else { ".0" };
    let sign = if exponent.starts_with(['-', '+']) { "" } else { "+" };
    format!("{number}{point}e{sign}{exponent}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_program_reads_a_number_with_a_point_and_a_sign() {
        for (word, expected) in [
            ("1e-05", "1.0e-05"),
            ("-2E3", "-2.0e+3"),
            ("1.5e+16", "1.5e+16"),
            ("10", "10"),
            ("true", "true"),
            ("false", "false"),
        ] {
            assert_eq!(with_point(word), expected);
        }
    }
}
