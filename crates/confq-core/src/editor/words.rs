//! A text over several lines as words and gaps, each with the piece of the file it comes from.

use crate::lines::{lines, skip_blanks, slice, without_break};
use crate::text::break_length;
use crate::tree::Style;
use crate::value::escape;

const BLANKS: [char; 2] = [' ', '\t'];
const GAPS: [char; 3] = [' ', '\t', '\n'];

/// What the file says and what it means.
#[derive(Clone, Default, Debug)]
pub(super) struct Piece {
    pub(super) source: String,
    pub(super) value: String,
}

impl Piece {
    fn add(&mut self, source: &str, value: &str) {
        self.source.push_str(source);
        self.value.push_str(value);
    }
}

/// Starts and ends with a gap, which can be empty.
#[derive(Debug)]
pub(super) struct Words {
    pub(super) words: Vec<Piece>,
    pub(super) gaps: Vec<Piece>,
    /// Behind a word, such as `\` at the end of a line. It belongs to what follows.
    without_value: String,
}

impl Words {
    fn new() -> Words {
        Words {
            words: Vec::new(),
            gaps: vec![Piece::default()],
            without_value: String::new(),
        }
    }

    pub(super) fn of_text(text: &str) -> Words {
        let mut found = Words::new();
        found.add_text(text);
        found.closed()
    }

    /// Plain and quoted text without the quotes. `None` if an escape is not known.
    pub(super) fn of_flow(source: &str, style: Style) -> Option<Words> {
        let mut found = Words::new();
        let mut at = 0;
        while let Some(character) = slice(source, at, source.len()).chars().next() {
            let is_escape = character == '\\' && style == Style::Double;
            let blanks_end = skip_blanks(source, at);
            let (breaks, breaks_end) = skip_breaks(source, if is_escape { at + 1 } else { blanks_end });
            let (end, value) = if breaks > 0 {
                let is_space = breaks == 1 && !is_escape;
                let value = if is_space { " ".into() } else { "\n".repeat(breaks - 1) };
                (breaks_end, value)
            } else if is_escape {
                let (character, end) = escape(source, at)?;
                (end, character.into())
            } else if blanks_end > at {
                (blanks_end, slice(source, at, blanks_end).into())
            } else {
                let is_written_twice = character == '\'' && style == Style::Single;
                let length = character.len_utf8() * if is_written_twice { 2 } else { 1 };
                (at + length, character.into())
            };
            found.add(slice(source, at, end), &value);
            at = end;
        }
        Some(found.closed())
    }

    /// Lines behind `>`, without the last line break.
    pub(super) fn of_folded(body: &str, indent: usize) -> Words {
        let mut found = Words::new();
        let mut gap = Piece::default();
        // the line breaks around a line with more spaces stay
        let mut was_deep = None;
        for line in lines(body) {
            let content = without_break(line);
            let line_break = slice(line, content.len(), line.len());
            let (margin, content) = content.split_at_checked(indent).unwrap_or((content, ""));
            if content.is_empty() {
                gap.add(line, "\n");
                continue;
            }
            let is_deep = content.starts_with(BLANKS);
            let value = match (was_deep, gap.value.len()) {
                (Some(false), 0) if !is_deep => " ".into(),
                (Some(before), blank_lines) if before || is_deep => "\n".repeat(blank_lines + 1),
                (_, blank_lines) => "\n".repeat(blank_lines),
            };
            found.add(&(gap.source + margin), &value);
            found.add_text(content);
            gap = Piece {
                source: line_break.into(),
                value: String::new(),
            };
            was_deep = Some(is_deep);
        }
        found.closed()
    }

    fn add_text(&mut self, text: &str) {
        for character in text.chars() {
            let written = character.encode_utf8(&mut [0; 4]).to_string();
            self.add(&written, &written);
        }
    }

    fn add(&mut self, source: &str, value: &str) {
        let is_in_gap = self.gaps.len() > self.words.len();
        if value.is_empty() && !is_in_gap {
            self.without_value.push_str(source);
            return;
        }
        let is_gap = value.chars().all(|character| GAPS.contains(&character));
        let pieces = if is_gap { &mut self.gaps } else { &mut self.words };
        if is_gap != is_in_gap {
            pieces.push(Piece::default());
        }
        if let Some(piece) = pieces.last_mut() {
            piece.add(&std::mem::take(&mut self.without_value), "");
            piece.add(source, value);
        }
    }

    fn closed(mut self) -> Words {
        if self.gaps.len() == self.words.len() {
            self.gaps.push(Piece::default());
        }
        if let Some(gap) = self.gaps.last_mut() {
            gap.add(&std::mem::take(&mut self.without_value), "");
        }
        self
    }

    pub(super) fn value(&self) -> String {
        self.joined(|piece| &piece.value)
    }

    pub(super) fn source(&self) -> String {
        self.joined(|piece| &piece.source)
    }

    fn joined(&self, part: impl Fn(&Piece) -> &String) -> String {
        let mut text = String::new();
        for (number, gap) in self.gaps.iter().enumerate() {
            text.push_str(part(gap));
            text.push_str(self.words.get(number).map_or("", |word| part(word)));
        }
        text
    }
}

/// Counts the line breaks from here on and returns the position behind them and their blanks.
fn skip_breaks(text: &str, from: usize) -> (usize, usize) {
    let (mut count, mut at) = (0, from);
    loop {
        let length = break_length(text.as_bytes(), at);
        if length == 0 {
            return (count, at);
        }
        count += 1;
        at = skip_blanks(text, at + length);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(words: &Words) -> Vec<(String, String)> {
        let pairs = |piece: &Piece| (piece.source.clone(), piece.value.clone());
        let mut found = vec![pairs(&words.gaps[0])];
        for (word, gap) in words.words.iter().zip(&words.gaps[1..]) {
            found.extend([pairs(word), pairs(gap)]);
        }
        found
    }

    fn check(words: &Words, expected: &[(&str, &str)]) {
        let expected = expected
            .iter()
            .map(|(source, value)| (source.to_string(), value.to_string()));
        assert_eq!(pieces(words), expected.collect::<Vec<_>>());
    }

    #[test]
    fn words_know_where_they_come_from() {
        check(
            &Words::of_flow("a \n \n b\\x41\\\n  c\\n\\  d", Style::Double).unwrap(),
            &[
                ("", ""),
                ("a", "a"),
                (" \n \n ", "\n"),
                ("b\\x41\\\n  c", "bAc"),
                ("\\n\\  ", "\n  "),
                ("d", "d"),
                ("", ""),
            ],
        );
        check(
            &Words::of_flow("it''s\r\n  \\n", Style::Single).unwrap(),
            &[("", ""), ("it''s", "it's"), ("\r\n  ", " "), ("\\n", "\\n"), ("", "")],
        );
        check(
            &Words::of_folded("  a b\n  c\n\n  d\n    e\n  f", 2),
            &[
                ("  ", ""),
                ("a", "a"),
                (" ", " "),
                ("b", "b"),
                ("\n  ", " "),
                ("c", "c"),
                ("\n\n  ", "\n"),
                ("d", "d"),
                ("\n    ", "\n  "),
                ("e", "e"),
                ("\n  ", "\n"),
                ("f", "f"),
                ("", ""),
            ],
        );
        check(&Words::of_text(""), &[("", "")]);
        assert!(Words::of_flow("\\q", Style::Double).is_none());
    }
}
