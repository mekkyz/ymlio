//! The comments at a value: a field in JSON, lines for `--comments`, and notes for a change.

use super::generated::last_line_of_sign;
use super::one_file::is_same;
use crate::output::{one_line, plural, say_note, say_notes};
use confq_core::{Action, Change, Changed, Note, OwnComment, Path, Tree, json};

/// For `get` and `paths`. In `.env` and INI files nobody sees comments without asking.
pub(super) fn field(tree: &Tree, document: usize, path: &Path, is_asked: bool) -> Option<String> {
    let is_shown = is_asked || !tree.is_settings() && !tree.hides_values();
    is_shown.then(|| as_field(&tree.own_comments(document, path))).flatten()
}

/// For a changed value.
pub(super) fn field_of_change(tree: &Tree, document: usize, path: &Path) -> Option<String> {
    let is_shown = !tree.is_settings();
    is_shown.then(|| as_field(&at_change(tree, document, path))).flatten()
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

/// The comments at changed places that ask for care, such as `never less than 3`. Each one comes once.
pub(super) fn warnings<'p>(tree: &Tree, places: impl IntoIterator<Item = (usize, &'p Path)>) -> Vec<OwnComment> {
    let own = places
        .into_iter()
        .flat_map(|(document, path)| at_change(tree, document, path));
    let without_text = |comment: OwnComment| OwnComment {
        text: comment.text.filter(|_| !tree.is_settings()),
        ..comment
    };
    let mut own: Vec<OwnComment> = own.filter(|comment| comment.is_warning).map(without_text).collect();
    if !own.is_empty() {
        // a generated file has a note of its own
        let last = last_line_of_sign(tree.text());
        own.retain(|comment| comment.place.line > last);
    }
    own.sort_by_key(|comment| comment.place.offset);
    own.dedup();
    own
}

/// The same without the values that were right already.
pub(super) fn warnings_of(tree: &Tree, changed: &Changed) -> Vec<OwnComment> {
    let mut after = None;
    let is_other = |change: &&Change| {
        if warnings(tree, [(change.document, &change.path)]).is_empty() {
            return false;
        }
        let after = after.get_or_insert_with(|| tree.read_again(&changed.text));
        let place = |tree| (tree, &change.path);
        !matches!(change.action, Action::Replace(_)) || !is_same(place(tree), place(after), change.document)
    };
    let places = changed.changes.iter().filter(is_other);
    warnings(tree, places.map(|change| (change.document, &change.path)))
}

/// The comments that somebody has to know who changes this value.
fn at_change(tree: &Tree, document: usize, path: &Path) -> Vec<OwnComment> {
    let mut comments = tree.bans_around(document, path);
    // both can stand on one line, as in `- name: x`
    let own = tree.own_comments(document, path);
    comments.retain(|comment| !own.contains(comment));
    comments.extend(own);
    comments.sort_by_key(|comment| comment.place.offset);
    comments.dedup();
    comments
}

/// Says what stands beside the changed values of each file. Nobody reads hundreds of notes.
pub(super) fn say_warnings<'c>(files: impl IntoIterator<Item = (&'c str, &'c [OwnComment], bool)>) {
    const MOST_SHOWN: usize = 5;
    const LONGEST: usize = 120;
    let mut left_out = 0;
    let mut rest = MOST_SHOWN;
    for (file, comments, is_hidden) in files {
        let note = |comment: &OwnComment| {
            let text = comment.text.as_ref().filter(|_| !is_hidden);
            let message = match text {
                Some(text) => format!("this comment looks like a warning: {}", one_line(text, LONGEST)),
                None => {
                    "this comment looks like a warning, but it is not shown, because it could have a password in it"
                        .into()
                }
            };
            Note::new(message).at(comment.place)
        };
        let shown: Vec<Note> = comments.iter().take(rest).map(note).collect();
        left_out += comments.len() - shown.len();
        rest -= shown.len();
        say_notes(file, &shown);
    }
    if left_out > 0 {
        let verb = if left_out == 1 { "looks" } else { "look" };
        let what = plural(left_out, "more comment");
        say_note(format!("{what} at changed values {verb} like a warning"));
    }
}
