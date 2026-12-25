//! The value and the tag of a node, computed from its source.

use crate::reader::{Reading, has_old_break, read};
use crate::settings;
use crate::text::break_length;
use crate::toml;
use crate::tree::{Kind, NodeId, Style, TagPrefix, Tree};
use std::borrow::Cow;

const BLANKS: [char; 2] = [' ', '\t'];

impl Tree<'_> {
    /// A scalar after folding and escapes, or the name of an alias. Empty for a collection.
    pub fn value(&self, id: NodeId) -> Cow<'_, str> {
        let node = self.node(id);
        let raw = self.raw(node.span);
        if let Some(dialect) = self.dialect() {
            return toml::value(dialect, node, raw);
        }
        if self.is_settings() {
            return settings::value(self.settings(), node.style, raw);
        }
        match node.style {
            _ if node.kind == Kind::Alias => Cow::Borrowed(self.alias(id)),
            Style::Plain => fold(raw),
            Style::Single => match fold(between_quotes(raw)) {
                folded if folded.contains("''") => Cow::Owned(folded.replace("''", "'")),
                folded => folded,
            },
            Style::Double => read_double(between_quotes(raw)),
            Style::Literal | Style::Folded => {
                let marks = || {
                    raw.chars()
                        .skip(1)
                        .take_while(|mark| matches!(mark, '+' | '-' | '1'..='9'))
                };
                let ending = match marks().find(|mark| !mark.is_ascii_digit()) {
                    Some('+') => Ending::Keep,
                    Some(_) => Ending::Strip,
                    None => Ending::One,
                };
                let body = self
                    .text()
                    .get(node.text_start as usize..node.span.end as usize)
                    .unwrap_or_default();
                Cow::Owned(read_block(
                    body,
                    node.indent as usize,
                    node.style == Style::Folded,
                    ending,
                ))
            }
            Style::Block | Style::Flow | Style::Empty => Cow::Borrowed(""),
        }
    }

    /// The written tag with its `%TAG` prefix resolved.
    pub fn explicit_tag(&self, id: NodeId) -> Option<String> {
        let node = self.node(id);
        let document = self.documents().get(node.document as usize);
        let prefixes = document
            .map(|document| document.tag_prefixes.as_slice())
            .unwrap_or_default();
        node.tag
            .map(|span| expand_tag(self.raw(span), prefixes).unwrap_or_default())
    }

    /// The tag according to YAML 1.2, empty for an alias.
    pub fn tag(&self, id: NodeId) -> Cow<'static, str> {
        let node = self.node(id);
        if let Some(tag) = self.explicit_tag(id).filter(|tag| tag != "!") {
            return Cow::Owned(tag);
        }
        if let Some(tag) = self.type_in_hcl(id) {
            return Cow::Borrowed(tag);
        }
        Cow::Borrowed(match node.kind {
            Kind::Map => "tag:yaml.org,2002:map",
            Kind::List => "tag:yaml.org,2002:seq",
            Kind::Alias => "",
            Kind::Scalar => self.reading(id).yaml12.tag(),
        })
    }

    /// The tag in short, such as `str`, `map` or `!Ref`. A `{{ name }}` without quotes counts as a text.
    pub fn type_name(&self, id: NodeId) -> String {
        if self.bare_action(id).is_some() {
            return "str".into();
        }
        if let Some(meaning) = self.meaning_in_toml(id) {
            let tag = meaning.tag();
            return tag.strip_prefix("tag:yaml.org,2002:").unwrap_or(tag).into();
        }
        let tag = self.tag(id);
        tag.strip_prefix("tag:yaml.org,2002:").unwrap_or(&tag).to_string()
    }

    /// Compares with a tag of YAML itself, such as `str`. The tag `!my:str` is not one.
    pub fn is_tagged(&self, id: NodeId, name: &str) -> bool {
        self.tag(id).strip_prefix("tag:yaml.org,2002:") == Some(name)
    }

    /// True for a tag such as `!include`. Only the program that reads the file knows what it makes of the value.
    pub(crate) fn has_own_tag(&self, id: NodeId) -> bool {
        let tag = self.explicit_tag(id);
        tag.is_some_and(|tag| tag != "!" && !tag.starts_with("tag:yaml.org,2002:"))
    }

    /// How programs read a scalar. Quoted and tagged scalars are text unless they contain an old line break.
    pub fn reading(&self, id: NodeId) -> Reading {
        let node = self.node(id);
        if self.dialect().is_some() || self.is_settings() && node.style != Style::Empty {
            // the words of YAML such as << and ~ mean nothing there
            Reading::TEXT
        } else if node.is_plain() {
            read(&self.value(id))
        } else if node.kind == Kind::Scalar && has_old_break(self.raw(node.span)) {
            Reading::OLD_BREAK
        } else {
            Reading::TEXT
        }
    }
}

fn between_quotes(raw: &str) -> &str {
    raw.get(1..raw.len().saturating_sub(1)).unwrap_or_default()
}

/// `None` if the prefix is unknown.
pub(crate) fn expand_tag(raw: &str, prefixes: &[TagPrefix]) -> Option<String> {
    if let Some(rest) = raw.strip_prefix("!<") {
        return Some(unescape_percent(rest.strip_suffix('>').unwrap_or(rest)));
    }
    let (handle, suffix) = raw.split_at_checked(handle_length(raw))?;
    if suffix.is_empty() {
        return (handle == "!").then(|| "!".to_string());
    }
    let prefix = match prefixes.iter().rev().find(|prefix| prefix.handle == handle) {
        Some(found) => found.prefix.as_str(),
        None if handle == "!" => "!",
        None if handle == "!!" => "tag:yaml.org,2002:",
        None => return None,
    };
    Some(unescape_percent(&format!("{prefix}{suffix}")))
}

/// The length of `!`, `!!` or `!name!`.
pub(crate) fn handle_length(raw: &str) -> usize {
    raw.get(1..)
        .and_then(|rest| rest.find('!'))
        .map_or(1, |place| place + 2)
}

fn unescape_percent(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let escaped = after
            .split_at_checked(2)
            .filter(|_| *first == b'%')
            .and_then(|(digits, after)| {
                let digits = std::str::from_utf8(digits).ok()?;
                Some((u8::from_str_radix(digits, 16).ok()?, after))
            });
        let (byte, after) = escaped.unwrap_or((*first, after));
        bytes.push(byte);
        rest = after;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn fold(raw: &str) -> Cow<'_, str> {
    if !raw.contains(['\n', '\r']) {
        return Cow::Borrowed(raw);
    }
    let mut folded = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some((line, after)) = rest.find(['\n', '\r']).and_then(|end| rest.split_at_checked(end)) {
        folded.push_str(line.trim_end_matches(BLANKS));
        let (breaks, next) = skip_breaks(after.as_bytes(), 0);
        push_breaks(&mut folded, breaks);
        rest = after.get(next..).unwrap_or_default();
    }
    folded.push_str(rest);
    Cow::Owned(folded)
}

/// One line break becomes a space, every further one is kept.
fn push_breaks(text: &mut String, breaks: usize) {
    if breaks == 1 {
        text.push(' ')
    } else {
        push_lines(text, breaks.saturating_sub(1))
    }
}

fn push_lines(text: &mut String, count: usize) {
    text.extend(std::iter::repeat_n('\n', count));
}

fn read_double(raw: &str) -> Cow<'_, str> {
    if !raw.contains(['\\', '\n', '\r']) {
        return Cow::Borrowed(raw);
    }
    let bytes = raw.as_bytes();
    let mut text = String::with_capacity(raw.len());
    let (mut at, mut copied) = (0, 0);
    let copy = |text: &mut String, from: usize, to: usize| text.push_str(raw.get(from..to).unwrap_or_default());
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'\\' => {
                let is_line_end = break_length(bytes, at + 1) > 0;
                let character = escape(raw, at);
                if !is_line_end && character.is_none() {
                    // only a template action can contain this, and its text stays as it is
                    at += 1;
                    continue;
                }
                copy(&mut text, copied, at);
                if let Some((character, next)) = character {
                    text.push(character);
                    at = next;
                } else {
                    let (breaks, next) = skip_breaks(bytes, at + 1);
                    push_lines(&mut text, breaks.saturating_sub(1));
                    at = next;
                }
                copied = at;
            }
            b' ' | b'\t' => {
                let end = skip_blanks(bytes, at);
                if break_length(bytes, end) > 0 {
                    copy(&mut text, copied, at);
                    copied = end;
                }
                at = end;
            }
            b'\n' | b'\r' => {
                copy(&mut text, copied, at);
                let (breaks, next) = skip_breaks(bytes, at);
                push_breaks(&mut text, breaks);
                at = next;
                copied = at;
            }
            _ => at += 1,
        }
    }
    copy(&mut text, copied, bytes.len());
    Cow::Owned(text)
}

fn skip_blanks(bytes: &[u8], mut at: usize) -> usize {
    while matches!(bytes.get(at), Some(b' ' | b'\t')) {
        at += 1;
    }
    at
}

/// Counts line breaks and skips the blanks after each.
fn skip_breaks(bytes: &[u8], mut at: usize) -> (usize, usize) {
    let mut breaks = 0;
    loop {
        let length = break_length(bytes, at);
        if length == 0 {
            return (breaks, at);
        }
        breaks += 1;
        at = skip_blanks(bytes, at + length);
    }
}

/// Decodes the escape at a backslash and returns the offset after it.
pub(crate) fn escape(text: &str, at: usize) -> Option<(char, usize)> {
    let bytes = text.as_bytes();
    let character = match *bytes.get(at + 1)? {
        b'0' => '\0',
        b'a' => '\x07',
        b'b' => '\x08',
        b't' | b'\t' => '\t',
        b'n' => '\n',
        b'v' => '\x0B',
        b'f' => '\x0C',
        b'r' => '\r',
        b'e' => '\x1B',
        b' ' => ' ',
        b'"' => '"',
        b'/' => '/',
        b'\\' => '\\',
        b'N' => '\u{85}',
        b'_' => '\u{A0}',
        b'L' => '\u{2028}',
        b'P' => '\u{2029}',
        b'x' => return escape_number(text, at, 2),
        b'u' => return escape_number(text, at, 4),
        b'U' => return escape_number(text, at, 8),
        _ => return None,
    };
    Some((character, at + 2))
}

fn escape_number(text: &str, at: usize, digits: usize) -> Option<(char, usize)> {
    let read = |from: usize, count: usize| {
        let digits = text.get(from..from + count)?;
        digits
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
            .then(|| u32::from_str_radix(digits, 16).ok())?
    };
    let end = at + 2 + digits;
    let code = read(at + 2, digits)?;
    // JSON writes some characters as two escapes
    if (0xD800..0xDC00).contains(&code) && text.get(end..).is_some_and(|rest| rest.starts_with("\\u")) {
        let low = read(end + 2, 4)?;
        if (0xDC00..0xE000).contains(&low) {
            return Some((
                char::from_u32(0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00))?,
                end + 6,
            ));
        }
    }
    Some((char::from_u32(code)?, end))
}

/// What happens to line breaks at the end of block text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ending {
    One,
    Keep,
    Strip,
}

fn read_block(body: &str, indent: usize, is_folded: bool, ending: Ending) -> String {
    let bytes = body.as_bytes();
    let mut text = String::with_capacity(body.len());
    let (mut at, mut blank_lines) = (0, 0);
    let (mut has_text, mut was_deeper, mut is_ended) = (false, false, false);
    while at < bytes.len() {
        let rest = bytes.get(at..).unwrap_or_default();
        let start = at + rest.iter().take(indent).take_while(|byte| **byte == b' ').count();
        let line = body.get(start..).unwrap_or_default();
        let line = line
            .get(..line.find(['\n', '\r']).unwrap_or(line.len()))
            .unwrap_or_default();
        let end = start + line.len();
        let length = break_length(bytes, end);
        if line.is_empty() {
            // blanks at the end of the file are not a line of their own, unless there is no other
            blank_lines += usize::from(length > 0 || !has_text && blank_lines == 0);
        } else {
            let is_deeper = line.starts_with(BLANKS);
            if !has_text {
                push_lines(&mut text, blank_lines);
            } else if is_folded && !was_deeper && !is_deeper {
                push_breaks(&mut text, blank_lines + 1);
            } else {
                push_lines(&mut text, blank_lines + 1);
            }
            text.push_str(line);
            (has_text, was_deeper, blank_lines) = (true, is_deeper, 0);
            // the test suite counts a last line of blanks as a whole line
            is_ended = length > 0 || line.trim_start_matches(BLANKS).is_empty();
        }
        at = end + length;
    }
    match ending {
        Ending::Keep => push_lines(&mut text, blank_lines + usize::from(is_ended)),
        Ending::One if has_text && is_ended => text.push('\n'),
        Ending::One | Ending::Strip => {}
    }
    text
}

#[cfg(test)]
mod tests {
    use crate::parse;

    fn value(text: &str) -> String {
        let tree = parse(text)
            .valid()
            .unwrap_or_else(|problem| panic!("{text:?}: {problem}"));
        let root = tree.documents()[0].root.unwrap();
        let (_, value) = tree.entries(root).next().unwrap();
        tree.value(value).into_owned()
    }

    #[test]
    fn plain_and_quoted_text_is_folded() {
        assert_eq!(value("a: one  \n  two\n\n\n  three # no\n"), "one two\n\nthree");
        assert_eq!(value("a: one\r\n  two\r\n\r\n  three"), "one two\nthree");
        assert_eq!(value("a: 'it''s \n\n  here '"), "it's\nhere ");
        for line_break in ["\n", "\r", "\r\n"] {
            for quote in ["'", "\""] {
                let text = |inside: &str| value(&format!("a: {quote}{}{quote}", inside.replace('\n', line_break)));
                assert_eq!(text(" one \n"), " one ", "{line_break:?}");
                assert_eq!(text("one\n \t\n"), "one\n", "{line_break:?}");
                assert_eq!(text("\n\n two"), "\ntwo", "{line_break:?}");
            }
        }
        assert_eq!(
            value("a: \"one \\\n  two \\x41\\u00e4\\U0001F389\\ud83c\\udf89\\t\n  \\\"x\\\"\""),
            "one two Aä🎉🎉\t \"x\""
        );
    }

    #[test]
    fn old_line_breaks_are_not_the_same_as_their_escapes() {
        let reading = |text: &str| {
            let tree = parse(text).valid().unwrap();
            tree.reading(tree.documents()[0].root.unwrap())
        };
        for character in ['\u{85}', '\u{2028}', '\u{2029}'] {
            for text in [
                format!("a{character}b"),
                format!("'a{character}b'"),
                format!("|\n a{character}b"),
            ] {
                assert!(
                    reading(&text).is_ambiguous() && reading(&text).needs_quotes(),
                    "{text:?}"
                );
            }
        }
        assert!(!reading("\"a\\Lb\\N\"").is_ambiguous());
        assert!(!reading("\"äöü\"").is_ambiguous());
    }

    #[test]
    fn unknown_escapes_in_an_action_stay_as_they_are() {
        let tree = parse("a: \"{{ x \"\\ä\" }} \\x41ö\"\n{{ end }}\n").valid().unwrap();
        let (_, value) = tree.entries(tree.documents()[0].root.unwrap()).next().unwrap();
        assert!(tree.is_template() && tree.node(value).has_action);
        assert_eq!(tree.value(value), "{{ x \"\\ä\" }} Aö");
    }

    #[test]
    fn block_text_keeps_its_lines() {
        for (marks, expected) in [
            ("|", "one\n  two\n\nthree\n"),
            ("|-", "one\n  two\n\nthree"),
            ("|+", "one\n  two\n\nthree\n\n"),
        ] {
            assert_eq!(
                value(&format!(
                    "a: {marks} # why + not -\n  one\n    two\n\n  three\n\nb: 1\n"
                )),
                expected
            );
        }
        assert_eq!(
            value("a: >\n  one\n  two\n\n  three\n    four\n  five\n"),
            "one two\nthree\n  four\nfive\n"
        );
        assert_eq!(value("a: |2-\n    one\n   two\n"), "  one\n two");
        assert_eq!(value("a: |\r\n  one\r\n  two\r\n"), "one\ntwo\n");
    }

    #[test]
    fn block_text_at_the_end_of_a_file() {
        assert_eq!(value("a: |\n  one"), "one", "no line break is made up");
        assert_eq!(value("a: |+\n  one"), "one");
        assert_eq!(value("a: |+\n  one\n\n\n"), "one\n\n\n");
        assert_eq!(value("a: |\n  one\n \n"), "one\n");
        assert_eq!(value("a: |"), "");
        for (text, expected) in [
            ("\n\n ", "\n"),
            ("\n\n\n  \n\n ", "\n\n\n\n"),
            ("\n  \n\n", "\n\n"),
            ("\n ", "\n"),
        ] {
            assert_eq!(value(&format!("a: |+{text}")), expected, "{text:?}");
        }
    }

    #[test]
    fn tags_are_written_out_and_worked_out() {
        let text = "%TAG !e! tag:ex%61mple.com,2000:\n---\n[!e!a%21 x, !!str 1, !own 1, ! 1, 1, on, '1', ~, !<tag:x%21> y, {}, []]\n";
        let tree = parse(text).valid().unwrap();
        let tags: Vec<_> = tree
            .children(tree.documents()[0].root.unwrap())
            .map(|id| tree.tag(id))
            .collect();
        let expected = [
            "tag:example.com,2000:a!",
            ":str",
            "!own",
            ":str",
            ":int",
            ":str",
            ":str",
            ":null",
            "tag:x!",
            ":map",
            ":seq",
        ];
        assert_eq!(
            tags,
            expected.map(|tag| tag
                .strip_prefix(':')
                .map_or(tag.into(), |name| format!("tag:yaml.org,2002:{name}")))
        );
    }
}
