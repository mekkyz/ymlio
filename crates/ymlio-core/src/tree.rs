//! A parsed text: its tokens, nodes, comments and documents, each with its place.

use crate::anchors::Anchors;
use crate::problem::Problem;
use crate::text::{Lines, Place, Span, line_start};
use std::num::NonZeroU32;
use std::ops::{Index, IndexMut};
use std::sync::OnceLock;

/// What a token is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TokenKind {
    /// Spaces and tabs.
    Space,
    /// One line break.
    Break,
    /// A comment from its `#` to the end of the line.
    Comment,
    /// Template actions that are no part of a value, and branches that are not read.
    Template,
    /// The mark at the start of some files from Windows.
    ByteOrderMark,
    /// A line with `%`.
    Directive,
    /// `---`
    DocumentStart,
    /// `...`
    DocumentEnd,
    /// `-` before an item.
    Dash,
    /// `?` before a key.
    Question,
    /// `:` after a key.
    Colon,
    /// `,`
    Comma,
    /// `[`
    OpenList,
    /// `]`
    CloseList,
    /// `{`
    OpenMap,
    /// `}`
    CloseMap,
    /// An anchor with its `&`.
    Anchor,
    /// A tag with its `!`.
    Tag,
    /// An alias with its `*`.
    Alias,
    /// Text without quotes.
    Plain,
    /// Text in single quotes.
    Single,
    /// Text in double quotes.
    Double,
    /// `|` or `>` with the marks after it.
    BlockHeader,
    /// The lines below `|` or `>`.
    BlockText,
    /// Text that was skipped after a mistake.
    Unread,
}

/// A piece of the text. Every byte belongs to exactly one token.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Token {
    /// What it is.
    pub kind: TokenKind,
    /// Where it is.
    pub span: Span,
}

/// What a node is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    /// Keys with values.
    Map,
    /// Items in their order.
    List,
    /// A single value.
    Scalar,
    /// A value that is written somewhere else.
    Alias,
}

/// How a node is written.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Style {
    /// A map or a list by indentation.
    Block,
    /// A map or a list in brackets.
    Flow,
    /// Text without quotes, aliases too.
    Plain,
    /// Text in single quotes.
    Single,
    /// Text in double quotes.
    Double,
    /// Text below `|`.
    Literal,
    /// Text below `>`.
    Folded,
    /// No text at all, read as null.
    Empty,
}

/// The number of a node in its [`Tree`].
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct NodeId(NonZeroU32);

/// A value, a key or an alias.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Node {
    /// What it is.
    pub kind: Kind,
    /// How it is written.
    pub style: Style,
    /// The content without anchor and tag.
    pub span: Span,
    /// Where it starts together with its anchor and its tag.
    pub outer_start: u32,
    /// The anchor with its `&`.
    pub anchor: Option<Span>,
    /// The tag with its `!`.
    pub tag: Option<Span>,
    /// The column of a block map or list, or of the text below `|` and `>`, counted from 0.
    pub indent: u32,
    /// Where the text below `|` and `>` starts.
    pub text_start: u32,
    /// A template action is in the value or stands in its place.
    pub has_action: bool,
    /// A pair in a list without braces, such as `[a: 1]`.
    pub is_bare: bool,
    /// The number of the document, the first one is 0.
    pub document: u32,
    pub(crate) parent: Option<NodeId>,
    pub(crate) first: Option<NodeId>,
    pub(crate) last: Option<NodeId>,
    pub(crate) next: Option<NodeId>,
}

impl Node {
    /// The content together with its anchor and its tag.
    pub fn outer(&self) -> Span {
        Span {
            start: self.outer_start,
            end: self.span.end,
        }
    }

    /// True for a map or a list.
    pub fn is_collection(&self) -> bool {
        matches!(self.kind, Kind::Map | Kind::List)
    }

    /// True for a single value without quotes, `|` or a tag. Only such a value can be something else than text.
    pub fn is_plain(&self) -> bool {
        self.kind == Kind::Scalar && matches!(self.style, Style::Plain | Style::Empty) && self.tag.is_none()
    }
}

/// A `%TAG` line.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TagPrefix {
    /// The short form, such as `!e!`.
    pub handle: String,
    /// What it stands for.
    pub prefix: String,
}

/// One document of a stream.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Document {
    /// From its first `%` line, its `---` or its value to the end of its value.
    pub span: Span,
    /// It starts with `---`.
    pub has_start_mark: bool,
    /// It ends with `...`.
    pub has_end_mark: bool,
    /// The value. It is only missing after a mistake in the text.
    pub root: Option<NodeId>,
    /// Its `%TAG` lines.
    pub tag_prefixes: Vec<TagPrefix>,
}

/// A comment with its `#`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Comment {
    /// Where it is, without the line break.
    pub span: Span,
    /// Nothing but blanks is before it on its line.
    pub has_own_line: bool,
}

/// One step of a walk.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Visit {
    /// A node, before everything in it.
    Enter(NodeId),
    /// A map or a list, after everything in it.
    Leave(NodeId),
}

/// All nodes of a text, in the order of their starts.
#[derive(Clone, Debug, Default)]
pub(crate) struct Nodes(Vec<Node>);

impl Nodes {
    pub(crate) fn with_capacity(capacity: usize) -> Nodes {
        Nodes(Vec::with_capacity(capacity))
    }

    pub(crate) fn add(&mut self, node: Node) -> NodeId {
        self.0.push(node);
        // a node needs at least one byte or a mark next to it, and a text has less than 4 GB
        NodeId(
            u32::try_from(self.0.len())
                .ok()
                .and_then(NonZeroU32::new)
                .unwrap_or(NonZeroU32::MAX),
        )
    }
}

impl Index<NodeId> for Nodes {
    type Output = Node;

    #[expect(
        clippy::indexing_slicing,
        reason = "only Nodes::add makes a NodeId, after it has added the node"
    )]
    fn index(&self, id: NodeId) -> &Node {
        &self.0[id.0.get() as usize - 1]
    }
}

impl IndexMut<NodeId> for Nodes {
    #[expect(
        clippy::indexing_slicing,
        reason = "only Nodes::add makes a NodeId, after it has added the node"
    )]
    fn index_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.0[id.0.get() as usize - 1]
    }
}

/// A parsed text. Nothing of the text is lost, not even after a mistake.
#[derive(Clone, Debug)]
pub struct Tree<'text> {
    pub(crate) text: &'text str,
    pub(crate) tokens: Vec<Token>,
    pub(crate) nodes: Nodes,
    pub(crate) documents: Vec<Document>,
    pub(crate) problems: Vec<Problem>,
    pub(crate) remarks: Vec<Problem>,
    pub(crate) is_template: bool,
    pub(crate) lines: OnceLock<Lines>,
    pub(crate) anchors: OnceLock<Anchors>,
}

impl<'text> Tree<'text> {
    /// The whole text.
    pub fn text(&self) -> &'text str {
        self.text
    }

    /// All tokens in their order.
    pub fn tokens(&self) -> &[Token] {
        &self.tokens
    }

    /// All documents in their order.
    pub fn documents(&self) -> &[Document] {
        &self.documents
    }

    /// The mistakes in the text. If there is one, the nodes after it may be incomplete.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// Text that is read here, but not by the rules of YAML 1.2.2 or not by every program.
    pub fn remarks(&self) -> &[Problem] {
        &self.remarks
    }

    /// True if the text was read as a template, see [`Templates`](crate::Templates).
    pub fn is_template(&self) -> bool {
        self.is_template
    }

    /// The tree itself, or its first mistake.
    pub fn valid(self) -> crate::Result<Self> {
        match self.problems.first() {
            Some(problem) => Err(problem.clone()),
            None => Ok(self),
        }
    }

    /// Line and column of a place.
    pub fn place(&self, at: u32) -> Place {
        self.lines
            .get_or_init(|| Lines::new(self.text))
            .place(self.text, at as usize)
    }

    /// A piece of the text, empty if it is not inside.
    pub fn raw(&self, span: Span) -> &'text str {
        self.text.get(span.range()).unwrap_or_default()
    }

    /// A node of this tree.
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    /// The map or the list around a node.
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }

    /// The items of a list, or the keys and values of a map in turn.
    pub fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.nodes[id].first, |child| self.nodes[*child].next)
    }

    /// The keys of a map with their values, nothing for other nodes.
    pub fn entries(&self, id: NodeId) -> impl Iterator<Item = (NodeId, NodeId)> + '_ {
        let mut children = self.children(id);
        let is_map = self.nodes[id].kind == Kind::Map;
        std::iter::from_fn(move || {
            if is_map {
                Some((children.next()?, children.next()?))
            } else {
                None
            }
        })
    }

    /// A node and everything below it, without recursion.
    pub fn walk(&self, root: NodeId) -> Walk<'_, 'text> {
        Walk {
            tree: self,
            root,
            next: Some(Visit::Enter(root)),
        }
    }

    /// A node and everything below it, in the order of the text.
    pub fn below(&self, root: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.walk(root).filter_map(|visit| match visit {
            Visit::Enter(id) => Some(id),
            Visit::Leave(_) => None,
        })
    }

    /// All comments in their order.
    pub fn comments(&self) -> impl Iterator<Item = Comment> + '_ {
        self.tokens
            .iter()
            .filter(|token| token.kind == TokenKind::Comment)
            .map(|token| {
                let start = token.span.start as usize;
                let before = self.text.get(line_start(self.text, start)..start).unwrap_or_default();
                let has_own_line = before
                    .trim_start_matches('\u{FEFF}')
                    .bytes()
                    .all(|byte| matches!(byte, b' ' | b'\t'));
                Comment {
                    span: token.span,
                    has_own_line,
                }
            })
    }

    /// Which alias leads to which anchor.
    pub fn anchors(&self) -> &Anchors {
        self.anchors.get_or_init(|| Anchors::find(self))
    }

    /// True if every byte is in exactly one token, in order. The parser promises this for every text.
    pub fn is_covered(&self) -> bool {
        let mut at = 0;
        for token in &self.tokens {
            if token.span.start != at || token.span.is_empty() {
                return false;
            }
            at = token.span.end;
        }
        at as usize == self.text.len()
    }
}

/// The steps of [`Tree::walk`].
#[derive(Clone, Debug)]
pub struct Walk<'tree, 'text> {
    tree: &'tree Tree<'text>,
    root: NodeId,
    next: Option<Visit>,
}

impl Walk<'_, '_> {
    /// Leaves everything out that is in the node that was entered last.
    pub(crate) fn leave_out(&mut self, id: NodeId) {
        let node = self.tree.node(id);
        self.next = if id == self.root {
            None
        } else {
            node.next.map(Visit::Enter).or(node.parent.map(Visit::Leave))
        };
    }
}

impl Iterator for Walk<'_, '_> {
    type Item = Visit;

    fn next(&mut self) -> Option<Visit> {
        let now = self.next?;
        let (Visit::Enter(id) | Visit::Leave(id)) = now;
        let node = self.tree.node(id);
        self.next = match now {
            Visit::Enter(_) if node.is_collection() => Some(node.first.map_or(Visit::Leave(id), Visit::Enter)),
            _ if id == self.root => None,
            _ => node.next.map(Visit::Enter).or(node.parent.map(Visit::Leave)),
        };
        Some(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    #[test]
    fn a_walk_enters_and_leaves_in_the_order_of_the_text() {
        let tree = parse("a: [1, {}]\nb:\n  - c\n").valid().unwrap();
        let root = tree.documents()[0].root.unwrap();
        let steps: Vec<String> = tree
            .walk(root)
            .map(|visit| match visit {
                Visit::Enter(id) if tree.node(id).is_collection() => format!("{:?}(", tree.node(id).kind),
                Visit::Enter(id) => tree.value(id).into_owned(),
                Visit::Leave(_) => ")".into(),
            })
            .collect();
        assert_eq!(steps.join(" "), "Map( a List( 1 Map( ) ) b List( c ) )");
        assert_eq!(tree.below(root).count(), 8);
        let (_, list) = tree.entries(root).nth(1).unwrap();
        assert_eq!(tree.walk(list).count(), 3, "a walk stays below its root");
        assert_eq!(tree.entries(list).count(), 0, "a list has no keys");
        assert_eq!(tree.parent(list), Some(root));
    }

    #[test]
    fn comments_know_whether_the_line_is_their_own() {
        let tree = parse("\u{FEFF}# one\na: 1 # two\r\n\t# three\r  # four");
        let found: Vec<_> = tree
            .comments()
            .map(|comment| (tree.raw(comment.span), comment.has_own_line))
            .collect();
        assert_eq!(
            found,
            [("# one", true), ("# two", false), ("# three", true), ("# four", true)]
        );
    }

    #[test]
    fn a_piece_outside_of_the_text_is_empty() {
        let tree = parse("ä: 1");
        assert_eq!(
            (
                tree.raw(Span::new(0, 2)),
                tree.raw(Span::new(1, 2)),
                tree.raw(Span::new(2, 99))
            ),
            ("ä", "", "")
        );
    }
}
