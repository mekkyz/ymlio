//! Small questions about the lines of a text.

use crate::text::{BYTE_ORDER_MARK, break_length, line_start};

/// A piece of a text, empty if it is not inside.
pub(crate) fn slice(text: &str, start: usize, end: usize) -> &str {
    text.get(start..end).unwrap_or_default()
}

pub(crate) fn skip_blanks(text: &str, at: usize) -> usize {
    let rest = text.as_bytes().get(at..).unwrap_or_default();
    at + rest.iter().take_while(|byte| matches!(byte, b' ' | b'\t')).count()
}

/// The place after the blanks before here.
pub(crate) fn blanks_before(text: &str, at: usize) -> usize {
    slice(text, 0, at).trim_end_matches([' ', '\t']).len()
}

pub(crate) fn count_spaces(text: &str, at: usize) -> usize {
    let rest = text.as_bytes().get(at..).unwrap_or_default();
    rest.iter().take_while(|byte| **byte == b' ').count()
}

/// The end of the line around a place, before its line break.
pub(crate) fn line_end(text: &str, at: usize) -> usize {
    let rest = text.as_bytes().get(at..).unwrap_or_default();
    at + rest.iter().take_while(|byte| !matches!(byte, b'\n' | b'\r')).count()
}

/// The start of the next line, or the end of the text.
pub(crate) fn next_line(text: &str, at: usize) -> usize {
    let end = line_end(text, at);
    end + break_length(text.as_bytes(), end)
}

/// True at the start of the text and after each line break.
pub(crate) fn is_line_start(text: &str, at: usize) -> bool {
    let bytes = text.as_bytes();
    match at.checked_sub(1).map(|before| bytes.get(before)) {
        None | Some(Some(b'\n')) => true,
        Some(Some(b'\r')) => bytes.get(at) != Some(&b'\n'),
        Some(_) => false,
    }
}

/// True if nothing but blanks is on the rest of the line.
pub(crate) fn is_blank_line(text: &str, at: usize) -> bool {
    let end = skip_blanks(text, at);
    end >= text.len() || break_length(text.as_bytes(), end) > 0
}

/// True if nothing but blanks is before a place on its line.
pub(crate) fn is_first_on_line(text: &str, at: usize) -> bool {
    let start = blanks_before(text, at);
    is_line_start(text, start) || start == text_start(text)
}

/// The start of the line around a place, behind a byte order mark.
pub(crate) fn line_start_of_text(text: &str, at: usize) -> usize {
    let start = line_start(text, at);
    if start == 0 && text.starts_with(BYTE_ORDER_MARK) {
        BYTE_ORDER_MARK.len().min(at)
    } else {
        start
    }
}

/// The start of a text behind its byte order mark.
pub(crate) fn text_start(text: &str) -> usize {
    if text.starts_with(BYTE_ORDER_MARK) {
        BYTE_ORDER_MARK.len()
    } else {
        0
    }
}

/// All lines with their line breaks.
pub(crate) fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let next = next_line(text, at);
        let line = (next > at).then(|| slice(text, at, next));
        at = next;
        line
    })
}

pub(crate) fn without_break(line: &str) -> &str {
    line.trim_end_matches(['\n', '\r'])
}

pub(crate) fn count_breaks(text: &str) -> usize {
    lines(text).filter(|line| line.ends_with(['\n', '\r'])).count()
}

/// The first line break of a text, `\n` if it has none.
pub(crate) fn first_break(text: &str) -> &str {
    let end = line_end(text, 0);
    match break_length(text.as_bytes(), end) {
        0 => "\n",
        length => slice(text, end, end + length),
    }
}

/// The line break of some texts, `None` if they have none or more than one kind.
pub(crate) fn break_kind<'text>(texts: impl Iterator<Item = &'text str>) -> Option<&'static str> {
    let mut found = None;
    for line in texts.flat_map(lines) {
        let kind = match line.get(without_break(line).len()..) {
            Some("\n") => "\n",
            Some("\r\n") => "\r\n",
            Some("\r") => "\r",
            _ => continue,
        };
        if *found.get_or_insert(kind) != kind {
            return None;
        }
    }
    found
}

/// The text with another kind of line breaks.
pub(crate) fn with_breaks(text: &str, newline: &str) -> String {
    let mut result = String::with_capacity(text.len() + 16);
    for line in lines(text) {
        let content = without_break(line);
        result.push_str(content);
        if content.len() < line.len() {
            result.push_str(newline);
        }
    }
    result
}

/// `---` or `...` at the start of a line, which would start or end a document.
pub(crate) fn is_mark(line: &str) -> bool {
    let rest = line.strip_prefix("---").or_else(|| line.strip_prefix("..."));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t', '\n', '\r']))
}

/// How many spaces are taken away if a line moves to the left. One stays if the line would mean something else.
pub(crate) fn removable(line: &str, columns: usize, is_after_return: bool) -> usize {
    let spaces = count_spaces(line, 0).min(columns);
    let rest = line.get(spaces..).unwrap_or_default();
    let changes_meaning = is_mark(rest) || is_after_return && rest.starts_with('\n');
    if changes_meaning {
        spaces.saturating_sub(1)
    } else {
        spaces
    }
}

/// Moves all lines to the left, the first one only if it starts at the start of a line.
pub(crate) fn move_left(text: &str, columns: usize, moves_first: bool) -> String {
    let mut result = String::with_capacity(text.len());
    for (number, line) in lines(text).enumerate() {
        let removed = if number > 0 || moves_first {
            removable(line, columns, result.ends_with('\r'))
        } else {
            0
        };
        result.push_str(line.get(removed..).unwrap_or_default());
    }
    result
}

/// Moves all lines to the right. Lines without any character stay empty.
pub(crate) fn move_right(text: &str, columns: usize, moves_first: bool) -> String {
    let mut result = String::with_capacity(text.len() + columns);
    for (number, line) in lines(text).enumerate() {
        if (number > 0 || moves_first) && !without_break(line).is_empty() {
            result.extend(std::iter::repeat_n(' ', columns));
        }
        result.push_str(line);
    }
    result
}

/// Moves all lines from one column to another one.
pub(crate) fn move_lines(text: &str, from: usize, to: usize, moves_first: bool) -> String {
    if to >= from {
        move_right(text, to - from, moves_first)
    } else {
        move_left(text, from - to, moves_first)
    }
}

pub(crate) fn spaces(count: usize) -> String {
    " ".repeat(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_follow_every_kind_of_break() {
        let text = "a\r\n\rb \n\t c";
        assert_eq!(lines(text).collect::<Vec<_>>(), ["a\r\n", "\r", "b \n", "\t c"]);
        assert_eq!(count_breaks(text), 3);
        assert_eq!(
            (line_end(text, 0), next_line(text, 0), next_line(text, 7)),
            (1, 3, text.len())
        );
        let starts: Vec<_> = (0..=text.len()).filter(|at| is_line_start(text, *at)).collect();
        assert_eq!(starts, [0, 3, 4, 7]);
        assert!(is_first_on_line(text, 9) && !is_first_on_line(text, 5) && is_blank_line(text, 5));
        assert_eq!(
            (first_break(text), first_break("a"), first_break("a\rb")),
            ("\r\n", "\n", "\r")
        );
        assert_eq!(with_breaks(text, "\n"), "a\n\nb \n\t c");
        let kinds = ["a\nb", "a\r\nb\r\n", "a", "a\nb\r\n"].map(|text| break_kind([text].into_iter()));
        assert_eq!(kinds, [Some("\n"), Some("\r\n"), None, None]);
        assert_eq!(lines("").count(), 0);
        assert_eq!(line_start_of_text("\u{FEFF}a: 1", 4), 3);
        assert_eq!(
            (text_start("\u{FEFF}a"), text_start("|\n  x"), text_start("")),
            (3, 0, 0)
        );
    }

    #[test]
    fn lines_move_without_a_new_meaning() {
        assert_eq!(move_left("a\n    b\n  c\n", 3, false), "a\n b\nc\n");
        assert_eq!(
            move_left("  a\n  --- x\n  ---x\n  ...", 2, true),
            "a\n --- x\n---x\n ..."
        );
        assert_eq!(
            move_left("a\r  \n", 2, false),
            "a\r \n",
            "the two breaks must not become one"
        );
        assert_eq!(move_right("a\n\n  \nb\r\n", 2, true), "  a\n\n    \n  b\r\n");
        assert_eq!(move_lines("a\nb", 1, 3, false), "a\n  b");
        assert_eq!(move_lines(" a\n b", 1, 0, true), "a\nb");
    }
}
