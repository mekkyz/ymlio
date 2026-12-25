//! The files of git, such as `.gitconfig` and `.gitmodules`, read as `config.c` of git does it.

use super::{Entry, Reading, Section};
use crate::lines::{line_end, next_line, skip_blanks, slice};
use crate::problem::Result;
use crate::text::Span;
use std::ops::Range;

const NO_LINE: &str = "git cannot read this line";

/// `remote` and `origin` in `remote "origin"`, each with its place there. A part behind a dot has no upper case for git.
pub(super) fn names(section: &str) -> Vec<(Range<usize>, String)> {
    let length = section.find([' ', '\t', '.']).unwrap_or(section.len());
    let mut names = vec![(0..length, slice(section, 0, length).to_string())];
    let start = skip_blanks(section, length);
    let part = slice(section, start, section.len());
    if part.starts_with('"') {
        names.push((start..section.len(), name_in_quotes(part)));
    } else if let Some(part) = part.strip_prefix('.') {
        names.push((start + 1..section.len(), part.to_ascii_lowercase()));
    }
    names
}

/// The name in a header, where a `\` only stands before the character that is meant.
pub(super) fn name_in_quotes(raw: &str) -> String {
    let mut name = String::new();
    let mut letters = slice(raw, 1, raw.len().saturating_sub(1)).chars();
    while let Some(letter) = letters.next() {
        name.extend(if letter == '\\' { letters.next() } else { Some(letter) });
    }
    name
}

pub(super) fn with_quotes(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
}

pub(super) fn is_key(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_alphabetic()) && is_word(name)
}

/// The first name in a header.
pub(super) fn is_word(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// The value without quotes and escapes, and with all of its lines in one.
pub(super) fn value(raw: &str) -> String {
    let mut value = String::new();
    let mut is_quoted = false;
    let mut letters = raw.chars();
    // blanks count if something follows
    let mut blanks = String::new();
    while let Some(letter) = letters.next() {
        if !is_quoted && is_blank(letter) {
            if !value.is_empty() {
                blanks.push(letter);
            }
            continue;
        }
        value.push_str(&blanks);
        blanks.clear();
        match letter {
            '"' => is_quoted = !is_quoted,
            '\\' => match letters.next() {
                Some('n') => value.push('\n'),
                Some('t') => value.push('\t'),
                Some('b') => value.push('\u{8}'),
                // goes on in the next line
                Some('\r') => drop(letters.next()),
                Some('\n') | None => {}
                Some(other) => value.push(other),
            },
            other => value.push(other),
        }
    }
    value
}

/// As `git config` writes a value. `None` if there is no way to write it.
pub(super) fn written(value: &str, is_quoted: bool) -> Option<String> {
    if value
        .chars()
        .any(|letter| letter.is_control() && !matches!(letter, '\n' | '\t'))
    {
        return None;
    }
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    let escaped = escaped.replace('\n', "\\n").replace('\t', "\\t");
    let needs_quotes = value.starts_with(' ') || value.ends_with(' ') || value.contains([';', '#']);
    Some(if needs_quotes || is_quoted {
        format!("\"{escaped}\"")
    } else {
        escaped
    })
}

/// True for `"a b"`, but not for `a" b "c` or `"a" "b"`.
pub(super) fn is_quoted(raw: &str) -> bool {
    let mut letters = raw.char_indices();
    if letters.next().is_none_or(|(_, first)| first != '"') {
        return false;
    }
    while let Some((at, letter)) = letters.next() {
        match letter {
            '\\' => drop(letters.next()),
            '"' => return at + 1 == raw.len(),
            _ => {}
        }
    }
    false
}

fn is_blank(letter: char) -> bool {
    matches!(letter, ' ' | '\t' | '\r')
}

impl<'text> Reading<'text> {
    /// Returns the start of the next line that is not read yet.
    pub(super) fn git_line(&mut self, start: usize) -> Result<usize> {
        let (end, next) = (line_end(self.text, start), next_line(self.text, start));
        let from = skip_blanks(self.text, start);
        let content = slice(self.text, from, end);
        if content.trim_end().is_empty() || content.starts_with(['#', ';']) {
            return Ok(next);
        }
        let Some(header) = content.strip_prefix('[') else {
            return self.git_entry(start, from);
        };
        let Some(length) = end_of_name(header) else {
            return self.broken(from, "git cannot read the name of this section");
        };
        let behind = from + 1 + length + 1;
        let after = skip_blanks(self.text, behind);
        let rest = slice(self.text, after, end).trim_end();
        let has_key = !rest.is_empty() && !rest.starts_with(['#', ';']);
        self.sections.push(Section {
            name: slice(header, 0, length),
            name_span: Span::new(from + 1, from + 1 + length),
            start,
            end: if has_key { behind } else { next },
        });
        // [core] bare = true
        if has_key {
            self.git_entry(behind, after)
        } else {
            Ok(next)
        }
    }

    fn git_entry(&mut self, start: usize, from: usize) -> Result<usize> {
        let end = line_end(self.text, from);
        let content = slice(self.text, from, end);
        let length = content.find(|letter: char| !letter.is_ascii_alphanumeric() && letter != '-');
        let key = slice(content, 0, length.unwrap_or(content.len()));
        if !is_key(key) {
            return self.broken(from, NO_LINE);
        }
        if self.sections.is_empty() {
            return self.broken(from, "git needs a section above this line");
        }
        let key_span = Span::new(from, from + key.len());
        let sign = skip_blanks(self.text, from + key.len());
        let rest = slice(self.text, sign, end).trim_end();
        if rest.is_empty() {
            let span = Span::new(start, next_line(self.text, from));
            self.push(key_span, None, None, span, None);
            return Ok(span.end as usize);
        }
        if !rest.starts_with('=') {
            return self.broken(from, NO_LINE);
        }
        let from = skip_blanks(self.text, sign + 1);
        let Some((length, behind, is_open)) = end_of_value(slice(self.text, from, self.text.len())) else {
            return self.broken(from, NO_LINE);
        };
        let value = Span::new(from, from + length);
        let doubt = is_open.then_some("it goes on behind a \\, and nothing follows");
        self.push(key_span, Some(value), None, Span::new(start, from + behind), doubt);
        Ok(from + behind)
    }
}

/// The length of `remote "origin"` in `remote "origin"]`.
fn end_of_name(header: &str) -> Option<usize> {
    let length = header.find(|letter: char| !letter.is_ascii_alphanumeric() && !matches!(letter, '-' | '.'))?;
    let first = slice(header, 0, length);
    let is_right = |name: &str| first.split('.').count() <= 2 && !name.starts_with('.') && !name.ends_with('.');
    if first.is_empty() || !is_right(first) {
        return None;
    }
    let part = skip_blanks(header, length);
    let rest = slice(header, part, header.len());
    if rest.starts_with(']') && part == length {
        return Some(length);
    }
    let mut letters = rest.char_indices();
    if part == length || first.contains('.') || letters.next()?.1 != '"' {
        return None;
    }
    while let Some((at, letter)) = letters.next() {
        match letter {
            '\\' => drop(letters.next()?),
            '"' => {
                return slice(rest, at + 1, rest.len())
                    .starts_with(']')
                    .then_some(part + at + 1);
            }
            _ => {}
        }
    }
    None
}

/// The length of a value without the blanks and the comment behind it, and of all its lines. The third one is true if it
/// goes on behind a `\`, but nothing follows. `None` if git refuses it.
fn end_of_value(text: &str) -> Option<(usize, usize, bool)> {
    let (mut is_quoted, mut has_comment, mut is_open, mut end) = (false, false, false, 0);
    let mut letters = text.char_indices();
    while let Some((at, letter)) = letters.next() {
        match letter {
            '\n' => return (!is_quoted).then_some((end, at + 1, is_open)),
            _ if has_comment => {}
            ';' | '#' if !is_quoted => has_comment = true,
            '\\' => {
                let rest = slice(text, at + 1, text.len());
                end = at + 1;
                if rest.starts_with('\n') || rest.starts_with("\r\n") {
                    // the next line belongs to it too
                    letters.by_ref().find(|(_, letter)| *letter == '\n');
                    is_open = true;
                } else {
                    let (at, escaped) = letters.next()?;
                    if !matches!(escaped, 'n' | 't' | 'b' | '\\' | '"') {
                        return None;
                    }
                    end = at + 1;
                    is_open = false;
                }
            }
            _ => {
                is_quoted ^= letter == '"';
                if is_quoted || !is_blank(letter) {
                    end = at + letter.len_utf8();
                    is_open = false;
                }
            }
        }
    }
    (!is_quoted).then_some((end, text.len(), is_open))
}

impl Entry<'_> {
    /// True for the key in `[core] bare = true`.
    pub(super) fn is_beside_header(&self, text: &str) -> bool {
        let before = slice(text, 0, self.span.start as usize);
        before.ends_with(']')
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Settings, parse_settings};

    /// What git 2.43 reads.
    #[test]
    fn a_value_is_read_as_git_does_it() {
        for (raw, expected) in [
            ("c  d", "c  d"),
            ("\"c ; d\"", "c ; d"),
            ("c\" d \"e", "c d e"),
            ("c\\\n  d", "c  d"),
            ("c \\\r\nd", "c d"),
            ("\"c\\\nd\"", "cd"),
            ("\\\"c\\\"", "\"c\""),
            ("c\\n\\t\\\\d", "c\n\t\\d"),
            ("'c d'", "'c d'"),
            ("\"\"  c", "c"),
            ("c \\\n", "c "),
        ] {
            assert_eq!(value(raw), expected, "{raw:?}");
        }
        for (value, expected) in [
            ("a b", Some("a b")),
            (" a", Some("\" a\"")),
            ("a;b", Some("\"a;b\"")),
            ("\"a\\\n\t", Some("\\\"a\\\\\\n\\t")),
            ("a\rb", None),
        ] {
            assert_eq!(written(value, false).as_deref(), expected, "{value:?}");
        }
        for (raw, expected) in [
            ("\"a b\"", true),
            ("\"a\\\"\"", true),
            ("\"a\" \"b\"", false),
            ("a", false),
            ("\"", false),
        ] {
            assert_eq!(is_quoted(raw), expected, "{raw}");
        }
    }

    #[test]
    fn a_header_has_one_or_two_names() {
        let read = |text: &str| {
            let tree = parse_settings(text, Settings::of_name(".gitconfig").unwrap()).valid();
            tree.map(|tree| tree.first_root().map(|root| tree.entries(root).count()))
        };
        for (header, expected) in [
            ("core", vec!["core"]),
            ("remote \"Origin\"", vec!["remote", "Origin"]),
            ("a  \"x]y\\\"z\\\\\"", vec!["a", "x]y\"z\\"]),
            ("a.B", vec!["a", "b"]),
            ("a \"\"", vec!["a", ""]),
        ] {
            let names: Vec<String> = names(header).into_iter().map(|(_, name)| name).collect();
            assert_eq!(names, expected);
            assert_eq!(read(&format!("[{header}] x = 1\n")).unwrap(), Some(1), "{header}");
        }
        for text in [
            "[ a ]\n",
            "[a\"b\"]\n",
            "[a \"b\" ]\n",
            "[a \"b\nc\"]\n",
            "[]\n",
            "[a_b]\n",
            "[a\n",
            "x = 1\n",
            "[a]\n1b = 1\n",
            "[a]\nb: 1\n",
            "[a]\nb c\n",
            "[a]\nb = c\\d\n",
            "[a]\nb = \"c\n",
            "[a]\n= 1\n",
        ] {
            assert!(read(text).is_err(), "{text:?}");
        }
    }
}
