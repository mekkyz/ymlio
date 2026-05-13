//! Positions in a text, and text that is safe to print.

use crate::lines::slice;
use crate::problem::{Problem, Result};
use std::borrow::Cow;
use std::fmt::{self, Write as _};
use std::ops::Range;

/// The byte order mark, common in files from Windows.
pub(crate) const BYTE_ORDER_MARK: &str = "\u{FEFF}";

/// A byte range of a text.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Span {
    /// The first byte.
    pub start: u32,
    /// The byte after the last one.
    pub end: u32,
}

impl Span {
    /// The parser refuses texts above 4 GB, so 32 bits are enough.
    pub fn new(start: usize, end: usize) -> Span {
        Span {
            start: offset(start),
            end: offset(end),
        }
    }

    /// The range for `text.get(...)`.
    pub fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }

    /// The number of bytes.
    pub fn len(self) -> usize {
        self.range().len()
    }

    /// True for a range without bytes.
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// True if `other` is completely inside.
    pub fn contains(self, other: Span) -> bool {
        self.start <= other.start && other.end <= self.end
    }
}

pub(crate) fn offset(place: usize) -> u32 {
    u32::try_from(place).unwrap_or(u32::MAX)
}

/// A position as people count it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Place {
    /// The byte offset.
    pub offset: usize,
    /// The line, counted from 1.
    pub line: usize,
    /// The column in characters, counted from 1.
    pub column: usize,
}

impl fmt::Display for Place {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "line {}, column {}", self.line, self.column)
    }
}

/// The line starts of a text, for fast lookups.
#[derive(Clone, Debug)]
pub struct Lines {
    starts: Vec<u32>,
    /// Then the characters of a very long line need not be counted.
    is_ascii: bool,
}

impl Lines {
    /// Finds all line starts.
    pub fn new(text: &str) -> Lines {
        let bytes = text.as_bytes();
        let mut starts = vec![0];
        for (at, byte) in bytes.iter().enumerate() {
            if *byte == b'\n' || (*byte == b'\r' && bytes.get(at + 1) != Some(&b'\n')) {
                starts.push(offset(at + 1));
            }
        }
        Lines {
            starts,
            is_ascii: text.is_ascii(),
        }
    }

    /// The line of an offset, counted from 1.
    pub fn line(&self, at: usize) -> usize {
        self.starts.partition_point(|start| *start as usize <= at).max(1)
    }

    /// The first line break of the same text, or `\n` without one.
    pub(crate) fn first_break<'text>(&self, text: &'text str) -> &'text str {
        let Some(end) = self.starts.get(1).map(|start| *start as usize) else {
            return "\n";
        };
        let line = text.get(..end).unwrap_or_default();
        let length = if line.ends_with("\r\n") { 2 } else { 1 };
        line.get(end - length..).unwrap_or("\n")
    }

    /// The place of an offset in the same text.
    pub fn place(&self, text: &str, at: usize) -> Place {
        let at = at.min(text.len());
        let line = self.line(at);
        let mut start = self.starts.get(line - 1).map_or(0, |start| *start as usize);
        if start == 0 && text.starts_with(BYTE_ORDER_MARK) {
            // no editor shows it or counts it as a column
            start = BYTE_ORDER_MARK.len();
        }
        let before = text.as_bytes().get(start..at).unwrap_or_default();
        let characters = if self.is_ascii {
            before.len()
        } else {
            before.iter().filter(|byte| **byte & 0xC0 != 0x80).count()
        };
        Place {
            offset: at,
            line,
            column: 1 + characters,
        }
    }

    /// Continues from a known place, so that a very long line is not counted again.
    pub(crate) fn place_behind(&self, text: &str, known: Place, at: usize) -> Place {
        let between = text.get(known.offset..at);
        match between.filter(|_| known.offset > 0 && self.line(at) == known.line) {
            Some(between) => Place {
                offset: at,
                line: known.line,
                column: known.column + between.chars().count(),
            },
            None => self.place(text, at),
        }
    }
}

/// Decodes UTF-8, the only supported encoding.
pub fn decode(bytes: &[u8]) -> Result<&str> {
    if bytes.starts_with(b"\xFF\xFE") || bytes.starts_with(b"\xFE\xFF") {
        return Err(Problem::new(
            "unreadable",
            "the file is UTF-16, only UTF-8 is read",
            "save it as UTF-8",
        ));
    }
    std::str::from_utf8(bytes).map_err(|error| {
        let good = bytes
            .get(..error.valid_up_to())
            .map(String::from_utf8_lossy)
            .unwrap_or_default();
        let wrong = bytes.get(error.valid_up_to()).copied().unwrap_or_default();
        Problem::new(
            "unreadable",
            format!("the byte {wrong:#04X} is not UTF-8"),
            "save the file as UTF-8",
        )
        .at(Lines::new(&good).place(&good, good.len()))
    })
}

/// Escapes control, bidirectional and invisible characters. Use it for all output that comes from a file.
pub fn visible(text: &str) -> Cow<'_, str> {
    let before = std::iter::once(None).chain(text.chars().map(Some));
    let is_kept = |(before, character): (Option<char>, char)| {
        matches!(character, '\n' | '\t') || !is_dangerous(character) && !is_lonely_joiner(before, character)
    };
    if before.clone().zip(text.chars()).all(is_kept) {
        return Cow::Borrowed(text);
    }
    let mut shown = String::with_capacity(text.len() + 8);
    for (before, character) in before.zip(text.chars()) {
        if is_kept((before, character)) {
            shown.push(character)
        } else {
            push_escape(&mut shown, character)
        }
    }
    Cow::Owned(shown)
}

/// Like [`visible`], but also escapes line breaks.
pub fn on_one_line(text: &str) -> Cow<'_, str> {
    if !text.contains(is_dangerous) {
        return Cow::Borrowed(text);
    }
    let mut shown = String::with_capacity(text.len() + 8);
    for character in text.chars() {
        if is_dangerous(character) {
            push_escape(&mut shown, character);
        } else {
            shown.push(character);
        }
    }
    Cow::Owned(shown)
}

/// A line of a file for a message. The key and the marks stay, but no value is shown, because it could be a password:
/// `port: "80", # why` is `port: "...", # ...`. `is_known` says if a word that has no colon in the file yet can be shown as a key.
pub fn without_values(line: &str, is_known: impl Fn(&str) -> bool) -> String {
    // a whole file can be on one line
    const LONGEST: usize = 1000;
    let line = line
        .char_indices()
        .nth(LONGEST)
        .map_or(line, |(end, _)| slice(line, 0, end));
    let content = line.trim_start_matches([' ', '\t', '#', '-', '\u{2013}', '\u{2014}', '\u{2022}']);
    let (start, content) = line.split_at(line.len() - content.len());
    let key = key_of(content).filter(|key| is_known(key));
    let (key, rest) = content.split_at(key.map_or(0, str::len));
    let mark = if rest.starts_with('=') { "=" } else { "" };
    format!("{start}{key}{mark}{}", marks_of(rest.strip_prefix('=').unwrap_or(rest)))
}

/// Such as `port` in `port: 80` and `PORT=80`, with its quotes. A text that only ends with an equals sign is often a password.
fn key_of(content: &str) -> Option<&str> {
    const LONGEST: usize = 60;
    let quote = content.chars().next().filter(|first| matches!(first, '"' | '\''));
    let end = match quote {
        Some(quote) => content.get(1..)?.find(quote)? + 2,
        None => content.find(|sign: char| !sign.is_alphanumeric() && !matches!(sign, '_' | '-' | '.' | '/' | '$'))?,
    };
    let (key, rest) = content.split_at_checked(end)?;
    let is_key = match rest.trim_start().chars().next()? {
        ':' | '\u{ff1a}' | '\u{fe55}' | '\u{2236}' => true,
        '=' => rest
            .get(1..)
            .is_some_and(|value| !value.starts_with('=') && !value.trim().is_empty()),
        _ => false,
    };
    (is_key && !key.is_empty() && key.len() <= LONGEST).then_some(key)
}

/// `...` for each text between quotes, brackets and commas.
fn marks_of(value: &str) -> String {
    let mut shown = String::new();
    let mut rest = value;
    let mut is_start = true;
    while let Some(sign) = rest.chars().next() {
        if ["//", "/*"].iter().any(|mark| rest.starts_with(mark)) && (shown.is_empty() || shown.ends_with(' ')) {
            shown.push_str(slice(rest, 0, 2));
            shown.push_str(" ...");
            break;
        }
        let behind = rest.get(sign.len_utf8()..).unwrap_or_default();
        let is_before_blank = behind.is_empty() || behind.starts_with([' ', '\t', '"', '\'']);
        let is_mark = match sign {
            ' ' | '\t' | '"' | '\'' | '[' | ']' | '{' | '}' | ',' => true,
            ':' => is_before_blank || is_start,
            '#' => shown.is_empty() || shown.ends_with(' ') && is_before_blank,
            '|' | '>' | '-' | '+' => {
                is_start && behind.trim_start_matches(['+', '-']).trim().is_empty() || is_start && sign == '-'
            }
            '@' | '%' | '`' | '*' | '&' | '!' | '?' => is_start,
            _ => false,
        };
        if is_mark {
            // one sign for a text of several words
            if !(sign == ' ' && shown.ends_with("... ")) {
                shown.push(sign);
            }
        } else if shown.ends_with("... ") {
            shown.pop();
        } else if !shown.ends_with("...") {
            shown.push_str("...");
        }
        is_start = is_mark && (is_start || matches!(sign, '[' | '{' | ',' | ':'));
        rest = behind;
    }
    shown.trim_end().to_string()
}

/// How a message names a line of a file, such as `"port: ..."`.
pub(crate) fn shown_line(line: &str) -> String {
    in_words(&without_values(line, |_| true))
}

/// The name of an alias or an anchor for a message, without its mark.
pub(crate) fn shown_name(name: &str) -> &str {
    if is_like_key(name) { name } else { "..." }
}

/// How a message names an alias such as `*base`. It can be a password that lacks its quotes.
pub(crate) fn shown_alias(alias: &str) -> String {
    let is_name = alias.strip_prefix('*').is_some_and(is_like_key);
    if is_name { excerpt(alias) } else { shown_value(alias) }
}

/// How a message names a value of a file, such as `"@..."`.
pub(crate) fn shown_value(value: &str) -> String {
    in_words(&without_values(value, |_| false))
}

fn in_words(shown: &str) -> String {
    match shown {
        "..." => "this text".into(),
        _ => excerpt(shown),
    }
}

/// True for a word that can be shown as a key although no colon is behind it. A password mostly has a digit or a sign.
pub fn is_like_key(word: &str) -> bool {
    word.chars()
        .all(|sign| sign.is_alphabetic() || matches!(sign, '_' | '-'))
}

/// The first word of a line that lacks its colon, if it was probably meant as a key.
pub(crate) fn shown_key(line: &str) -> String {
    let mut words = line.split_whitespace();
    let key = words.next().unwrap_or_default();
    if is_like_key(key) && words.count() <= 1 {
        excerpt(key)
    } else {
        "this text".into()
    }
}

/// The start of a text in quotes and on one line. For a name or a word that somebody typed, see [`shown_line`] for others.
pub fn excerpt(text: &str) -> String {
    const LONGEST: usize = 30;
    let mut shown = String::from("\"");
    let mut before = None;
    for (number, character) in text.chars().enumerate() {
        if number == LONGEST {
            shown.push_str("...");
            break;
        }
        if is_dangerous(character) || is_lonely_joiner(before, character) {
            push_escape(&mut shown, character)
        } else {
            shown.push(character)
        }
        before = Some(character);
    }
    shown.push('"');
    shown
}

pub(crate) const MOST_SHOWN: usize = 8;

/// The names on one line, such as `a, b and 3 more`.
pub(crate) fn listed(names: &[String], most: usize) -> String {
    let shown = names.iter().take(most).map(|name| on_one_line(name));
    let shown = shown.collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(most) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// Characters that are invisible or change how a terminal shows the text.
pub(crate) fn is_dangerous(character: char) -> bool {
    let turns_direction =
        matches!(character, '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    let is_unseen = matches!(
        character,
        '\u{AD}'
            | '\u{34F}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180E}'
            | '\u{200B}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{2060}'..='\u{2064}'
            | '\u{206A}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E007F}'
    );
    character.is_control() || turns_direction || is_unseen
}

/// Persian, Hindi and many emoji need these two, but after a letter such as `a` they only hide.
fn is_lonely_joiner(before: Option<char>, character: char) -> bool {
    matches!(character, '\u{200C}' | '\u{200D}') && before.is_none_or(|before| before.is_ascii())
}

pub(crate) fn push_escape(shown: &mut String, character: char) {
    // writing to a String cannot fail
    let _ = match character {
        '\n' => write!(shown, "\\n"),
        '\r' => write!(shown, "\\r"),
        '\t' => write!(shown, "\\t"),
        character if character.is_ascii() => write!(shown, "\\x{:02x}", u32::from(character)),
        character if character > '\u{FFFF}' => write!(shown, "\\U{:08x}", u32::from(character)),
        character => write!(shown, "\\u{:04x}", u32::from(character)),
    };
}

/// The length of the line break at this offset, or 0.
pub fn break_length(bytes: &[u8], at: usize) -> usize {
    match bytes.get(at) {
        Some(b'\r') if bytes.get(at + 1) == Some(&b'\n') => 2,
        Some(b'\r' | b'\n') => 1,
        _ => 0,
    }
}

/// The start of the line around an offset.
pub fn line_start(text: &str, at: usize) -> usize {
    let before = text.as_bytes().get(..at).unwrap_or_default();
    before
        .iter()
        .rposition(|byte| matches!(byte, b'\n' | b'\r'))
        .map_or(0, |place| place + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_count_lines_and_characters() {
        let text = "a: ä€x\r\nb: 1\rc: 2\n\nd";
        let lines = Lines::new(text);
        let place = |wanted: &str| {
            let found = lines.place(text, text.find(wanted).unwrap());
            (found.line, found.column)
        };
        assert_eq!(
            [place("a"), place("x"), place("b"), place("2"), place("d")],
            [(1, 1), (1, 6), (2, 1), (3, 4), (5, 1)]
        );
        assert_eq!(
            lines.place(text, 1000),
            Place {
                offset: text.len(),
                line: 5,
                column: 2
            }
        );
        assert_eq!(
            Lines::new("").place("", 0),
            Place {
                offset: 0,
                line: 1,
                column: 1
            }
        );
    }

    #[test]
    fn a_byte_order_mark_is_no_column() {
        let text = "\u{FEFF}a: 1\n\u{FEFF}b";
        let place = |at| {
            let found = Lines::new(text).place(text, at);
            (found.line, found.column)
        };
        assert_eq!([0, 3, 6, 11].map(place), [(1, 1), (1, 1), (1, 4), (2, 2)]);
        let lines = Lines::new(text);
        for (known, at) in [(0, 6), (3, 6), (6, 6), (6, 11), (8, 11), (11, 3)] {
            let expected = lines.place(text, at);
            assert_eq!(lines.place_behind(text, lines.place(text, known), at), expected);
        }
    }

    #[test]
    fn only_utf8_is_read() {
        assert_eq!(decode("ä: 1\n".as_bytes()).unwrap(), "ä: 1\n");
        assert!(decode(b"\xFF\xFEa\0").unwrap_err().message.contains("UTF-16"));
        let problem = decode(b"a: 1\nb\xC3\xA4: \xE4\n").unwrap_err();
        assert_eq!(problem.to_string(), "line 2, column 5: the byte 0xE4 is not UTF-8");
    }

    #[test]
    fn a_line_is_shown_without_its_values() {
        for (line, shown) in [
            ("  port: \"80\", # why", "  port: \"...\", # ..."),
            ("- name: web 1", "- name: ..."),
            ("'a b': [x, 'y', {c: d}]", "'a b': [..., '...', {...: ...}]"),
            ("KEY=x=y", "KEY=..."),
            ("export KEY=x", "..."),
            ("c2VjcmV0==", "..."),
            ("c2VjcmV0=", "..."),
            ("https://a:b@c", "https:..."),
            ("a: @x y", "a: @..."),
            ("a: |-", "a: |-"),
            ("a: {{ x }}", "a: {{ ... }}"),
            ("\"a\": 1, // b", "\"a\": ..., // ..."),
            ("\tx y  z", "\t..."),
            ("", ""),
        ] {
            assert_eq!(without_values(line, |_| true), shown, "{line}");
        }
        assert_eq!(without_values("x: 1", |_| false), "...: ...");
        assert_eq!(
            (shown_line("x y"), shown_line("x: y")),
            ("this text".into(), "\"x: ...\"".into())
        );
        assert_eq!(
            (shown_key("port 80"), shown_key("hunter2")),
            ("\"port\"".into(), "this text".into())
        );
        assert_eq!(
            (shown_alias("*base"), shown_alias("*x1")),
            ("\"*base\"".into(), "\"*...\"".into())
        );
        assert!(without_values(&"x, ".repeat(1_000_000), |_| true).len() < 5000);
    }

    #[test]
    fn dangerous_characters_become_visible() {
        assert_eq!(
            visible("\x1b[31mred\x07\n\tä\u{202e}\u{85}"),
            "\\x1b[31mred\\x07\n\tä\\u202e\\u0085"
        );
        assert!(matches!(visible("as it is 🎉"), Cow::Borrowed(_)));
        // without escapes two different names would look the same
        assert_eq!(
            visible("a\u{200b}b c\u{ad}d e\u{2060}f \u{feff}g\u{e0041}"),
            "a\\u200bb c\\u00add e\\u2060f \\ufeffg\\U000e0041"
        );
        assert_eq!(visible("a\u{200d}b \u{200c}"), "a\\u200db \\u200c");
        assert!(matches!(
            visible("👩\u{200d}🔧 ❤\u{fe0f} می\u{200c}خواهم"),
            Cow::Borrowed(_)
        ));
        assert_eq!(excerpt("a\r\nb\x1b"), "\"a\\r\\nb\\x1b\"");
        assert_eq!(excerpt("a\u{200d}b\u{200b}"), "\"a\\u200db\\u200b\"");
        assert_eq!(excerpt(&"ä".repeat(31)), format!("\"{}...\"", "ä".repeat(30)));
    }

    #[test]
    fn line_starts_follow_every_kind_of_break() {
        let text = "a\r\nb\rc\nd";
        assert_eq!(
            [0, 1, 3, 4, 5, 8, 9].map(|at| line_start(text, at)),
            [0, 0, 3, 3, 5, 7, 0]
        );
        assert_eq!(
            [0, 1, 2, 4, 9].map(|at| break_length(text.as_bytes(), at)),
            [0, 2, 1, 1, 0]
        );
    }
}
