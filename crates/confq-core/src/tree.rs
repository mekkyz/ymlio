//! The parsed text: tokens, nodes, comments and documents with their positions.

use crate::anchors::Anchors;
use crate::find::{LargeLists, LargeMaps};
use crate::lines::{first_break, line_end, slice};
use crate::parser::{Json, parse_as, parse_part};
use crate::problem::Problem;
use crate::settings::{Settings, parse_settings};
use crate::text::{Lines, Place, Span};
use crate::toml::{Dialect, Hcl, Layout};
use std::num::NonZeroU32;
use std::ops::{Index, IndexMut};
use std::sync::OnceLock;

/// The kind of a token.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TokenKind {
    /// Spaces and tabs.
    Space,
    /// One line break.
    Break,
    /// A comment up to the end of the line.
    Comment,
    /// Template actions outside of values, and branches that are not read.
    Template,
    /// The byte order mark.
    ByteOrderMark,
    /// A `%` line.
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
    /// `=` after a key in TOML.
    Equals,
    /// `.` between two keys in TOML.
    Dot,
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
    /// An unquoted scalar.
    Plain,
    /// A single-quoted scalar.
    Single,
    /// A double-quoted scalar.
    Double,
    /// `|` or `>` with its indicators.
    BlockHeader,
    /// The lines below `|` or `>`.
    BlockText,
    /// Text that was skipped after a mistake.
    Unread,
}

/// A token. Every byte of the text belongs to exactly one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Token {
    /// Its kind.
    pub kind: TokenKind,
    /// Its position.
    pub span: Span,
}

/// The kind of a node.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    /// A map.
    Map,
    /// A list.
    List,
    /// A single value.
    Scalar,
    /// A reference to an anchor.
    Alias,
}

/// How a node is written.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Style {
    /// An indented map or list.
    Block,
    /// A map or a list in brackets.
    Flow,
    /// An unquoted scalar or an alias.
    Plain,
    /// A single-quoted scalar.
    Single,
    /// A double-quoted scalar.
    Double,
    /// Block text after `|`.
    Literal,
    /// Block text after `>`.
    Folded,
    /// No text at all, read as null.
    Empty,
}

/// Identifies a node in its [`Tree`].
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct NodeId(NonZeroU32);

/// A value, a key or an alias.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Node {
    /// Its kind.
    pub kind: Kind,
    /// How it is written.
    pub style: Style,
    /// The content without anchor and tag.
    pub span: Span,
    /// The start including anchor and tag.
    pub outer_start: u32,
    /// The anchor with its `&`.
    pub anchor: Option<Span>,
    /// The tag with its `!`.
    pub tag: Option<Span>,
    /// The column of a block collection, or of the text below `|` and `>`, counted from 0.
    pub indent: u32,
    /// The start of the text below `|` and `>`.
    pub text_start: u32,
    /// A template action is part of the value or stands in for it.
    pub has_action: bool,
    /// A pair without braces in a flow list, such as `[a: 1]`.
    pub is_bare: bool,
    /// The document, counted from 0.
    pub document: u32,
    pub(crate) parent: Option<NodeId>,
    pub(crate) first: Option<NodeId>,
    pub(crate) last: Option<NodeId>,
    pub(crate) next: Option<NodeId>,
}

impl Node {
    /// The content including anchor and tag.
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

    /// True for an unquoted scalar without a tag. Only these can be read as something other than text.
    pub fn is_plain(&self) -> bool {
        self.kind == Kind::Scalar && matches!(self.style, Style::Plain | Style::Empty) && self.tag.is_none()
    }
}

/// A `%TAG` line.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TagPrefix {
    /// The short form, such as `!e!`.
    pub handle: String,
    /// The prefix that it is short for.
    pub prefix: String,
}

/// A document of a stream.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Document {
    /// From its first `%` line, its `---` or its value to the end of its value.
    pub span: Span,
    /// True if it starts with `---`.
    pub has_start_mark: bool,
    /// True if it ends with `...`.
    pub has_end_mark: bool,
    /// The value, only missing after a mistake.
    pub root: Option<NodeId>,
    /// Its `%TAG` lines.
    pub tag_prefixes: Vec<TagPrefix>,
}

/// A comment.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Comment {
    /// Its position, without the line break.
    pub span: Span,
    /// Only blanks come before it on its line, or in JSON an entry follows it there.
    pub has_own_line: bool,
}

/// What a text was read as.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Syntax {
    Yaml,
    Template,
    /// Also with comments and a comma behind the last entry.
    Json,
    /// With single quotes, keys without quotes or numbers such as `0xFF`.
    Json5,
    /// A value on each line, without comments.
    JsonLines,
    Toml,
    Hcl(Hcl),
    /// `NAME=value` on each line.
    Settings(Settings),
}

impl Syntax {
    pub(crate) fn is_json(self) -> bool {
        matches!(self, Syntax::Json | Syntax::Json5 | Syntax::JsonLines)
    }
}

/// A step of a walk.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Visit {
    /// Before the children of a node.
    Enter(NodeId),
    /// After the children of a map or a list.
    Leave(NodeId),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Nodes(Vec<Node>);

impl Nodes {
    pub(crate) fn with_capacity(capacity: usize) -> Nodes {
        Nodes(Vec::with_capacity(capacity))
    }

    pub(crate) fn add(&mut self, node: Node) -> NodeId {
        self.0.push(node);
        // a node needs a byte or a mark of its own, and a text has less than 4 GB
        NodeId(
            u32::try_from(self.0.len())
                .ok()
                .and_then(NonZeroU32::new)
                .unwrap_or(NonZeroU32::MAX),
        )
    }
}

impl Nodes {
    fn contains(&self, id: NodeId) -> bool {
        id.0.get() as usize <= self.0.len()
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

/// A parsed text. Nothing is lost, not even after a mistake.
#[derive(Clone, Debug)]
pub struct Tree<'text> {
    pub(crate) text: &'text str,
    pub(crate) tokens: Vec<Token>,
    pub(crate) nodes: Nodes,
    pub(crate) documents: Vec<Document>,
    pub(crate) problems: Vec<Problem>,
    pub(crate) remarks: Vec<Problem>,
    pub(crate) syntax: Syntax,
    pub(crate) json: Json,
    /// Only for TOML.
    pub(crate) toml: Option<Layout>,
    pub(crate) lines: OnceLock<Lines>,
    pub(crate) anchors: OnceLock<Anchors>,
    pub(crate) comments: OnceLock<Vec<Comment>>,
    pub(crate) large_maps: OnceLock<LargeMaps>,
    pub(crate) large_lists: OnceLock<LargeLists>,
    pub(crate) first_line_end: OnceLock<usize>,
    pub(crate) is_quiet: bool,
}

impl<'text> Tree<'text> {
    /// The whole text.
    pub fn text(&self) -> &'text str {
        self.text
    }

    /// All tokens in source order.
    pub fn tokens(&self) -> &[Token] {
        &self.tokens
    }

    /// All documents in source order.
    pub fn documents(&self) -> &[Document] {
        &self.documents
    }

    /// The mistakes in the text. Nodes after the first one can be incomplete.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// What we accept although YAML 1.2.2 or some programs do not, at most 100 remarks.
    pub fn remarks(&self) -> &[Problem] {
        &self.remarks
    }

    /// True if the text was read as a template, see [`Templates`](crate::Templates).
    pub fn is_template(&self) -> bool {
        self.syntax == Syntax::Template
    }

    /// True if the text was read as JSON, see [`Json`].
    pub fn is_json(&self) -> bool {
        self.syntax.is_json()
    }

    /// True if the text was read as JSON with a value on each line.
    pub fn is_json_lines(&self) -> bool {
        self.syntax == Syntax::JsonLines
    }

    /// Reads another version of the same file.
    pub fn read_again<'other>(&self, text: &'other str) -> Tree<'other> {
        let tree = match self.syntax {
            Syntax::Toml => Dialect::Toml.parse(text),
            Syntax::Hcl(hcl) => Dialect::Hcl(hcl).parse(text),
            Syntax::Settings(settings) => parse_settings(text, settings),
            Syntax::Yaml | Syntax::Template | Syntax::Json | Syntax::Json5 | Syntax::JsonLines => {
                parse_as(text, self.json)
            }
        };
        Tree {
            is_quiet: self.is_quiet,
            ..tree
        }
    }

    /// Reads a `.json` file that was split off from this JSON text. It can also be a single word.
    pub fn read_part<'other>(&self, text: &'other str) -> Tree<'other> {
        let is_json5 = self.syntax == Syntax::Json5 || self.json == Json::Json5;
        let syntax = if is_json5 { Syntax::Json5 } else { Syntax::Json };
        parse_part(text, syntax, self.json)
    }

    /// What the name of the file said about JSON in it.
    pub fn json(&self) -> Json {
        self.json
    }

    /// The tree, or its first mistake as an error.
    pub fn valid(self) -> crate::Result<Self> {
        self.check()?;
        Ok(self)
    }

    pub(crate) fn check(&self) -> crate::Result<()> {
        match self.problems.first() {
            Some(problem) => Err(problem.clone()),
            None => Ok(()),
        }
    }

    pub(crate) fn roots(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.documents.iter().filter_map(|document| document.root)
    }

    pub(crate) fn first_root(&self) -> Option<NodeId> {
        self.documents.first()?.root
    }

    /// The line and column of an offset.
    pub fn place(&self, at: u32) -> Place {
        self.lines
            .get_or_init(|| Lines::new(self.text))
            .place(self.text, at as usize)
    }

    /// Only the line of an offset. The column takes long if everything is on one line.
    pub fn line(&self, at: u32) -> usize {
        self.lines.get_or_init(|| Lines::new(self.text)).line(at as usize)
    }

    /// The first line break, or `\n` without one. A whole file can be one long line, so it is searched only once.
    pub(crate) fn first_break(&self) -> &'text str {
        let end = *self.first_line_end.get_or_init(|| line_end(self.text, 0));
        first_break(slice(self.text, end, self.text.len()))
    }

    /// The comment behind an offset on the same line.
    pub fn comment_behind(&self, at: usize) -> Option<&'text str> {
        let comments = self.all_comments();
        let next = comments.partition_point(|comment| (comment.span.start as usize) < at);
        let span = comments.get(next)?.span;
        let is_near = self.line(span.start) == self.line(u32::try_from(at).ok()?);
        is_near.then(|| self.raw(span))
    }

    pub(crate) fn place_of(&self, id: NodeId) -> Place {
        self.place(self.node(id).span.start)
    }

    /// The source of a span, empty if the span is invalid.
    pub fn raw(&self, span: Span) -> &'text str {
        self.text.get(span.range()).unwrap_or_default()
    }

    /// A node of this tree.
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    pub(crate) fn has_node(&self, id: NodeId) -> bool {
        self.nodes.contains(id)
    }

    /// The map or list that contains a node.
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }

    /// The items of a list, or alternating keys and values of a map.
    pub fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.nodes[id].first, |child| self.nodes[*child].next)
    }

    /// The entries of a map, empty for other nodes.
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

    /// Walks a node and everything below it without recursion.
    pub fn walk(&self, root: NodeId) -> Walk<'_, 'text> {
        Walk {
            tree: self,
            root,
            next: Some(Visit::Enter(root)),
        }
    }

    /// A node and everything below it in source order.
    pub fn below(&self, root: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.walk(root).filter_map(|visit| match visit {
            Visit::Enter(id) => Some(id),
            Visit::Leave(_) => None,
        })
    }

    pub(crate) fn aliases_below(&self, root: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.below(root).filter(|id| self.node(*id).kind == Kind::Alias)
    }

    /// All comments in source order.
    pub fn comments(&self) -> impl Iterator<Item = Comment> + '_ {
        let mut comments: Vec<Comment> = Vec::new();
        // only blanks so far on this line
        let mut is_line_blank = true;
        let mut is_behind_mark = false;
        // the first comment for which it is not known yet if an entry follows it on its line
        let mut open = None;
        for token in &self.tokens {
            match token.kind {
                TokenKind::Comment => {
                    if is_behind_mark && open.is_none() {
                        open = Some(comments.len());
                    }
                    comments.push(Comment {
                        span: token.span,
                        has_own_line: is_line_blank,
                    });
                    continue;
                }
                TokenKind::Space => continue,
                TokenKind::ByteOrderMark => continue,
                _ => {}
            }
            let is_entry = !matches!(
                token.kind,
                TokenKind::Break | TokenKind::Comma | TokenKind::Colon | TokenKind::CloseMap | TokenKind::CloseList
            );
            let waiting = open.take().filter(|_| is_entry && self.is_json());
            for comment in waiting
                .and_then(|first| comments.get_mut(first..))
                .into_iter()
                .flatten()
            {
                comment.has_own_line = true;
            }
            is_behind_mark = matches!(token.kind, TokenKind::Comma | TokenKind::OpenMap | TokenKind::OpenList);
            is_line_blank = self.raw(token.span).ends_with(['\n', '\r']);
        }
        comments.into_iter()
    }

    pub(crate) fn all_comments(&self) -> &[Comment] {
        self.comments.get_or_init(|| self.comments().collect())
    }

    /// All comments without trailing blanks.
    pub(crate) fn comment_texts(&self) -> impl Iterator<Item = &'text str> + '_ {
        self.comments()
            .map(|comment| self.raw(comment.span).trim_end_matches([' ', '\t']))
    }

    /// The commas behind the last entry of a map or a list in brackets.
    pub(crate) fn last_commas(&self) -> Vec<Span> {
        let (mut comma, mut found) = (None, Vec::new());
        for token in &self.tokens {
            match token.kind {
                TokenKind::Comma => comma = Some(token.span),
                TokenKind::Space | TokenKind::Break | TokenKind::Comment => {}
                TokenKind::CloseMap | TokenKind::CloseList => found.extend(comma.take()),
                _ => comma = None,
            }
        }
        found
    }

    /// The anchors and aliases of the text.
    pub fn anchors(&self) -> &Anchors {
        self.anchors.get_or_init(|| Anchors::find(self))
    }

    /// True if the tokens cover every byte in order. The parser guarantees it.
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

/// The iterator of [`Tree::walk`].
#[derive(Clone, Debug)]
pub struct Walk<'tree, 'text> {
    tree: &'tree Tree<'text>,
    root: NodeId,
    next: Option<Visit>,
}

impl Walk<'_, '_> {
    /// Skips the children of the node that was entered last.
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
