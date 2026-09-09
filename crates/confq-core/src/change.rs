//! Changes to the data, and edits to the text.

use crate::path::Path;
use crate::problem::{Note, Problem, Result};
use crate::program::PROGRAM;
use crate::proof::Proof;
use crate::text::{Lines, Span};

/// What happens to one value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Action {
    /// Replaced by this YAML.
    Replace(String),
    /// Added with this YAML.
    Add(String),
    /// Deleted together with its key and comments.
    Delete,
    /// The key gets this name, and its value stays.
    Rename(String),
    /// The entries of a map or a list have another order.
    Sort,
    /// The entry is at this path now, with its value and its comments.
    Move(Path),
}

/// One change to the data.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Change {
    /// The document, counted from 0.
    pub document: usize,
    /// Where it happens. A new item has its final index here, not [`Step::NewItem`](crate::Step::NewItem).
    pub path: Path,
    /// What happens.
    pub action: Action,
}

/// One change to the text.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Edit {
    /// The bytes to replace, empty for an insertion.
    pub span: Span,
    /// The replacement.
    pub text: String,
}

/// A changed text. It always comes with a [`Proof`], so it is safe to write.
#[derive(Clone, PartialEq, Debug)]
pub struct Changed {
    /// The whole new text.
    pub text: String,
    /// The changes to the data.
    pub changes: Vec<Change>,
    /// Remarks for the user.
    pub notes: Vec<Note>,
    /// The proof that nothing else changed.
    pub proof: Proof,
}

/// Applies edits in any order. Overlapping edits and edits that cut a character are refused.
pub fn apply(text: &str, edits: &[Edit]) -> Result<String> {
    let mut sorted: Vec<&Edit> = edits.iter().collect();
    sorted.sort_by_key(|edit| edit.span);
    let added: usize = edits.iter().map(|edit| edit.text.len()).sum();
    let mut result = String::with_capacity(text.len() + added);
    let mut at = 0;
    for edit in sorted {
        let range = edit.span.range();
        let (Some(before), Some(_)) = (text.get(at..range.start), text.get(range.clone())) else {
            let hint = format!("this is a mistake in {PROGRAM}, please report it");
            return Err(
                Problem::new("wrong-edit", "two changes do not fit together at this place", hint)
                    .at(Lines::new(text).place(text, range.start)),
            );
        };
        result.push_str(before);
        result.push_str(&edit.text);
        at = range.end;
    }
    result.push_str(text.get(at..).unwrap_or_default());
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(start: usize, end: usize, text: &str) -> Edit {
        Edit {
            span: Span::new(start, end),
            text: text.into(),
        }
    }

    #[test]
    fn edits_replace_add_and_delete() {
        let edits = [
            edit(7, 10, ""),
            edit(0, 1, "ä"),
            edit(3, 3, "1"),
            edit(3, 3, "2"),
            edit(4, 6, "x"),
            edit(10, 10, "!"),
        ];
        assert_eq!(apply("abcdefghij", &edits).unwrap(), "äbc12dxg!");
        assert_eq!(apply("abc", &[]).unwrap(), "abc");
    }

    #[test]
    fn edits_that_do_not_fit_are_refused() {
        for edits in [
            vec![edit(0, 3, ""), edit(2, 4, "")],
            vec![edit(0, 99, "")],
            vec![edit(1, 2, "")],
            vec![edit(4, 2, "")],
        ] {
            assert_eq!(apply("äbcdef", &edits).unwrap_err().code, "wrong-edit", "{edits:?}");
        }
    }
}
