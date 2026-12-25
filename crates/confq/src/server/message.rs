//! The messages of the Language Server Protocol: their frame, their fields and their places.

use confq_core::text::{Lines, break_length, line_start};
use confq_core::{Kind, NodeId, Options, Style, Templates, Tree, parse_with};
use std::cell::Cell;
use std::io::{self, BufRead, Read};
use std::ops::Range;

/// Larger ones are read and left out.
const LARGEST: u64 = 64 << 20;

pub(super) enum Incoming {
    Message(Vec<u8>),
    /// Too large, or without a length.
    Unusable,
    End,
}

/// Reads one message with its header.
pub(super) fn read(input: &mut impl BufRead) -> io::Result<Incoming> {
    let mut length = None;
    loop {
        let mut line = Vec::new();
        if input.by_ref().take(LARGEST).read_until(b'\n', &mut line)? == 0 {
            return Ok(Incoming::End);
        }
        let line = String::from_utf8_lossy(&line);
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<u64>().ok();
        }
    }
    let Some(length) = length else {
        return Ok(Incoming::Unusable);
    };
    if length > LARGEST {
        let skipped = io::copy(&mut input.by_ref().take(length), &mut io::sink())?;
        return Ok(if skipped < length {
            Incoming::End
        } else {
            Incoming::Unusable
        });
    }
    let mut content = Vec::new();
    // the length is only a claim, so no memory is reserved for it
    input.by_ref().take(length).read_to_end(&mut content)?;
    if (content.len() as u64) < length {
        return Ok(Incoming::End);
    }
    Ok(Incoming::Message(content))
}

/// A message as a tree, because JSON is YAML too. `None` if it cannot be read or is no map.
pub(crate) fn parse(text: &str) -> Option<Tree<'_>> {
    let templates = Templates::Never;
    let tree = parse_with(
        text,
        Options {
            templates,
            ..Options::default()
        },
    );
    let is_map = root(&tree).is_some_and(|root| tree.node(root).kind == Kind::Map);
    (is_map && tree.problems().is_empty() && tree.documents().len() == 1).then_some(tree)
}

/// A message with a sign in place of bytes that are no letter, and of half a pair of escapes such as `\ud83c`.
pub(crate) fn repaired(content: &[u8]) -> String {
    let text = String::from_utf8_lossy(content);
    let mut parts = text.split('\\');
    let mut repaired = parts.next().unwrap_or_default().to_string();
    let unit = |part: &str| u32::from_str_radix(part.strip_prefix('u')?.get(..4)?, 16).ok();
    let mut parts = parts.peekable();
    while let Some(part) = parts.next() {
        let next = parts.peek().copied().unwrap_or_default();
        repaired.push('\\');
        match unit(part) {
            // the backslash after another one starts no escape
            _ if part.is_empty() => {
                if let Some(behind) = parts.next() {
                    repaired.push('\\');
                    repaired.push_str(behind);
                }
            }
            Some(0xD800..0xDC00) if part.len() == 5 && matches!(unit(next), Some(0xDC00..0xE000)) => {
                repaired.push_str(part);
                repaired.push('\\');
                repaired.push_str(parts.next().unwrap_or_default());
            }
            Some(0xD800..0xE000) => {
                repaired.push_str("ufffd");
                repaired.push_str(part.get(5..).unwrap_or_default());
            }
            _ => repaired.push_str(part),
        }
    }
    repaired
}

fn root(tree: &Tree) -> Option<NodeId> {
    tree.documents().first()?.root
}

/// A part of a message.
#[derive(Clone, Copy)]
pub(crate) struct Field<'m> {
    tree: &'m Tree<'m>,
    node: NodeId,
}

impl<'m> Field<'m> {
    pub(crate) fn of(tree: &'m Tree<'m>) -> Option<Field<'m>> {
        root(tree).map(|node| Field { tree, node })
    }

    /// The field at the end of these names. `None` for `null` too.
    pub(crate) fn get(self, names: &str) -> Option<Field<'m>> {
        let mut here = self;
        for name in names.split('.') {
            let mut entries = here.tree.entries(here.node);
            let (_, node) = entries.find(|(key, _)| here.tree.value(*key) == name)?;
            here.node = node;
        }
        (here.raw() != "null").then_some(here)
    }

    /// The field with this name, which can have dots in it, and also be `null`.
    pub(crate) fn entry(self, name: &str) -> Option<Field<'m>> {
        let mut entries = self.tree.entries(self.node);
        let (_, node) = entries.find(|(key, _)| self.tree.value(*key) == name)?;
        Some(Field { node, ..self })
    }

    pub(crate) fn names(self) -> Vec<String> {
        let entries = self.tree.entries(self.node);
        entries.map(|(key, _)| self.tree.value(key).into_owned()).collect()
    }

    pub(crate) fn is_map(self) -> bool {
        self.tree.node(self.node).kind == Kind::Map
    }

    pub(crate) fn is_list(self) -> bool {
        self.tree.node(self.node).kind == Kind::List
    }

    pub(crate) fn raw(self) -> &'m str {
        let span = self.tree.node(self.node).span;
        self.tree.text().get(span.range()).unwrap_or_default()
    }

    pub(crate) fn text(self) -> Option<String> {
        let is_text = self.tree.node(self.node).style == Style::Double;
        is_text.then(|| self.tree.value(self.node).into_owned())
    }

    pub(crate) fn number(self) -> Option<i64> {
        self.raw().parse().ok()
    }

    pub(crate) fn is_true(self) -> bool {
        self.raw() == "true"
    }

    pub(crate) fn items(self) -> Vec<Field<'m>> {
        let tree = self.tree;
        let items = tree.children(self.node).filter(|_| self.is_list());
        items.map(|node| Field { tree, node }).collect()
    }
}

/// Places as the protocol counts them: from 0, and in UTF-16.
pub(super) struct Places<'t> {
    text: &'t str,
    lines: Lines,
    /// The offset and the character of the last place, so that a very long line is not counted again for each one.
    last: Cell<(usize, usize)>,
}

impl<'t> Places<'t> {
    pub(super) fn new(text: &'t str) -> Places<'t> {
        let lines = Lines::new(text);
        let last = Cell::default();
        Places { text, lines, last }
    }

    fn position(&self, at: usize) -> String {
        let is_in_break = at > 0 && break_length(self.text.as_bytes(), at - 1) == 2;
        let at = at - usize::from(is_in_break);
        let line = self.lines.line(at);
        let (known, before) = self.last.get();
        let (known, before) = if known <= at && self.lines.line(known) == line {
            (known, before)
        } else {
            (line_start(self.text, at), 0)
        };
        let character = before + self.text.get(known..at).unwrap_or_default().encode_utf16().count();
        self.last.set((at, character));
        format!(r#"{{"line":{},"character":{character}}}"#, line - 1)
    }

    /// The offset of a place that an editor names. `None` outside of the text.
    pub(super) fn offset(&self, line: usize, character: usize) -> Option<usize> {
        let mut start = 0;
        for _ in 0..line {
            let length = self.text.get(start..)?.find(['\n', '\r'])?;
            start += length + break_length(self.text.as_bytes(), start + length);
        }
        let line = self.text.get(start..)?.split(['\n', '\r']).next()?;
        let mut units = 0;
        let before = line.chars().take_while(|letter| {
            units += letter.len_utf16();
            units <= character
        });
        Some(start + before.map(char::len_utf8).sum::<usize>())
    }

    pub(super) fn range(&self, span: Range<usize>) -> String {
        format!(
            r#"{{"start":{},"end":{}}}"#,
            self.position(span.start),
            self.position(span.end)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_all(mut input: &[u8]) -> Vec<Option<String>> {
        let mut found = Vec::new();
        loop {
            match read(&mut input).unwrap() {
                Incoming::Message(content) => found.push(Some(String::from_utf8(content).unwrap())),
                Incoming::Unusable => found.push(None),
                Incoming::End => return found,
            }
        }
    }

    #[test]
    fn a_message_ends_where_its_header_says() {
        let some = |text: &str| Some(text.to_string());
        for (input, expected) in [
            (
                "Content-Length: 2\r\n\r\n{}Content-Length: 3\r\n\r\n[1]",
                vec![some("{}"), some("[1]")],
            ),
            (
                "content-length:4\r\nContent-Type: x; charset=utf-8\r\n\r\n\"\u{e4}\"",
                vec![some("\"\u{e4}\"")],
            ),
            ("Content-Length: 5\r\n\r\n{}", vec![]),
            ("X: 1\r\n\r\nContent-Length: 2\r\n\r\n{}", vec![None, some("{}")]),
            (
                "Content-Length: x\r\n\r\nContent-Length: 0\r\n\r\n",
                vec![None, some("")],
            ),
            ("Content-Length: 99999999999\r\n\r\n{}", vec![]),
            ("", vec![]),
        ] {
            assert_eq!(read_all(input.as_bytes()), expected, "{input}");
        }
        let large = usize::try_from(LARGEST).unwrap() + 1;
        let input = format!(
            "Content-Length: {large}\r\n\r\n{}Content-Length: 1\r\n\r\n1",
            " ".repeat(large)
        );
        assert_eq!(read_all(input.as_bytes()), [None, some("1")]);
    }

    #[test]
    fn half_letters_are_replaced() {
        for (text, expected) in [
            (&br"a\ud83c\udf89b\n"[..], r"a\ud83c\udf89b\n"),
            (br"\ud83cx\udf89", r"\ufffdx\ufffd"),
            (br"\\ud83c\\\ud83c\u0020", r"\\ud83c\\\ufffd\u0020"),
            (br"\ud83c\ud83c\udf89", r"\ufffd\ud83c\udf89"),
            (b"x\xe4y\\", "x\u{fffd}y\\"),
        ] {
            assert_eq!(repaired(text), expected);
        }
    }

    #[test]
    fn a_header_without_an_end_is_not_kept() {
        let mut input = io::BufReader::new(io::repeat(b'x').take(3 * LARGEST));
        assert!(matches!(read(&mut input).unwrap(), Incoming::End));
        let mut line = io::BufReader::new(io::repeat(b'x').take(LARGEST + 10));
        assert!(matches!(read(&mut line).unwrap(), Incoming::End));
    }

    #[test]
    fn fields_are_found_by_their_names() {
        let text = r#"{"id": "a\"1", "n": -7, "no": null, "yes": true,
                       "a": {"b": {"c": "x\ud83c\udf89\/\n\u00e4"}}, "l": ["y", {"z": 2}]}"#;
        let tree = parse(text).unwrap();
        let message = Field::of(&tree).unwrap();
        let get = |names: &str| message.get(names);
        assert_eq!(get("id").unwrap().raw(), r#""a\"1""#);
        assert_eq!(get("n").unwrap().number(), Some(-7));
        assert!(get("no").is_none() && get("a.x").is_none() && get("n.x").is_none());
        assert!(get("yes").unwrap().is_true() && !get("n").unwrap().is_true());
        assert_eq!(get("a.b.c").unwrap().text().unwrap(), "x\u{1f389}/\n\u{e4}");
        assert_eq!(get("n").unwrap().text(), None);
        let items = get("l").unwrap().items();
        assert_eq!((items.len(), items[1].get("z").unwrap().number()), (2, Some(2)));
        assert!(get("a").unwrap().items().is_empty());
        for wrong in ["", "[1]", "{\"a\": ", "x", "{\"a\": \"\\ud83c\"}"] {
            assert!(parse(wrong).is_none(), "{wrong}");
        }
    }

    #[test]
    fn many_places_on_one_line_are_found_quickly() {
        let text = "[no, no, no, no]\u{1f389}".repeat(5_000);
        let places = Places::new(&text);
        let start = std::time::Instant::now();
        let last = text.match_indices("no").map(|(at, _)| places.position(at)).last();
        assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
        assert_eq!(last.unwrap(), format!(r#"{{"line":0,"character":{}}}"#, 18 * 5_000 - 5));
        assert_eq!(places.position(1), r#"{"line":0,"character":1}"#);
    }

    #[test]
    fn places_are_counted_in_utf_16() {
        let text = "\u{feff}a\u{1f389}b\r\n\u{e4}x\ry\n";
        let places = Places::new(text);
        let at = |part: &str| places.position(text.find(part).unwrap());
        let position = |line, character| format!(r#"{{"line":{line},"character":{character}}}"#);
        assert_eq!(at("a"), position(0, 1));
        assert_eq!(at("b"), position(0, 4));
        assert_eq!(at("\r\n"), position(0, 5));
        assert_eq!(at("\n"), position(0, 5));
        assert_eq!(at("x"), position(1, 1));
        assert_eq!(at("y"), position(2, 0));
        assert_eq!(places.position(text.len()), position(3, 0));
        for (line, character, part) in [(0, 1, "a"), (0, 4, "b"), (0, 99, "\r\n"), (1, 1, "x"), (2, 0, "y")] {
            assert_eq!(places.offset(line, character), text.find(part), "{part:?}");
        }
        assert_eq!((places.offset(3, 5), places.offset(4, 0)), (Some(text.len()), None));
        assert_eq!(
            places.range(0..text.len()),
            format!(r#"{{"start":{},"end":{}}}"#, position(0, 0), position(3, 0))
        );
    }
}
