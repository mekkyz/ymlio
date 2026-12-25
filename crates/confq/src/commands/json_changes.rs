//! What changed as JSON, for all commands that change values.

use super::json_values::{self, without_pointer};
use super::new_keys::UnknownKey;
use super::one_file::{FileChange, is_same};
use super::patched::patched;
use super::{get, own_comments, wants_json};
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::input::STANDARD_INPUT;
use crate::language::parse_named;
use crate::output::print_bytes;
use crate::places::{document_names, object_name};
use confq_core::{Changed, NodeId, Path, Tree, json};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// The changes in the order of the files, and what was left out.
#[derive(Default)]
pub(super) struct Report {
    changes: Vec<String>,
    skipped: Vec<String>,
    notes: Vec<String>,
}

/// True for `--format json`. Without `--dry-run`, the output for `-` is the new text already.
pub(super) fn wants_json_of_changes(call: &Call, file: &str) -> Result<bool> {
    let has_json = wants_json(call)?;
    if has_json && file == STANDARD_INPUT && !call.has("dry-run") {
        let message = "with - as FILE, --format json needs --dry-run, because the new text is printed otherwise";
        return Err(Failure::wrong_use(message));
    }
    Ok(has_json)
}

impl Report {
    /// The values are only for a trial, because one could be a password in the public log of a build server.
    pub(super) fn add(&mut self, change: &FileChange, is_trial: bool) {
        let (before, after) = change.yaml();
        let before = parse_named(&change.place, before);
        let after = before.read_again(after);
        let names = document_names(&before);
        let (mut known, mut objects) = (HashSet::new(), HashMap::new());
        for value in &change.values {
            let document = value.document;
            let find = |tree: &Tree, path: &Path| {
                let found = tree.find(document, path).ok()?;
                let text = text_in(tree, document, path, found.value);
                Some((Some(text), tree.line_number(&found)))
            };
            // a later pair can have changed a value again, or have put another one around it
            let mut places = vec![match &value.to {
                Some(_) => (&value.place, find(&before, &value.place), None),
                None if value.is_removed() => {
                    // one of two equal keys has only a line
                    let typed = || Some((None, value.line.parse().ok()?));
                    (&value.place, find(&before, &value.place).or_else(typed), None)
                }
                None => (&value.place, find(&before, &value.place), find(&after, &value.place)),
            }];
            places.extend(value.to.as_ref().map(|to| (to, None, find(&after, to))));
            for (path, old, new) in places {
                let Some(what) = what_changed(&old, &new) else {
                    continue;
                };
                // an alias can be as before and have a new value
                let has_same_text = || old.as_ref().map(|(text, _)| text) == new.as_ref().map(|(text, _)| text);
                let is_as_before = || is_same((&before, path), (&after, path), document) && has_same_text();
                let tree = if new.is_some() { &after } else { &before };
                let shown = without_pointer(tree, document, path).to_string();
                if what == "changed" && is_as_before() || !known.insert((document, shown.clone())) {
                    continue;
                }
                let is_old = old.is_some();
                let mut fields = fields(&change.place, &names, document, &shown, what);
                for (name, found) in [("old", old), ("new", new)] {
                    let Some((text, line)) = found else { continue };
                    if let Some(text) = text.filter(|_| is_trial && !change.hides_values) {
                        fields.push(format!("\"{name}\": {}", json::string(&text)));
                    }
                    fields.push(format!("\"{name}_line\": {line}"));
                }
                let name = objects
                    .entry(document)
                    .or_insert_with(|| object_name(&before, document));
                fields.extend(name.as_deref().map(object_field));
                // a new value has no comments yet, and an entry with a new place brings its own
                let tree = match is_old {
                    true => Some(&before),
                    false => value.to.as_ref().map(|_| &after),
                };
                let tree = tree.filter(|_| !change.hides_values);
                fields.extend(tree.and_then(|tree| own_comments::field_of_change(tree, document, path)));
                self.changes.push(object(&fields));
            }
        }
    }

    /// The operations of a patch, each value once and with its place in the whole file.
    pub(super) fn add_patch(&mut self, file: &str, before: &Tree, changed: &Changed, document: usize) {
        let after = before.read_again(&changed.text);
        let names = document_names(before);
        let name = object_name(before, document);
        let patched = patched(before, document, &changed.changes);
        for one in patched.iter().filter(|one| !one.is_as_before(document, before, &after)) {
            let (Some(what), Some(path)) = (what_changed(&one.old, &one.new), one.new.as_ref().or(one.old.as_ref()))
            else {
                continue;
            };
            let tree = if one.new.is_some() { &after } else { before };
            let shown = without_pointer(tree, document, path).to_string();
            let mut fields = fields(file, &names, document, &shown, what);
            fields.extend(name.as_deref().map(object_field));
            let old = one.old.as_ref();
            fields.extend(old.and_then(|old| own_comments::field_of_change(before, document, old)));
            self.changes.push(object(&fields));
        }
    }

    pub(super) fn skip(&mut self, file: &str, reason: &str) {
        self.skipped.push(object(&[
            format!("\"file\": {}", json::string(file)),
            format!("\"reason\": {}", json::string(reason)),
        ]));
    }

    pub(super) fn add_unknown(&mut self, unknown: &[UnknownKey]) {
        let notes = unknown.iter().map(|one| format!("    {}", one.as_json()));
        self.notes.extend(notes);
    }

    pub(super) fn print(&self, is_written: bool) -> Result<Answer> {
        // the same output as in 1.0 without one
        let notes = Some(&self.notes).filter(|notes| !notes.is_empty());
        let notes = notes.map(|notes| format!(",\n  \"notes\": {}", list(notes)));
        let text = format!(
            "{{\n  \"written\": {is_written},\n  \"changes\": {},\n  \"skipped\": {}{}\n}}\n",
            list(&self.changes),
            list(&self.skipped),
            notes.unwrap_or_default()
        );
        print_bytes(text.as_bytes())?;
        Ok(Answer::Fine)
    }
}

/// `None` for what is neither in the old file nor in the new one.
fn what_changed<Place>(old: &Option<Place>, new: &Option<Place>) -> Option<&'static str> {
    match (old, new) {
        (None, None) => None,
        (None, Some(_)) => Some("added"),
        (Some(_), None) => Some("removed"),
        (Some(_), Some(_)) => Some("changed"),
    }
}

/// What `get` prints, without the last line break. A value that it refuses in a template is as it is in the file.
fn text_in(tree: &Tree, document: usize, path: &Path, value: NodeId) -> String {
    let as_in_file = || {
        let value = tree.resolve(value).unwrap_or(value);
        let text = json_values::text_of(tree, value);
        text.map_or_else(|| tree.raw(tree.node(value).span).to_string(), Cow::into_owned)
    };
    let text = get::text_of(tree, document, path).unwrap_or_else(|_| as_in_file());
    let end = ["\r\n", "\n"].into_iter().find(|end| text.ends_with(end));
    text.strip_suffix(end.unwrap_or_default()).unwrap_or(&text).to_string()
}

fn fields(file: &str, names: &[String], document: usize, path: &str, what: &str) -> Vec<String> {
    let name = names.get(document).filter(|_| names.len() > 1);
    vec![
        format!("\"file\": {}", json::string(file)),
        format!(
            "\"document\": {}",
            name.map_or("null".into(), |name| json::string(name))
        ),
        format!("\"path\": {}", json::string(path)),
        format!("\"change\": \"{what}\""),
    ]
}

pub(super) fn object_field(name: &str) -> String {
    format!("\"object\": {}", json::string(name))
}

fn object(fields: &[String]) -> String {
    format!("    {{{}}}", fields.join(", "))
}

fn list(lines: &[String]) -> String {
    if lines.is_empty() {
        "[]".into()
    } else {
        format!("[\n{}\n  ]", lines.join(",\n"))
    }
}
