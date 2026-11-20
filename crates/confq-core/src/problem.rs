//! Errors and notes.

use crate::text::{Place, visible};
use std::fmt;

/// A result with a [`Problem`] as its error.
pub type Result<Value, Error = Problem> = std::result::Result<Value, Error>;

/// A mistake: where it is, what is wrong, and what helps.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Problem {
    /// A stable name such as `missing-colon`.
    pub code: &'static str,
    /// `None` if it belongs to no single place.
    pub place: Option<Place>,
    /// One sentence without a full stop.
    pub message: String,
    /// What to do about it, can be empty.
    pub hint: String,
}

impl Problem {
    /// A problem without a place.
    pub fn new(code: &'static str, message: impl Into<String>, hint: impl Into<String>) -> Problem {
        Problem {
            code,
            place: None,
            message: message.into(),
            hint: hint.into(),
        }
    }

    /// True if a path leads to nothing. False if something is wrong there, such as a duplicate key.
    pub fn is_missing(&self) -> bool {
        matches!(
            self.code,
            "no-such-document" | "no-such-key" | "no-such-item" | "not-a-map" | "not-a-list"
        )
    }

    /// Adds a place.
    pub fn at(mut self, place: Place) -> Problem {
        self.place = Some(place);
        self
    }

    /// For a text that is not written yet, so nobody can look there.
    pub(crate) fn without_place(self) -> Problem {
        Problem { place: None, ..self }
    }

    /// Puts `what: ` before the message.
    pub(crate) fn during(mut self, what: impl fmt::Display) -> Problem {
        self.message = format!("{what}: {}", self.message);
        self
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_with_place(formatter, self.place, &self.message)
    }
}

impl std::error::Error for Problem {}

/// A remark on a result, such as an expanded alias.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Note {
    /// The place in the original text.
    pub place: Option<Place>,
    /// One sentence without a full stop.
    pub message: String,
    /// An option that gives a different result.
    pub advice: Option<Advice>,
}

impl Note {
    /// A note without place and advice.
    pub fn new(message: impl Into<String>) -> Note {
        Note {
            place: None,
            message: message.into(),
            advice: None,
        }
    }

    /// True for `a.b is a new key`. Other notes can end in the same way with a comment of the file, and have a place.
    pub fn names_new_key(&self) -> bool {
        self.place.is_none() && self.message.ends_with("is a new key")
    }

    /// Adds a place.
    pub fn at(mut self, place: Place) -> Note {
        self.place = Some(place);
        self
    }

    /// Adds advice.
    pub fn advise(mut self, advice: Advice) -> Note {
        self.advice = Some(advice);
        self
    }
}

impl fmt::Display for Note {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_with_place(formatter, self.place, &self.message)
    }
}

/// What to change if the result is not what was wanted.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Advice {
    /// Read the new value as YAML.
    ReadAsYaml,
    /// Keep the new value as text.
    KeepAsText,
    /// Keep the quotes around the new value as part of the text.
    KeepQuotes,
    /// Keep the lines of the new value as they are.
    KeepLines,
    /// Write the new value without the added quotes.
    LeaveQuotesOut,
    /// Read the end of the new value as a comment.
    WriteComment,
    /// Bring a new comment with the new value.
    ChangeComment,
    /// Split by document from now on.
    SplitByDocument,
    /// Look at the other places with the old name of a key.
    ChangeOthers,
}

fn write_with_place(formatter: &mut fmt::Formatter<'_>, place: Option<Place>, message: &str) -> fmt::Result {
    if let Some(place) = place {
        write!(formatter, "{place}: ")?;
    }
    formatter.write_str(&visible(message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_problem_shows_its_place_and_no_control_characters() {
        let problem = Problem::new("missing-colon", "a colon is missing after \x1b[31m", "add it");
        assert_eq!(problem.to_string(), "a colon is missing after \\x1b[31m");
        let place = Place {
            offset: 12,
            line: 3,
            column: 5,
        };
        assert_eq!(
            problem.at(place).to_string(),
            "line 3, column 5: a colon is missing after \\x1b[31m"
        );
    }

    #[test]
    fn a_note_keeps_its_advice() {
        let note = Note::new("3.10 is read as 3.1").advise(Advice::KeepAsText);
        assert_eq!(
            (note.to_string().as_str(), note.advice),
            ("3.10 is read as 3.1", Some(Advice::KeepAsText))
        );
        assert_eq!(
            note.at(Place {
                offset: 0,
                line: 1,
                column: 1
            })
            .to_string(),
            "line 1, column 1: 3.10 is read as 3.1"
        );
    }
}
