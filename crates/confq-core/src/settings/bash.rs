//! Where bash finds quotes in a `.env` file, also in the middle of a value.

use super::change::Open;
use crate::problem::Note;

/// Where bash is in a text.
struct State {
    open: Option<char>,
    is_escaped: bool,
    has_comment: bool,
    before: char,
}

impl State {
    fn behind(before: char) -> State {
        State {
            open: None,
            is_escaped: false,
            has_comment: false,
            before,
        }
    }

    fn read(&mut self, letter: char) {
        let is_start = matches!(self.before, '\n' | ' ' | '\t');
        self.before = letter;
        if self.has_comment {
            self.has_comment = letter != '\n';
        } else if self.is_escaped {
            self.is_escaped = false;
        } else {
            match (letter, self.open) {
                ('\\', None | Some('"' | '`')) => self.is_escaped = true,
                ('"' | '\'' | '`', None) => self.open = Some(letter),
                (_, Some(quote)) if quote == letter => self.open = None,
                ('#', None) => self.has_comment = is_start,
                _ => {}
            }
        }
    }
}

/// For each place, true if a quote is open there. The places are in the order of the text.
pub(super) fn open_quotes(text: &str, places: impl IntoIterator<Item = usize>) -> Vec<bool> {
    let mut state = State::behind('\n');
    let mut letters = text.char_indices().peekable();
    let is_open_at = |place| {
        while let Some((_, letter)) = letters.next_if(|(at, _)| *at < place) {
            state.read(letter);
        }
        state.open.is_some()
    };
    places.into_iter().map(is_open_at).collect()
}

/// The quote that is open at the end of a part of a line, if none is open in front of it.
pub(super) fn open_at_the_end(part: &str, before: char) -> Option<char> {
    let mut state = State::behind(before);
    part.chars().for_each(|letter| state.read(letter));
    state.open
}

/// About a name that is a part of another value for bash, such as the one below `A=it's`.
pub(super) fn note_open_quote(open: &Open, name: &str, at: usize) -> Option<Note> {
    if !open.settings.is_env() {
        return None;
    }
    let above = open.reading.entries.iter().map(|entry| entry.span);
    let above: Vec<_> = above.take_while(|span| span.end as usize <= at).collect();
    let states = open_quotes(open.text, above.iter().map(|span| span.end as usize).chain([at]));
    // the lines behind the first one only look wrong because of it
    let first = states.iter().rposition(|is_open| !is_open).map_or(0, |last| last + 1);
    let line = open.reading.place(*above.get(first)?).line;
    let message = format!("a quote is open there for bash, so it reads {name} as a part of this value");
    Some(Note::new(format!("line {line}: {message}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_are_open_as_in_bash() {
        for (text, expected) in [
            ("A=it's\n", true),
            ("A=it\\'s\n", false),
            ("A='it's'\n", true),
            ("A=\"it's\"\nB='a\"b'\n", false),
            ("A=x # it's\n# don't\nB=1\n", false),
            ("A=x#it's\n", true),
            ("A=5\" # x\n", true),
            ("A=\"a\\\"b\"\n", false),
            ("A=a`b\n", true),
            ("A=it's\nB=it's\n", false),
        ] {
            assert_eq!(open_quotes(text, [text.len()]), [expected], "{text:?}");
        }
        assert_eq!(open_quotes("A=it's\nB=it's\n", [2, 7, 14]), [false, true, false]);
    }
}
