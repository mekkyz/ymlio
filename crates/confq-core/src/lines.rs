//! Helpers for lines.

use crate::text::{BYTE_ORDER_MARK, break_length, line_start};

/// Empty if the range is invalid.
pub(crate) fn slice(text: &str, start: usize, end: usize) -> &str {
    text.get(start..end).unwrap_or_default()
}

pub(crate) fn skip_blanks(text: &str, at: usize) -> usize {
    let rest = text.as_bytes().get(at..).unwrap_or_default();
    at + rest.iter().take_while(|byte| matches!(byte, b' ' | b'\t')).count()
}

pub(crate) fn blanks_before(text: &str, at: usize) -> usize {
    slice(text, 0, at).trim_end_matches([' ', '\t']).len()
}

pub(crate) fn count_spaces(text: &str, at: usize) -> usize {
    let rest = text.as_bytes().get(at..).unwrap_or_default();
    rest.iter().take_while(|byte| **byte == b' ').count()
}

/// The position before the line break.
pub(crate) fn line_end(text: &str, at: usize) -> usize {
    let rest = text.as_bytes().get(at..).unwrap_or_default();
    at + rest.iter().take_while(|byte| !matches!(byte, b'\n' | b'\r')).count()
}

/// The end of the text after the last line.
pub(crate) fn next_line(text: &str, at: usize) -> usize {
    let end = line_end(text, at);
    end + break_length(text.as_bytes(), end)
}

pub(crate) fn is_line_start(text: &str, at: usize) -> bool {
    let bytes = text.as_bytes();
    match at.checked_sub(1).map(|before| bytes.get(before)) {
        None | Some(Some(b'\n')) => true,
        Some(Some(b'\r')) => bytes.get(at) != Some(&b'\n'),
        Some(_) => false,
    }
}

/// Looks only at the rest of the line.
pub(crate) fn is_blank_line(text: &str, at: usize) -> bool {
    let end = skip_blanks(text, at);
    end >= text.len() || break_length(text.as_bytes(), end) > 0
}

pub(crate) fn is_first_on_line(text: &str, at: usize) -> bool {
    let start = blanks_before(text, at);
    is_line_start(text, start) || start == text_start(text)
}

/// Skips a byte order mark.
pub(crate) fn line_start_of_text(text: &str, at: usize) -> usize {
    let start = line_start(text, at);
    if start == 0 && text.starts_with(BYTE_ORDER_MARK) {
        BYTE_ORDER_MARK.len().min(at)
    } else {
        start
    }
}

/// Skips a byte order mark.
pub(crate) fn text_start(text: &str) -> usize {
    if text.starts_with(BYTE_ORDER_MARK) {
        BYTE_ORDER_MARK.len()
    } else {
        0
    }
}

/// Includes the line breaks.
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

/// Between two words, so the first and the last line do not count.
pub(crate) fn blank_lines_between(gap: &str) -> usize {
    let below = lines(gap).skip(1);
    below
        .filter(|line| line.ends_with(['\n', '\r']) && is_blank_line(line, 0))
        .count()
}

/// `\n` if there is none.
pub(crate) fn first_break(text: &str) -> &str {
    let end = line_end(text, 0);
    match break_length(text.as_bytes(), end) {
        0 => "\n",
        length => slice(text, end, end + length),
    }
}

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

/// A document marker at the start of the line.
pub(crate) fn is_mark(line: &str) -> bool {
    let rest = line.strip_prefix("---").or_else(|| line.strip_prefix("..."));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t', '\n', '\r']))
}

/// Keeps one space if the line would otherwise become a marker.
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

/// `moves_first` is false if the text does not start at the start of a line.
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

/// Takes the margin of the last line away from every line, also if it is written with tabs.
pub(crate) fn without_margin(text: &str) -> String {
    let end = text.trim_end().len();
    let last = slice(text, line_start_of_text(text, end), end);
    let margin = slice(last, 0, skip_blanks(last, 0));
    lines(text)
        .map(|line| line.strip_prefix(margin).unwrap_or(line))
        .collect()
}

/// Writes the margin in front of every line but the first.
pub(crate) fn with_margin(text: &str, margin: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for (number, line) in lines(text).enumerate() {
        if number > 0 && !without_break(line).is_empty() {
            result.push_str(margin);
        }
        result.push_str(line);
    }
    result
}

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
