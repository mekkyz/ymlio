//! The comments at a value: a field in JSON, and lines for `--comments`.

use crate::output::say_notes;
use confq_core::{Note, OwnComment, Path, Tree, json};

/// For `get` and `paths`. In `.env` and INI files nobody sees comments without asking.
pub(super) fn field(tree: &Tree, document: usize, path: &Path, is_asked: bool) -> Option<String> {
    let is_shown = is_asked || !tree.is_settings();
    is_shown.then(|| as_field(&tree.own_comments(document, path))).flatten()
}

/// `None` without comments.
fn as_field(comments: &[OwnComment]) -> Option<String> {
    let one = |comment: &OwnComment| {
        let text = comment.text.as_deref().map_or("null".into(), json::string);
        format!("{{\"line\": {}, \"text\": {text}}}", comment.place.line)
    };
    let list: Vec<String> = comments.iter().map(one).collect();
    (!list.is_empty()).then(|| format!("\"comments\": [{}]", list.join(", ")))
}

/// What `--comments` leaves out, because it could be a password.
#[derive(Default)]
pub(super) struct Hidden(Vec<(String, Note)>);

impl Hidden {
    /// The comments that can be shown, each with its marks.
    pub(super) fn shown(&mut self, file: &str, tree: &Tree, document: usize, path: &Path) -> Vec<String> {
        let own = tree.own_comments(document, path);
        let mut shown = Vec::new();
        for comment in own {
            match comment.text {
                Some(text) => shown.push(text),
                None => {
                    let message = "this comment is not shown, because it could be an old value or a password";
                    self.0.push((file.to_string(), Note::new(message).at(comment.place)));
                }
            }
        }
        shown
    }

    pub(super) fn say(&self) {
        let mut files: Vec<&str> = self.0.iter().map(|(file, _)| file.as_str()).collect();
        files.dedup();
        for file in files {
            say_notes(
                file,
                self.0.iter().filter(|(other, _)| other == file).map(|(_, note)| note),
            );
        }
    }
}
