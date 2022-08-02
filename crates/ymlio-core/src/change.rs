//! Changes: what happens to the data, and where it happens in the text.

use crate::path::Path;
use crate::problem::{Note, Problem, Result};
use crate::proof::Proof;
use crate::text::{Lines, Span};

/// What happens to one value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Action {
    /// It becomes this YAML text.
    Replace(String),
    /// It is new, with this YAML text.
    Add(String),
    /// It goes, with its key and its comments.
    Delete,
}

/// One change to the data. The new data has to be the old data with exactly the wanted changes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Change {
    /// The number of the document, the first one is 0.
    pub document: usize,
    /// Where it happens. For a new item it ends with its number and not with [`Step::NewItem`](crate::Step::NewItem)
    /// once it is done.
    pub path: Path,
    /// What happens.
    pub action: Action,
}

/// One change to the text. All other bytes stay.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Edit {
    /// The piece that goes, empty to add something.
    pub span: Span,
    /// The text that comes there.
    pub text: String,
}

/// A whole text after changes. It can only be there with a [`Proof`], so it may be written.
#[derive(Clone, PartialEq, Debug)]
pub struct Changed {
    /// The new text.
    pub text: String,
    /// What is different in the data.
    pub changes: Vec<Change>,
    /// What is worth knowing about it.
    pub notes: Vec<Note>,
    /// Shows that nothing else is different.
    pub proof: Proof,
}

/// Puts edits into a text. Their order does not matter, only edits at the same place keep theirs.
/// Edits that overlap or cut a character are refused.
///
/// ```
/// use ymlio_core::{Edit, Span, apply};
///
/// let edit = Edit { span: Span::new(6, 8), text: "90".into() };
/// assert_eq!(apply("port: 80 # web\n", &[edit])?, "port: 90 # web\n");
/// # Ok::<(), ymlio_core::Problem>(())
/// ```
pub fn apply(text: &str, edits: &[Edit]) -> Result<String> {
    let mut sorted: Vec<&Edit> = edits.iter().collect();
    sorted.sort_by_key(|edit| edit.span);
    let added: usize = edits.iter().map(|edit| edit.text.len()).sum();
    let mut result = String::with_capacity(text.len() + added);
    let mut at = 0;
    for edit in sorted {
        let range = edit.span.range();
        let (Some(before), Some(_)) = (text.get(at..range.start), text.get(range.clone())) else {
            let hint = "this is a mistake in ymlio, please report it";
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
