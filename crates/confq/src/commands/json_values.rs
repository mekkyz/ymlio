//! Values as JSON, for `get` and `paths`.

use super::own_comments::field;
use super::questions::{Answered, Answers, Question};
use crate::failure::{Answer, Failure, Result};
use crate::fence;
use crate::output::{plural, print_text, say_note};
use crate::places::document_names;
use confq_core::{JsonWriter, Kind, NodeId, Path, Position, Step, Tree, json};
use std::borrow::Cow;

/// The list, one line for each value.
#[derive(Default)]
pub(super) struct Entries {
    lines: Vec<String>,
    lost_tags: usize,
    /// A map or a list with something in it has the number of its entries in place of its data.
    is_outline: bool,
    /// Only names are asked for, so the values of a `.env` file are left out.
    is_for_names: bool,
    /// Exactly one value is asked for.
    is_for_one: bool,
    has_hidden: bool,
    /// Comments are asked for, also in a `.env` file.
    has_comments: bool,
}

impl Entries {
    pub(super) fn new(is_outline: bool) -> Entries {
        Entries {
            is_outline,
            ..Entries::default()
        }
    }

    /// For `paths`, which only shows the names in a `.env` file.
    pub(super) fn only_names(&mut self) {
        self.is_for_names = true;
    }

    /// For `get` with the path of a single value.
    pub(super) fn only_one(&mut self) {
        self.is_for_one = true;
    }

    /// For the flag `--comments`.
    pub(super) fn with_comments(&mut self, is_asked: bool) {
        self.has_comments = is_asked;
    }

    /// Adds these values of a file, or none if one of them cannot be written.
    pub(super) fn add(&mut self, file: &str, tree: &Tree, found: &[Answered]) -> confq_core::Result<()> {
        let names = document_names(tree);
        let mut writer = JsonWriter::new(tree);
        let mut lines = Vec::with_capacity(found.len());
        let word = |text: Option<Cow<str>>| text.map_or_else(|| "null".into(), |text| json::string(&text));
        for Answered { document, path, found } in found {
            let value = tree.resolve(found.value)?;
            let path = &*without_pointer(tree, *document, path);
            let kind = if tree.is_only_block(value, path) {
                "seq".into()
            } else {
                tree.type_name(value)
            };
            let name = names.get(*document).filter(|_| names.len() > 1);
            let count = match tree.node(value).kind {
                Kind::Map if self.is_outline => tree.entries(value).count(),
                Kind::List if self.is_outline => tree.children(value).count(),
                _ => 0,
            };
            // an agent gets a password only if it asks for exactly this value
            let is_asked = self.is_for_one && !tree.node(value).is_collection();
            let is_hidden = tree.hides_values() && (self.is_for_names || fence::is_closed() && !is_asked);
            self.has_hidden |= is_hidden && !self.is_for_names;
            let last = match count {
                _ if is_hidden => "\"data\": null".into(),
                0 => format!("\"data\": {}", writer.write(value, path)?),
                count => format!("\"entries\": {count}"),
            };
            let comments = field(tree, *document, path, self.has_comments);
            let comments = comments.map_or(String::new(), |field| format!("{field}, "));
            lines.push(format!(
                "  {{\"file\": {}, \"document\": {}, \"path\": {}, \"line\": {}, \"type\": {}, \"value\": {}, {comments}{last}}}",
                json::string(file),
                word(name.map(Cow::from)),
                json::string(&path.to_string()),
                tree.line_number(found),
                json::string(&kind),
                word(text_of(tree, value).filter(|_| !is_hidden)),
            ));
        }
        self.lines.append(&mut lines);
        self.lost_tags += writer.lost_tags();
        Ok(())
    }

    /// A note says what is left out.
    pub(super) fn into_text(self) -> String {
        if self.lost_tags > 0 {
            let (tags, verb) = (
                plural(self.lost_tags, "tag"),
                if self.lost_tags == 1 { "is" } else { "are" },
            );
            say_note(format!(
                "{tags} such as !Ref {verb} left out in data, because JSON has none"
            ));
        }
        if self.has_hidden {
            say_note("values that can be passwords are left out, only one file with the path of one value shows it");
        }
        match self.lines.as_slice() {
            [] => "[]\n".into(),
            lines => format!("[\n{}\n]\n", lines.join(",\n")),
        }
    }
}

/// The same path for a JSON Pointer, in which a number can be a key or an item.
pub(super) fn without_pointer<'path>(tree: &Tree, document: usize, path: &'path Path) -> Cow<'path, Path> {
    if !path.steps().iter().any(|step| matches!(step, Step::Pointer(_))) {
        return Cow::Borrowed(path);
    }
    let mut plain = Path::default();
    for step in path.steps() {
        let around = tree.find(document, &plain).and_then(|found| tree.resolve(found.value));
        let is_list = |around| tree.node(around).kind == Kind::List || tree.is_only_block(around, &plain);
        let is_list = around.is_ok_and(is_list);
        let step = match (step, step.as_position()) {
            (Step::Pointer(_), Some(Position::At(index))) if is_list => Step::Index(index),
            (Step::Pointer(key), _) => Step::Key(key.clone()),
            _ => step.clone(),
        };
        plain = plain.join(step);
    }
    Cow::Owned(plain)
}

/// As in `log`: without quotes, empty for null, and `None` for a map or a list.
pub(super) fn text_of<'tree>(tree: &'tree Tree, value: NodeId) -> Option<Cow<'tree, str>> {
    let node = tree.node(value);
    match tree.bare_action(value) {
        Some(action) => Some(action.into()),
        None if node.is_plain() && tree.is_tagged(value, "null") => Some("".into()),
        None => (node.kind == Kind::Scalar).then(|| tree.value(value)),
    }
}

/// In a folder, a file with a value that cannot be written does not stop the others.
pub(super) fn answer_as_json(
    question: &Question,
    is_outline: bool,
    mut add: impl FnMut(&mut Entries, &Answers) -> confq_core::Result<()>,
) -> Result<Answer> {
    let mut entries = Entries::new(is_outline);
    let mut failures = Vec::new();
    let mut rest = question.ask(|file| match add(&mut entries, file) {
        Ok(()) => Ok(()),
        Err(problem) => {
            let failure = Failure::from(problem).in_file(file.name);
            if question.is_folder {
                failures.push(failure);
                return Ok(());
            }
            Err(failure)
        }
    })?;
    failures.into_iter().for_each(|failure| rest.add(failure));
    if question.is_folder || !rest.has_failures() {
        print_text(&entries.into_text())?;
    }
    rest.finish()
}
