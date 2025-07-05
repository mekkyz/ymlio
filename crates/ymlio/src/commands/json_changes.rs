//! What changed as JSON, for `set`, `delete` and `patch`.

use super::json_values::without_pointer;
use super::one_file::FileChange;
use super::wants_json;
use crate::command_line::Call;
use crate::failure::{Answer, Failure, Result};
use crate::input::STANDARD_INPUT;
use crate::output::print_bytes;
use crate::places::document_names;
use ymlio_core::{Action, Change, Tree, json, parse};

/// The changes in the order of the files, and what was left out.
#[derive(Default)]
pub(super) struct Report {
    changes: Vec<String>,
    skipped: Vec<String>,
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
        let (before, after) = (parse(&change.before), parse(&change.after.text));
        let names = document_names(&before);
        for value in &change.values {
            let in_tree = |tree: &Tree| {
                let found = tree.find(value.document, &value.path).ok()?;
                let text = tree.get(value.document, &value.path).map(|shown| shown.text);
                Some((text.unwrap_or_default(), tree.line_number(&found)))
            };
            // a value can have changed twice, and its alias before it
            let old = in_tree(&before);
            let new = value.new.as_ref().and_then(|_| in_tree(&after));
            let what = match (&old, &value.new) {
                (_, None) => "removed",
                (None, _) => "added",
                _ => "changed",
            };
            let tree = if value.new.is_some() { &after } else { &before };
            let shown = without_pointer(tree, value.document, &value.path).to_string();
            let mut fields = fields(&change.place, &names, value.document, &shown, what);
            for (name, found) in [("old", old), ("new", new)] {
                let Some((text, line)) = found else { continue };
                if is_trial {
                    fields.push(format!("\"{name}\": {}", json::string(&text)));
                }
                fields.push(format!("\"{name}_line\": {line}"));
            }
            self.changes.push(object(&fields));
        }
    }

    /// The operations of a patch. A later one can move the lines and items of an earlier one, so there are no lines.
    pub(super) fn add_patch(&mut self, file: &str, tree: &Tree, changes: &[Change]) {
        let names = document_names(tree);
        for change in changes {
            let what = match change.action {
                Action::Add(_) => "added",
                Action::Replace(_) => "changed",
                Action::Delete => "removed",
            };
            let path = change.path.to_string();
            self.changes
                .push(object(&fields(file, &names, change.document, &path, what)));
        }
    }

    pub(super) fn skip(&mut self, file: &str, reason: &str) {
        self.skipped.push(object(&[
            format!("\"file\": {}", json::string(file)),
            format!("\"reason\": {}", json::string(reason)),
        ]));
    }

    pub(super) fn print(&self, is_written: bool) -> Result<Answer> {
        let text = format!(
            "{{\n  \"written\": {is_written},\n  \"changes\": {},\n  \"skipped\": {}\n}}\n",
            list(&self.changes),
            list(&self.skipped)
        );
        print_bytes(text.as_bytes())?;
        Ok(Answer::Fine)
    }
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
