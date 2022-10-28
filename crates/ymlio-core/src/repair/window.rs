//! The part of a large text around a mistake, so that many changes can be tried there quickly.

use crate::change::Edit;
use crate::lines::{count_spaces, next_line, skip_blanks};
use crate::parser::template::has_marks;
use crate::text::{Span, line_start};
use crate::tree::{Kind, NodeId, Style, Tree};

/// Texts up to this size are tried as a whole.
const SMALL: usize = 12 << 10;
/// So many lines before and behind the mistake are always in the window.
const LINES: usize = 120;
/// So many entries before the one with the mistake stay, to show how its neighbours look.
const NEIGHBOURS: usize = 2;

/// Pieces of a text, put together. All entries that are left out are complete, so the rest means the same.
pub(super) struct Window {
    pub(super) text: String,
    /// The pieces of the whole text, in their order.
    pieces: Vec<Span>,
    pub(super) is_whole: bool,
}

impl Window {
    /// The window around a mistake, which goes at least to the line of `last`.
    pub(super) fn new(tree: &Tree, at: usize, last: usize) -> Window {
        let text = tree.text();
        if text.len() <= SMALL || has_marks(text) || text.starts_with('%') {
            return Window::whole(text);
        }
        let start = lines_before(text, line_start(text, at), LINES);
        let mut pieces = Vec::new();
        let mut from = 0;
        for gap in gaps(tree, start, at) {
            if gap.start as usize > from {
                pieces.push(Span::new(from, gap.start as usize));
            }
            from = from.max(gap.end as usize);
        }
        pieces.push(Span::new(from, end_behind(text, last)));
        Window {
            text: pieces.iter().map(|piece| tree.raw(*piece)).collect(),
            pieces,
            is_whole: false,
        }
    }

    pub(super) fn whole(text: &str) -> Window {
        Window {
            text: text.to_string(),
            pieces: vec![Span::new(0, text.len())],
            is_whole: true,
        }
    }

    /// Where a piece of the window is in the whole text. `None` if it goes over a place where something was left out.
    pub(super) fn outside(&self, inside: Span) -> Option<Span> {
        let mut before = 0;
        for piece in &self.pieces {
            let end = before + piece.len();
            let (start, last) = (inside.start as usize, inside.end as usize);
            if start < end || start == self.text.len() && end == start {
                let place = piece.start as usize + start - before;
                return (last <= end).then(|| Span::new(place, place + last - start));
            }
            before = end;
        }
        None
    }

    /// The same changes for the whole text.
    pub(super) fn edits_outside(&self, edits: &[Edit]) -> Option<Vec<Edit>> {
        let outside = |edit: &Edit| {
            Some(Edit {
                span: self.outside(edit.span)?,
                text: edit.text.clone(),
            })
        };
        edits.iter().map(outside).collect()
    }
}

fn lines_before(text: &str, mut line: usize, count: usize) -> usize {
    for _ in 0..count {
        match line.checked_sub(1) {
            Some(before) => line = line_start(text, before),
            None => break,
        }
    }
    line
}

/// A place some lines further down, where a line starts that is no deeper than the others around it.
fn end_behind(text: &str, last: usize) -> usize {
    let mut line = line_start(text, last.min(text.len()));
    for _ in 0..LINES {
        line = next_line(text, line);
    }
    let mut best = (usize::MAX, text.len());
    for _ in 0..LINES {
        if line >= text.len() {
            return text.len();
        }
        let column = count_spaces(text, line);
        let is_key = text
            .as_bytes()
            .get(line + column)
            .is_some_and(|byte| byte.is_ascii_alphanumeric());
        if is_key && column < best.0 {
            best = (column, line);
        }
        line = next_line(text, line);
    }
    best.1
}

/// The complete entries of all open maps and lists that are far before the mistake.
fn gaps(tree: &Tree, start: usize, at: usize) -> Vec<Span> {
    let mut gaps = Vec::new();
    let Some(document) = tree
        .documents()
        .iter()
        .rev()
        .find(|document| document.span.start as usize <= at)
    else {
        return gaps;
    };
    let first = line_start(tree.text(), document.span.start as usize);
    if first > 0 && first <= start && document.has_start_mark {
        gaps.push(Span::new(0, first));
    }
    let mut next = document.root;
    while let Some(id) = next {
        let is_map = tree.node(id).kind == Kind::Map;
        if !tree.node(id).is_collection() || tree.node(id).style != Style::Block {
            break;
        }
        let entries: Vec<NodeId> = tree.children(id).step_by(if is_map { 2 } else { 1 }).collect();
        let count = entries.partition_point(|entry| (tree.node(*entry).outer_start as usize) < start);
        let Some(last) = count.checked_sub(1).and_then(|last| entries.get(last)) else {
            break;
        };
        // the first entry can stand on the line of a dash
        let from = entries.get(1).and_then(|entry| line_of_entry(tree, id, *entry));
        let to = count.checked_sub(1 + NEIGHBOURS).and_then(|place| entries.get(place));
        let to = to.and_then(|entry| line_of_entry(tree, id, *entry));
        if let (Some(from), Some(to)) = (from, to)
            && from < to
        {
            gaps.push(Span::new(from, to));
        }
        next = if is_map {
            tree.children(id).skip_while(|child| child != last).nth(1)
        } else {
            Some(*last)
        };
    }
    gaps
}

/// The start of the line where an entry starts, if nothing else is on it.
fn line_of_entry(tree: &Tree, around: NodeId, entry: NodeId) -> Option<usize> {
    let (text, start) = (tree.text(), tree.node(entry).outer_start as usize);
    let line = line_start(text, start);
    let first = line + count_spaces(text, line);
    let is_item = tree.node(around).kind == Kind::List;
    let has_dash = text.as_bytes().get(first) == Some(&b'-') && skip_blanks(text, first + 1) == start;
    let is_alone = if is_item { has_dash } else { first == start };
    (is_alone && first - line == tree.node(around).indent as usize).then_some(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    /// A text with many services, each with a few ports. The last one has a mistake.
    fn large() -> String {
        let mut text = String::from("# all services\nversion: 1\nservices:\n");
        for number in 0..400 {
            text.push_str(&format!(
                "  web-{number}:\n    ports:\n      - 80\n      - 443\n    name: web\n"
            ));
        }
        text + "  last:\n    name: \"web\n    port: 80\n" + &"    - 1\n".repeat(400)
    }

    #[test]
    fn a_window_keeps_the_parents_and_the_lines_around() {
        let text = large();
        let tree = parse(&text);
        let at = text.find("\"web").unwrap();
        let window = Window::new(&tree, at, at);
        assert!(!window.is_whole && window.text.len() < SMALL, "{}", window.text.len());
        assert!(
            window
                .text
                .starts_with("# all services\nversion: 1\nservices:\n  web-0:\n")
        );
        assert!(window.text.contains("  last:\n    name: \"web\n    port: 80\n"));
        assert!(!window.text.contains("web-100:"));
        let inside = window.text.find("\"web").unwrap();
        assert_eq!(
            window.outside(Span::new(inside, inside + 4)),
            Some(Span::new(at, at + 4))
        );
        assert_eq!(window.outside(Span::new(0, inside)), None);
    }

    #[test]
    fn what_is_left_out_changes_nothing_else() {
        let text = large()
            .replace("\"web\n", "\"web\"\n")
            .replace("    - 1\n", "    x: 1\n");
        let tree = parse(&text);
        assert_eq!(tree.problems().len(), 0);
        for wanted in ["web-399:", "web-200:", "web-3:", "version"] {
            let at = text.find(wanted).unwrap();
            let window = Window::new(&tree, at, at);
            assert!(!window.is_whole);
            assert!(parse(&window.text).problems().is_empty(), "{wanted}\n{}", window.text);
            assert!(window.text.contains(wanted), "{wanted}");
        }
    }

    #[test]
    fn small_texts_and_templates_stay_whole() {
        let template = large() + "{{ x }}";
        for text in ["a: 1\n", &template] {
            let window = Window::new(&parse(text), 0, 0);
            assert!(window.is_whole && window.text == text);
            assert_eq!(
                window.outside(Span::new(text.len(), text.len())),
                Some(Span::new(text.len(), text.len()))
            );
        }
    }
}
