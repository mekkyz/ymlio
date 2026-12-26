//! Finds out which marks, comments and lines belong to an entry.

use crate::change::{Edit, apply};
use crate::editor::{Moves, TruePath};
use crate::lines::{blank_lines_between, count_breaks, is_first_on_line, line_end, next_line, slice, text_start};
use crate::problem::Result;
use crate::text::Span;
use crate::tree::{Comment, Kind, Node, NodeId, Style, TokenKind, Tree};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Entry {
    pub(crate) owner: NodeId,
    pub(crate) index: usize,
    /// `None` for a list item.
    pub(crate) key: Option<NodeId>,
    pub(crate) value: NodeId,
    /// The start of the key, of its `?` or of the dash.
    pub(crate) start: usize,
    /// The end of the colon or the dash. `None` in a flow list and for a key without a colon.
    pub(crate) mark: Option<usize>,
}

/// A document with the comments around it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Region {
    /// From its first comment to the next document.
    pub(crate) span: Span,
    /// The end of the `---`, or the first `%` line.
    pub(crate) content_start: usize,
    /// The start of the `...` or of the next document.
    pub(crate) content_end: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct Places<'text> {
    pub(crate) tree: &'text Tree<'text>,
    pub(crate) text: &'text str,
    pub(crate) comments: &'text [Comment],
    /// The first line break of the text.
    pub(crate) newline: &'text str,
    /// Where a piece of a text belongs, see `together.rs`.
    pub(crate) true_path: TruePath,
    /// Leads to the text before the call, if this one is newer.
    pub(crate) moves: Option<&'text Moves<'text>>,
    /// Many questions are about the same map.
    known: RefCell<Known>,
}

#[derive(Clone, Debug, Default)]
struct Known {
    entries: HashMap<NodeId, Rc<[Entry]>>,
    indent_steps: HashMap<usize, usize>,
    is_like_json: Option<bool>,
    anchors: HashMap<usize, Rc<HashMap<String, Vec<NodeId>>>>,
    line_starts: Rc<[usize]>,
}

impl<'text> Places<'text> {
    pub(crate) fn new(tree: &'text Tree<'text>) -> Places<'text> {
        Places {
            tree,
            text: tree.text(),
            comments: tree.all_comments(),
            newline: tree.first_break(),
            true_path: TruePath::default(),
            moves: None,
            known: RefCell::default(),
        }
    }

    pub(crate) fn with_moves(self, moves: &'text Moves<'text>) -> Places<'text> {
        let moves = Some(moves);
        Places { moves, ..self }
    }

    /// The line that a message names.
    pub(crate) fn true_line(&self, at: u32) -> usize {
        let place = self.tree.place(at);
        self.moves.map_or(place, |moves| moves.true_place(place)).line
    }

    pub(crate) fn node(&self, id: NodeId) -> &'text Node {
        self.tree.node(id)
    }

    pub(crate) fn column(&self, at: usize) -> usize {
        at - self.line_start(at)
    }

    /// Does not include a byte order mark.
    pub(crate) fn line_start(&self, at: usize) -> usize {
        let mut known = self.known.borrow_mut();
        if known.line_starts.is_empty() {
            let mut next = 0;
            let after_first = std::iter::from_fn(|| {
                next = next_line(self.text, next);
                (next < self.text.len()).then_some(next)
            });
            known.line_starts = [text_start(self.text)].into_iter().chain(after_first).collect();
        }
        let index = known.line_starts.partition_point(|start| *start <= at);
        index
            .checked_sub(1)
            .and_then(|index| known.line_starts.get(index))
            .copied()
            .unwrap_or(at)
    }

    pub(crate) fn start(&self, id: NodeId) -> usize {
        self.node(id).outer_start as usize
    }

    pub(crate) fn end(&self, id: NodeId) -> usize {
        self.node(id).span.end as usize
    }

    pub(crate) fn is_block_collection(&self, id: NodeId) -> bool {
        self.node(id).style == Style::Block
    }

    pub(crate) fn is_block_text(&self, id: NodeId) -> bool {
        matches!(self.node(id).style, Style::Literal | Style::Folded)
    }

    /// True if the text ends with block text and blanks without a line break. libyaml does not count such a line.
    pub(crate) fn ends_with_open_line(&self) -> bool {
        let line = self.text.rsplit(['\n', '\r']).next().unwrap_or_default();
        let root = self.tree.documents().last().and_then(|document| document.root);
        let is_open = |text: NodeId| self.end(text) >= self.text.len() && self.tree.value(text).ends_with('\n');
        !line.is_empty()
            && line.bytes().all(|byte| matches!(byte, b' ' | b'\t'))
            && root
                .and_then(|root| self.tree.below(root).filter(|id| self.is_block_text(*id)).last())
                .is_some_and(is_open)
    }

    pub(crate) fn is_flow(&self, id: NodeId) -> bool {
        self.node(id).style == Style::Flow
    }

    pub(crate) fn is_in_brackets(&self, id: NodeId) -> bool {
        self.tree.parent(id).is_some_and(|around| self.is_flow(around))
    }

    /// True if a tag without a value ends here.
    pub(crate) fn ends_with_tag(&self, at: usize) -> bool {
        let tokens = self.tree.tokens();
        let next = tokens.partition_point(|token| (token.span.end as usize) < at);
        tokens
            .get(next)
            .is_some_and(|token| token.kind == TokenKind::Tag && token.span.end as usize == at)
    }

    /// A value without any text, not even an anchor.
    pub(crate) fn is_absent(&self, id: NodeId) -> bool {
        self.node(id).outer().is_empty()
    }

    /// True for a tag without a value. Many programs read it in brackets only with a space after it.
    pub(crate) fn is_only_tag(&self, id: NodeId) -> bool {
        let node = self.node(id);
        node.style == Style::Empty && node.tag.is_some()
    }

    pub(crate) fn has_properties(&self, id: NodeId) -> bool {
        self.node(id).outer_start < self.node(id).span.start
    }

    pub(crate) fn root(&self, document: usize) -> Option<NodeId> {
        self.tree.documents().get(document)?.root
    }

    pub(crate) fn comments_between(&self, start: usize, end: usize) -> &[Comment] {
        let place = |at: usize| {
            self.comments
                .partition_point(|comment| (comment.span.start as usize) < at)
        };
        self.comments
            .get(place(start)..place(end.max(start)))
            .unwrap_or_default()
    }

    pub(crate) fn comment_text(&self, comment: &Comment) -> &'text str {
        self.tree.raw(comment.span).trim_end_matches([' ', '\t'])
    }

    /// The text with these edits.
    pub(crate) fn edited(&self, edits: &[Edit]) -> Result<String> {
        apply(self.text, edits)
    }

    /// Empty for a scalar.
    pub(crate) fn entries(&self, owner: NodeId) -> Rc<[Entry]> {
        if let Some(entries) = self.known.borrow().entries.get(&owner) {
            return Rc::clone(entries);
        }
        let entries: Rc<[Entry]> = self.find_entries(owner).into();
        self.known.borrow_mut().entries.insert(owner, Rc::clone(&entries));
        entries
    }

    fn find_entries(&self, owner: NodeId) -> Vec<Entry> {
        let node = self.node(owner);
        if !node.is_collection() {
            return Vec::new();
        }
        let mut children = self.tree.children(owner);
        let mut at = node.span.start as usize;
        let mut found = Vec::new();
        while let Some(first) = children.next() {
            let (key, value) = match node.kind {
                Kind::Map => (Some(first), children.next().unwrap_or(first)),
                _ => (None, first),
            };
            let (start, mark) = self.marks(at, key, node.style);
            at = self.end(value);
            found.push(Entry {
                owner,
                index: found.len(),
                key,
                value,
                start,
                mark,
            });
        }
        found
    }

    fn marks(&self, after: usize, key: Option<NodeId>, style: Style) -> (usize, Option<usize>) {
        use TokenKind::{CloseList, CloseMap, Colon, Comma, Dash, OpenList, OpenMap};
        let tokens = self.tree.tokens();
        let first = tokens.partition_point(|token| token.span.end as usize <= after);
        let mut rest = tokens.get(first..).unwrap_or_default().iter();
        let is_open = |kind: TokenKind| style == Style::Flow && matches!(kind, OpenMap | OpenList);
        let mut has_opened = false;
        let start = rest.find(|token| {
            if !has_opened && is_open(token.kind) {
                has_opened = true;
                return token.span.start as usize > after;
            }
            !is_gap(token.kind) && token.kind != Comma
        });
        let Some(start) = start else { return (after, None) };
        let place = start.span.start as usize;
        let Some(key) = key else {
            return (place, (start.kind == Dash).then_some(start.span.end as usize));
        };
        if start.kind == Colon && self.is_absent(key) {
            return (place, Some(start.span.end as usize));
        }
        let key_end = self.end(key);
        let next = tokens.partition_point(|token| token.span.end as usize <= key_end);
        let after_key = tokens.get(next..).unwrap_or_default().iter();
        let mark = after_key
            .take_while(|token| !matches!(token.kind, CloseList | CloseMap))
            .find(|token| !is_gap(token.kind))
            .filter(|token| token.kind == Colon);
        (place, mark.map(|token| token.span.end as usize))
    }

    /// Finds the entry by its value or its key. `None` for the root.
    pub(crate) fn entry_of(&self, id: NodeId) -> Option<Entry> {
        let owner = self.tree.parent(id)?;
        let entries = self.entries(owner);
        // nodes are numbered in source order
        let entry = entries.get(entries.partition_point(|entry| entry.value < id))?;
        (entry.value == id || entry.key == Some(id)).then_some(*entry)
    }

    pub(crate) fn is_key(&self, id: NodeId) -> bool {
        self.entry_of(id).is_some_and(|entry| entry.key == Some(id))
    }

    /// Up to the `...`. Only a split counts the comments behind it to the last entry.
    pub(crate) fn range_in_document(&self, entries: &[Entry], index: usize) -> Span {
        let range = self.comment_range(entries, index);
        let end = entries.get(index).map_or(0, |entry| self.end_of_content(entry.value));
        Span::new(range.start as usize, end.min(range.end as usize))
    }

    /// The start of the `...` or of the next document.
    pub(crate) fn end_of_content(&self, id: NodeId) -> usize {
        self.region(self.node(id).document as usize).content_end
    }

    /// From the first comment above the entry to the last one after it.
    pub(crate) fn comment_range(&self, entries: &[Entry], index: usize) -> Span {
        let (Some(entry), next) = (entries.get(index), entries.get(index + 1)) else {
            return Span::default();
        };
        let previous = index.checked_sub(1).and_then(|index| entries.get(index));
        let from = match previous {
            Some(previous) => self.comment_border(previous, entry),
            None => self.first_comment_of(entry.owner),
        };
        let to = match next {
            Some(next) => self.comment_border(entry, next),
            None => self.last_comment_of(entry.owner),
        };
        Span::new(from, to)
    }

    fn first_comment_of(&self, collection: NodeId) -> usize {
        if self.tree.is_json() {
            // comments outside of the brackets are about the whole collection
            return self.node(collection).span.start as usize + 1;
        }
        match self.entry_of(collection) {
            None => self.region(self.node(collection).document as usize).span.start as usize,
            Some(entry) if entry.key == Some(collection) => self.start(collection),
            Some(entry) => entry.mark.unwrap_or_else(|| self.start(collection)),
        }
    }

    fn last_comment_of(&self, mut collection: NodeId) -> usize {
        if self.tree.is_json() {
            return self.end(collection);
        }
        loop {
            let Some(owner) = self.tree.parent(collection) else {
                return self.region(self.node(collection).document as usize).span.end as usize;
            };
            let entries = self.entries(owner);
            let Some(entry) = self
                .entry_of(collection)
                .filter(|entry| entry.value == collection && !self.is_flow(collection))
            else {
                return self.end(collection);
            };
            match entries.get(entry.index + 1) {
                Some(next) => return self.comment_border(&entry, next),
                None => collection = owner,
            }
        }
    }

    /// Where the comments of one entry end and those of the next begin.
    fn comment_border(&self, previous: &Entry, next: &Entry) -> usize {
        let comments = self.comments_between(self.end(previous.value), next.start);
        if comments.is_empty() {
            return next.start;
        }
        let is_flow = self.is_flow(previous.owner);
        let next_column = self.column(next.start);
        let belongs_to_previous = |comment: &Comment| {
            !comment.has_own_line || !is_flow && self.column(comment.span.start as usize) > next_column
        };
        let first = comments
            .iter()
            .rposition(belongs_to_previous)
            .map_or(0, |index| index + 1);
        let (before, rest) = comments.split_at_checked(first).unwrap_or_default();
        let Some(comment) = rest.first() else { return next.start };
        let start = comment.span.start as usize;
        let end_before = before
            .last()
            .map_or(self.end(previous.value), |comment| comment.span.end as usize);
        if is_flow && !self.tree.is_json() || self.has_blank_line(end_before, start) {
            return start;
        }
        // comments directly below an entry belong to it if an empty line follows
        let ends = rest.iter().map(|comment| comment.span.end as usize);
        let starts = rest.iter().skip(1).map(|comment| comment.span.start as usize);
        ends.zip(starts.chain([next.start]))
            .find(|(end, after)| self.has_blank_line(*end, *after))
            .map_or(start, |(_, after)| after)
    }

    pub(crate) fn has_blank_line(&self, start: usize, end: usize) -> bool {
        if self.tree.is_json() {
            // a comma can stand alone on its line
            return blank_lines_between(slice(self.text, start, end)) > 0;
        }
        // block text already ends after its line break
        let needed = if start > 0 && slice(self.text, start - 1, start) == "\n" {
            1
        } else {
            2
        };
        count_breaks(slice(self.text, start, end)) >= needed
    }

    pub(crate) fn region(&self, number: usize) -> Region {
        let documents = self.tree.documents();
        let Some(document) = documents.get(number) else {
            let whole = Span::new(text_start(self.text), self.text.len());
            return Region {
                span: whole,
                content_start: whole.start as usize,
                content_end: whole.end as usize,
            };
        };
        let border = |number: usize| -> usize {
            let Some(next) = documents.get(number) else {
                return self.text.len();
            };
            let Some(previous) = number.checked_sub(1).and_then(|number| documents.get(number)) else {
                return text_start(self.text);
            };
            if !previous.has_end_mark {
                return next.span.start as usize;
            }
            let mark = self.last_end_mark(next.span.start as usize);
            line_end(self.text, mark.unwrap_or(previous.span.end as usize) + 3)
        };
        let span = Span::new(border(number), border(number + 1));
        let is_bare = document.has_start_mark && !self.has_directives(number);
        let content_start = if is_bare {
            document.span.start as usize + 3
        } else if document.has_start_mark {
            document.span.start as usize
        } else if number > 0 {
            span.start as usize
        } else {
            // only the first document can have a ... in its own region
            let mark = self.last_end_mark(document.span.start as usize);
            let end = mark.map_or(0, |mark| line_end(self.text, mark + 3));
            end.max(span.start as usize)
        };
        let content_end = if document.has_end_mark {
            self.end_mark(document.span.end as usize)
        } else {
            span.end as usize
        };
        Region {
            span,
            content_start,
            content_end,
        }
    }

    pub(crate) fn after_start_mark(&self, number: usize) -> usize {
        let region = self.region(number);
        if self.tree.documents().is_empty() {
            // a ... can stand between comments
            let mark = self.last_end_mark(self.text.len());
            return mark.map_or(region.content_start, |mark| line_end(self.text, mark + 3));
        }
        let Some(document) = self
            .tree
            .documents()
            .get(number)
            .filter(|document| document.has_start_mark)
        else {
            return region.content_start;
        };
        let tokens = self.tree.tokens();
        let first = tokens.partition_point(|token| token.span.start < document.span.start);
        let mut rest = tokens.get(first..).unwrap_or_default().iter();
        rest.find(|token| token.kind == TokenKind::DocumentStart)
            .map_or(region.content_start, |token| token.span.end as usize)
    }

    fn end_mark(&self, after: usize) -> usize {
        let tokens = self.tree.tokens();
        let first = tokens.partition_point(|token| (token.span.start as usize) < after);
        let mut rest = tokens.get(first..).unwrap_or_default().iter();
        rest.find(|token| token.kind == TokenKind::DocumentEnd)
            .map_or(self.text.len(), |token| token.span.start as usize)
    }

    /// There can be several `...` between two documents.
    pub(crate) fn last_end_mark(&self, before: usize) -> Option<usize> {
        let tokens = self.tree.tokens();
        let count = tokens.partition_point(|token| (token.span.start as usize) < before);
        let mut earlier = tokens.get(..count).unwrap_or_default().iter().rev();
        let mark = earlier.find(|token| token.kind == TokenKind::DocumentEnd)?;
        Some(mark.span.start as usize)
    }

    pub(crate) fn has_directives(&self, number: usize) -> bool {
        let Some(document) = self.tree.documents().get(number) else {
            return false;
        };
        slice(self.text, document.span.start as usize, self.text.len()).starts_with('%') && document.has_start_mark
    }

    /// In source order.
    pub(crate) fn anchors(&self, document: usize) -> Rc<HashMap<String, Vec<NodeId>>> {
        if let Some(anchors) = self.known.borrow().anchors.get(&document) {
            return Rc::clone(anchors);
        }
        let mut anchors: HashMap<String, Vec<NodeId>> = HashMap::new();
        for id in self.root(document).into_iter().flat_map(|root| self.tree.below(root)) {
            if let Some(name) = self.tree.anchor(id) {
                anchors.entry(name.to_string()).or_default().push(id);
            }
        }
        let anchors = Rc::new(anchors);
        self.known.borrow_mut().anchors.insert(document, Rc::clone(&anchors));
        anchors
    }

    pub(crate) fn indent_step(&self, document: usize) -> usize {
        if let Some(step) = self.known.borrow().indent_steps.get(&document) {
            return *step;
        }
        let step = self.find_indent_step(document);
        self.known.borrow_mut().indent_steps.insert(document, step);
        step
    }

    /// For a piece of a document, which can be too short to see it.
    pub(crate) fn keep_indent_step(&self, document: usize, step: usize) {
        self.known.borrow_mut().indent_steps.insert(document, step);
    }

    /// The answer of `find`, which looks at the whole text only once.
    pub(crate) fn is_like_json(&self, find: impl FnOnce() -> bool) -> bool {
        let known = self.known.borrow().is_like_json;
        known.unwrap_or_else(|| {
            let answer = find();
            self.keep_is_like_json(answer);
            answer
        })
    }

    /// For a piece in brackets, which can look like JSON when the whole text does not.
    pub(crate) fn keep_is_like_json(&self, answer: bool) {
        self.known.borrow_mut().is_like_json = Some(answer);
    }

    fn find_indent_step(&self, document: usize) -> usize {
        let Some(root) = self.root(document) else { return 2 };
        let is_map = |id: NodeId| self.node(id).kind == Kind::Map && self.is_block_collection(id);
        self.tree
            .below(root)
            .filter(|id| is_map(*id))
            .find_map(|id| {
                let around = self.tree.parent(id).filter(|around| is_map(*around))?;
                let step = self.node(id).indent.checked_sub(self.node(around).indent)?;
                (step > 1 && !self.is_key(id)).then_some(step as usize)
            })
            .unwrap_or(2)
    }

    pub(crate) fn has_own_line(&self, entry: &Entry) -> bool {
        is_first_on_line(self.text, entry.start)
    }

    /// Block text at the end of a value includes its line break. This does not.
    pub(crate) fn end_without_break(&self, id: NodeId) -> usize {
        let end = self.end(id);
        let leaf = self.last_leaf(id);
        if !self.is_block_text(leaf) {
            return end;
        }
        let body = slice(self.text, 0, end);
        let body = body.strip_suffix('\n').unwrap_or(body);
        body.strip_suffix('\r')
            .unwrap_or(body)
            .len()
            .max(self.node(leaf).span.start as usize + 1)
    }

    /// What follows a block value follows its last leaf.
    pub(crate) fn last_leaf(&self, id: NodeId) -> NodeId {
        let mut leaf = id;
        while let (true, Some(last)) = (self.is_block_collection(leaf), self.node(leaf).last) {
            leaf = last;
        }
        leaf
    }

    /// True if it ends with a text behind `|+` or `>+`. An empty line below would become a part of it.
    pub(crate) fn keeps_empty_lines(&self, id: NodeId) -> bool {
        let leaf = self.last_leaf(id);
        let start = self.node(leaf).span.start as usize;
        self.is_block_text(leaf) && slice(self.text, start, self.header_end(leaf)).contains('+')
    }
}

/// Tokens that can appear anywhere.
pub(crate) fn is_gap(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Space | TokenKind::Break | TokenKind::Comment | TokenKind::Template | TokenKind::ByteOrderMark
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    #[test]
    fn a_file_with_one_long_line_is_searched_only_once() {
        let text = format!("[{}]", "12345678, ".repeat(300_000));
        let tree = parse(&text).valid().unwrap();
        let start = std::time::Instant::now();
        for _ in 0..5_000 {
            assert_eq!(Places::new(&tree).newline, "\n");
        }
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    }

    #[test]
    fn the_first_line_break_of_a_text_is_used_for_new_lines() {
        for (text, expected) in [
            ("a: 1", "\n"),
            ("a: 1\n", "\n"),
            ("a: 1\r\nb: 2\n", "\r\n"),
            ("a: 1\rb: 2\r\n", "\r"),
            ("", "\n"),
        ] {
            assert_eq!(Places::new(&parse(text)).newline, expected, "{text:?}");
        }
    }

    fn describe(text: &str, path: &str) -> Vec<String> {
        let tree = parse(text).valid().unwrap();
        let places = Places::new(&tree);
        let owner = tree.find(0, &path.parse().unwrap()).unwrap().value;
        let show = |entry: &Entry| {
            let from = entry.mark.unwrap_or(places.start(entry.value));
            format!(
                "{}|{}",
                slice(text, entry.start, from),
                slice(text, from, places.end(entry.value))
            )
        };
        places.entries(owner).iter().map(show).collect()
    }

    #[test]
    fn entries_know_their_marks() {
        assert_eq!(
            describe("a: 1\n? b\n: 2\n? c\n? # x\n: 3\n: 4\n&x d : 5\n", ""),
            ["a:| 1", "? b\n:| 2", "? c|", "? # x\n:| 3", ":| 4", "&x d :| 5"]
        );
        assert_eq!(describe("- 1\n-\n- - 2\n", ""), ["-| 1", "-|", "-| - 2"]);
        assert_eq!(describe("x:\n- 1\n- 2\n", "x"), ["-| 1", "-| 2"]);
        assert_eq!(
            describe("[1, {a: 2}, [3], b: 4, ]", ""),
            ["|1", "|{a: 2}", "|[3]", "|b: 4"]
        );
        assert_eq!(
            describe("{a: 1, \"b\":2, c, ? d, : 3, e: , ? , {}: 1 }", ""),
            ["a:| 1", "\"b\":|2", "c|", "? d|", ":| 3", "e:|", "?|", "{}:| 1"]
        );
        assert_eq!(describe("[[[1]], {{a: 1}: 2}]", "[0]"), ["|[1]"]);
        assert_eq!(describe("[a: 1, ? b : 2, : 3]", "[1]"), ["? b :| 2"]);
        assert_eq!(describe("[a: 1, ? b : 2, : 3]", "[2]"), [":| 3"]);
    }

    fn comments(text: &str, path: &str) -> Vec<String> {
        let tree = parse(text).valid().unwrap();
        let places = Places::new(&tree);
        let owner = tree.find(0, &path.parse().unwrap()).unwrap().value;
        let entries = places.entries(owner);
        let of_entry = |index| {
            let range = places.comment_range(&entries, index);
            let found = places.comments_between(range.start as usize, range.end as usize);
            found
                .iter()
                .map(|comment| places.comment_text(comment))
                .collect::<Vec<_>>()
                .join(" ")
        };
        (0..entries.len()).map(of_entry).collect()
    }

    #[test]
    fn every_comment_belongs_to_one_entry() {
        let text =
            "# 1\na: # 2\n  # 3\n  b: 1 # 4\n  # 5\n\n  # 6\n  c: 2\n   # 7\n# 8\n\n# 9\nd: 3 # 10\n# 11\ne: 4\n# 12\n";
        assert_eq!(
            comments(text, ""),
            ["# 1 # 2 # 3 # 4 # 5 # 6 # 7 # 8", "# 9 # 10", "# 11 # 12"]
        );
        assert_eq!(comments(text, "a"), ["# 2 # 3 # 4 # 5", "# 6 # 7 # 8"]);
        assert_eq!(
            comments("[ # 1\n  a, # 2\n  # 3\n  b # 4\n] # 5\n", ""),
            ["# 1 # 2", "# 3 # 4 # 5"]
        );
        assert_eq!(comments("a: |\n  x\n\n# 1\nb: 1\n", ""), ["", "# 1"]);
        assert_eq!(comments("a: |\n  x\n# 1\n\nb: 1\n", ""), ["# 1", ""]);
    }

    #[test]
    fn documents_have_their_comments() {
        let text = "\u{FEFF}# 0\n---\n# 1\na: 1\n# 2\n--- # 3\nb: 2\n... # 4\n# 5\n%YAML 1.2\n---\nc: 3\n...\n# 6\n";
        let tree = parse(text).valid().unwrap();
        let places = Places::new(&tree);
        let shown: Vec<_> = (0..3)
            .map(|number| {
                let region = places.region(number);
                (
                    slice(text, region.span.start as usize, region.span.end as usize),
                    slice(text, region.content_start, region.content_end),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("# 0\n---\n# 1\na: 1\n# 2\n", "\n# 1\na: 1\n# 2\n"),
                ("--- # 3\nb: 2\n... # 4", " # 3\nb: 2\n"),
                ("\n# 5\n%YAML 1.2\n---\nc: 3\n...\n# 6\n", "%YAML 1.2\n---\nc: 3\n"),
            ]
        );
        let text = "a: 1\n...\n# 1\n... # 2\n# 3\nb: 1\n";
        let tree = parse(text).valid().unwrap();
        let second = Places::new(&tree).region(1);
        assert_eq!(slice(text, second.content_start, second.content_end), "\n# 3\nb: 1\n");
    }
}
