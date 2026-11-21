//! Where bash finds quotes in a `.env` file, also in the middle of a value.

use super::change::Open;
use crate::problem::Note;

/// For each place, true if a quote is open there. The places are in the order of the text.
fn open_quotes(text: &str, places: impl IntoIterator<Item = usize>) -> Vec<bool> {
    let (mut open, mut is_escaped, mut has_comment) = (None, false, false);
    let mut before = '\n';
    let mut letters = text.char_indices().peekable();
    let is_open_at = |place| {
        while let Some((_, letter)) = letters.next_if(|(at, _)| *at < place) {
            let is_start = matches!(before, '\n' | ' ' | '\t');
            before = letter;
            if has_comment {
                has_comment = letter != '\n';
            } else if is_escaped {
                is_escaped = false;
            } else {
                match (letter, open) {
                    ('\\', None | Some('"' | '`')) => is_escaped = true,
                    ('"' | '\'' | '`', None) => open = Some(letter),
                    (_, Some(quote)) if quote == letter => open = None,
                    ('#', None) => has_comment = is_start,
                    _ => {}
                }
            }
        }
        open.is_some()
    };
    places.into_iter().map(is_open_at).collect()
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
