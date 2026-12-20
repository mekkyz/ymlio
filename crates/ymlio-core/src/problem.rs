//! What can be wrong, and what is worth knowing.

use crate::text::{Place, visible};
use std::fmt;

/// A result with a [`Problem`] as its error.
pub type Result<Value, Error = Problem> = std::result::Result<Value, Error>;

/// A mistake or a remark: where it is, one sentence on what it is, and what helps.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Problem {
    /// A short name that stays the same in all versions, such as `missing-colon`.
    pub code: &'static str,
    /// Where it is, `None` if it is about no single place.
    pub place: Option<Place>,
    /// One sentence without a full stop.
    pub message: String,
    /// What to do about it, may be empty.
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

    /// True if a path leads to nothing. False if something is wrong there, such as a key that is there twice.
    pub fn is_missing(&self) -> bool {
        matches!(
            self.code,
            "no-such-document" | "no-such-key" | "no-such-item" | "not-a-map" | "not-a-list"
        )
    }

    /// The same problem with a place.
    pub fn at(mut self, place: Place) -> Problem {
        self.place = Some(place);
        self
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_with_place(formatter, self.place, &self.message)
    }
}

impl std::error::Error for Problem {}

/// Something worth knowing about a result, such as an alias that was written out in full.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Note {
    /// Where it is in the original text, `None` if it is about no single place.
    pub place: Option<Place>,
    /// One sentence without a full stop.
    pub message: String,
    /// The other way to get a result, which the program names with its own flag.
    pub advice: Option<Advice>,
}

impl Note {
    /// A note without a place and without advice.
    pub fn new(message: impl Into<String>) -> Note {
        Note {
            place: None,
            message: message.into(),
            advice: None,
        }
    }

    /// The same note with a place.
    pub fn at(mut self, place: Place) -> Note {
        self.place = Some(place);
        self
    }

    /// The same note with advice.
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

/// What to ask for if a note is not what somebody wanted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Advice {
    /// Read the new value as YAML, to get another type.
    ReadAsYaml,
    /// Keep the new value a text, as it is written.
    KeepAsText,
    /// Split by document from now on.
    SplitByDocument,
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
