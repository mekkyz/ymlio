//! What is worth knowing about a merge, with the names that the two files have for the person who reads it.

use super::side::Side;
use crate::problem::Note;
use crate::text::Place;

/// A piece of a sentence.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum Word {
    Text(String),
    /// The name of a file stands here.
    File(Side),
}

impl From<&str> for Word {
    fn from(text: &str) -> Word {
        Word::Text(text.into())
    }
}

impl From<String> for Word {
    fn from(text: String) -> Word {
        Word::Text(text)
    }
}

impl From<Side> for Word {
    fn from(side: Side) -> Word {
        Word::File(side)
    }
}

/// A note that does not know the names of the files yet.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Remark {
    pub(super) words: Vec<Word>,
    pub(super) place: Option<Place>,
}

impl Remark {
    pub(super) fn new<const NUMBER: usize>(words: [Word; NUMBER]) -> Remark {
        Remark {
            words: words.into(),
            place: None,
        }
    }

    pub(super) fn at(self, place: Place) -> Remark {
        Remark {
            place: Some(place),
            ..self
        }
    }

    pub(super) fn note(&self, ours: &str, theirs: &str) -> Note {
        let words = self.words.iter().map(|word| match word {
            Word::Text(text) => text,
            Word::File(Side::Ours) => ours,
            Word::File(Side::Theirs) => theirs,
        });
        let note = Note::new(words.collect::<String>());
        match self.place {
            Some(place) => note.at(place),
            None => note,
        }
    }
}
