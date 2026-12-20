//! The lines of a map or a list: its entries, and the comments and empty lines between them.

use super::side::{Key, Source};
use crate::entries::Entry;
use crate::lines::{is_line_start, move_left, next_line, skip_blanks, slice, without_break};
use crate::tree::{Kind, NodeId, Style};
use std::borrow::Cow;

/// An entry, or a line between two entries.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Element {
    /// `None` for a comment or an empty line.
    pub(super) entry: Option<Entry>,
    /// The key of an entry of a map.
    pub(super) key: Option<Key>,
    /// The start of the key or the dash, or the start of the line.
    pub(super) start: usize,
    /// The start of the next element.
    pub(super) end: usize,
}

/// A map or a list that is written by indentation, or a piece of it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Region {
    pub(super) kind: Kind,
    /// The column of its entries.
    pub(super) column: usize,
    /// Its first entry stands behind something else on the same line, such as the dash of a list.
    pub(super) is_inline: bool,
    pub(super) elements: Vec<Element>,
    pub(super) start: usize,
    pub(super) end: usize,
}

impl Region {
    /// Everything between two places, which both are at the start of a line. Only the first entry may stand behind
    /// something. `None` if a line is neither an entry nor a comment.
    pub(super) fn new(source: &Source, owner: NodeId, start: usize, end: usize) -> Option<Region> {
        let (places, text) = (&source.places, source.text);
        let node = places.node(owner);
        if node.style != Style::Block {
            return None;
        }
        let entries = places.entries(owner);
        let first = entries.first()?;
        let column = places.column(first.start);
        let is_inline = !is_line_start(text, start);
        if is_inline && first.start != start {
            return None;
        }
        let mut elements = Vec::new();
        let keys = source.entries(owner);
        let mut at = start;
        for (index, entry) in entries.iter().enumerate() {
            let is_simple = entry.mark.is_some() && !slice(text, entry.start, end).starts_with('?');
            if !is_simple {
                return None;
            }
            let line = if index == 0 && is_inline {
                at
            } else {
                places.line_start(entry.start)
            };
            add_lines(text, at, line, &mut elements)?;
            let content = content_end(source, entry);
            let next = entries.get(index + 1).map_or(end, |next| places.line_start(next.start));
            at = end_of_deeper_comments(source, content, next, column);
            elements.push(Element {
                entry: Some(*entry),
                key: keys.get(index).map(|(key, ..)| *key),
                start: entry.start,
                end: at,
            });
        }
        add_lines(text, at, end, &mut elements)?;
        Some(Region {
            kind: node.kind,
            column,
            is_inline,
            elements,
            start,
            end,
        })
    }
}

impl Element {
    /// The text without so many columns at the start of each line.
    pub(super) fn normal<'a>(&self, source: &Source<'a>, margin: usize) -> Cow<'a, str> {
        let text = slice(source.text, self.start, self.end);
        if self.entry.is_none() {
            return Cow::Borrowed(text.trim());
        }
        if margin == 0 {
            Cow::Borrowed(text)
        } else {
            Cow::Owned(move_left(text, margin, false))
        }
    }
}

/// The comments and the empty lines between two places.
fn add_lines(text: &str, start: usize, end: usize, elements: &mut Vec<Element>) -> Option<()> {
    let mut at = start;
    while at < end {
        let next = next_line(text, at);
        let line = without_break(slice(text, at, next)).trim_matches([' ', '\t']);
        if !line.is_empty() && !line.starts_with('#') {
            return None;
        }
        elements.push(Element {
            entry: None,
            key: None,
            start: at,
            end: next,
        });
        at = next;
    }
    (at == end).then_some(())
}

/// The start of the line after an entry, without the comments below it.
pub(super) fn content_end(source: &Source, entry: &Entry) -> usize {
    let leaf = source.places.last_leaf(entry.value);
    let mark = source.places.entry_of(leaf).and_then(|entry| entry.mark);
    let end = source
        .places
        .end(leaf)
        .max(mark.unwrap_or(0))
        .max(entry.mark.unwrap_or(0));
    if source.places.is_block_text(leaf) && is_line_start(source.text, end) {
        end
    } else {
        next_line(source.text, end)
    }
}

/// Comments further to the right than the entries belong to the entry above them.
fn end_of_deeper_comments(source: &Source, start: usize, end: usize, column: usize) -> usize {
    let (mut at, mut last) = (start, start);
    while at < end {
        let next = next_line(source.text, at);
        let first = skip_blanks(source.text, at);
        if first - at > column && source.text.get(first..).is_some_and(|rest| rest.starts_with('#')) {
            last = next;
        }
        at = next;
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;
    use crate::three_way::side::Meanings;

    fn outline(text: &str) -> Option<Vec<String>> {
        let tree = parse(text).valid().unwrap();
        let source = Source::new(&tree, &mut Meanings::default());
        let region = Region::new(&source, source.roots()[0], 0, text.len())?;
        let name = |element: &Element| if element.entry.is_some() { "= " } else { "- " };
        let show = |element: &Element| format!("{}{}", name(element), slice(text, element.start, element.end));
        Some(region.elements.iter().map(show).collect())
    }

    #[test]
    fn every_line_belongs_to_one_element() {
        let text = "# top\n\na: 1 # x\nb:\n  c: |\n    t\n\n  # in b\n# d\nd:\n- 1\n\n# end\n";
        assert_eq!(
            outline(text).unwrap(),
            [
                "- # top\n",
                "- \n",
                "= a: 1 # x\n",
                "= b:\n  c: |\n    t\n\n  # in b\n",
                "- # d\n",
                "= d:\n- 1\n",
                "- \n",
                "- # end\n",
            ]
        );
    }

    #[test]
    fn unusual_entries_have_no_outline() {
        assert_eq!(outline("? a\n: 1\n"), None);
        assert_eq!(outline("{a: 1}\n"), None);
    }
}
