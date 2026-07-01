//! Reads a text with the second parser, as nodes with their lines.

use super::Doubt;
use crate::reader::has_old_break;
use granit_parser::{Event, Parser, ScalarStyle, StructureStyle};
use std::collections::HashMap;

/// More levels than this are not judged.
pub(super) const DEEPEST: usize = 100;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum LineKind {
    Blank,
    Comment,
    /// `---`, `...` or a line with `%`, which belongs to the entry below it.
    Mark,
    Content,
}

/// The blank lines at the end of a block text belong to its value.
fn has_blank_end(value: &str) -> bool {
    let last = value.strip_suffix('\n').unwrap_or(value);
    !value.is_empty() && last.rsplit('\n').next().is_some_and(|line| line.trim().is_empty())
}

/// What stands around the lines, because these are compared without their ends.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Shape {
    has_byte_order_mark: bool,
    has_last_break: bool,
    has_carriage_returns: bool,
}

impl Shape {
    /// The shape after a merge, by the first law. With two answers, both sides cannot have changed it in different ways.
    pub(super) fn merged([base, ours, theirs]: [Shape; 3]) -> Shape {
        let changed = |part: fn(&Shape) -> bool| {
            let (base, ours, theirs) = (part(&base), part(&ours), part(&theirs));
            if ours == base { theirs } else { ours }
        };
        Shape {
            has_byte_order_mark: changed(|shape| shape.has_byte_order_mark),
            has_last_break: changed(|shape| shape.has_last_break),
            has_carriage_returns: changed(|shape| shape.has_carriage_returns),
        }
    }
}

#[derive(Debug)]
pub(super) enum Content {
    Text {
        value: String,
        is_plain: bool,
    },
    List(Vec<usize>),
    Map(Vec<usize>),
    Alias {
        name: String,
        /// The node that it stands for.
        target: usize,
    },
}

#[derive(Debug)]
pub(super) struct Node {
    pub(super) content: Content,
    pub(super) tag: Option<String>,
    pub(super) is_block: bool,
    /// Counted from 0, without anchor and tag.
    pub(super) line: usize,
    pub(super) last_line: usize,
}

#[derive(Debug)]
pub(super) struct Root {
    pub(super) node: usize,
    /// The first line with a `---` or with data.
    pub(super) line: usize,
}

#[derive(Debug)]
pub(super) struct Source<'text> {
    pub(super) lines: Vec<&'text str>,
    pub(super) kinds: Vec<LineKind>,
    pub(super) nodes: Vec<Node>,
    pub(super) roots: Vec<Root>,
    pub(super) shape: Shape,
    /// The anchors that are there twice in a document, with both lines.
    pub(super) double_anchors: Vec<(String, [usize; 2])>,
}

impl<'text> Source<'text> {
    pub(super) fn read(text: &'text str) -> Result<Source<'text>, Doubt> {
        let without_mark = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        let without_returns = without_mark.replace("\r\n", "\n");
        if without_returns.contains(['\0', '\r']) || has_old_break(text) {
            return Err(Doubt::new("it has line breaks that programs read differently"));
        }
        let has_carriage_returns = without_returns.len() != without_mark.len();
        let breaks = without_mark.matches('\n').count();
        if has_carriage_returns && breaks != without_mark.len() - without_returns.len() {
            return Err(Doubt::new("it has two kinds of line breaks"));
        }
        let mut source = Source {
            lines: without_mark.lines().collect(),
            kinds: Vec::new(),
            nodes: Vec::new(),
            roots: Vec::new(),
            shape: Shape {
                has_byte_order_mark: without_mark.len() != text.len(),
                has_last_break: text.ends_with('\n'),
                has_carriage_returns,
            },
            double_anchors: Vec::new(),
        };
        let is_blank = |line: &&str| line.trim_matches([' ', '\t']).is_empty();
        let kind = |line| {
            if is_blank(line) {
                LineKind::Blank
            } else {
                LineKind::Content
            }
        };
        source.kinds = source.lines.iter().map(kind).collect();
        source.parse(without_mark)?;
        Ok(source)
    }

    /// The lines that set the version, which decides what `yes` and `010` are.
    pub(super) fn versions(&self) -> Vec<&'text str> {
        let marks = self
            .lines
            .iter()
            .zip(&self.kinds)
            .filter(|(_, kind)| **kind == LineKind::Mark);
        marks
            .map(|(line, _)| *line)
            .filter(|line| line.starts_with("%YAML"))
            .collect()
    }

    pub(super) fn has_aliases(&self) -> bool {
        self.nodes
            .iter()
            .any(|node| matches!(node.content, Content::Alias { .. }))
    }

    pub(super) fn node(&self, number: usize) -> Option<&Node> {
        self.nodes.get(number)
    }

    pub(super) fn line(&self, number: usize) -> &'text str {
        self.lines.get(number).copied().unwrap_or_default()
    }

    pub(super) fn kind(&self, line: usize) -> LineKind {
        self.kinds.get(line).copied().unwrap_or(LineKind::Blank)
    }

    fn set_kind(&mut self, line: usize, kind: LineKind) {
        if let Some(old) = self.kinds.get_mut(line) {
            *old = kind;
        }
    }

    fn parse(&mut self, text: &str) -> Result<(), Doubt> {
        let options = granit_parser::options! {
            strict_indentation: false,
            emit_anchor_events: true,
            emit_comments: true,
            max_buffered_comment_events: usize::MAX,
            block_scalar_eof_without_line_feed: true,
            flow_nesting_limit: DEEPEST,
            block_nesting_limit: DEEPEST,
        };
        let mut open: Vec<usize> = Vec::new();
        let mut anchors: HashMap<usize, usize> = HashMap::new();
        let mut anchor_names: HashMap<usize, String> = HashMap::new();
        let mut names: HashMap<String, usize> = HashMap::new();
        // directives can only stand at the start of the file and behind `...`
        let mut can_have_directives = true;
        let mut end_of_last = 0;
        for next in Parser::new_from_str_with_options(text, options) {
            let (event, span) =
                next.map_err(|error| Doubt::new(format!("line {} cannot be read", error.marker().line())))?;
            let line = span.start.line().saturating_sub(1);
            let tag = event.tag().map(ToString::to_string);
            let (content, is_block, anchor) = match event {
                Event::Comment { .. } => {
                    if self.line(line).trim_start_matches([' ', '\t']).starts_with('#') {
                        self.set_kind(line, LineKind::Comment);
                    }
                    continue;
                }
                Event::DocumentStart { explicit, .. } => {
                    names.clear();
                    if explicit {
                        self.set_kind(line, LineKind::Mark);
                        self.mark_directives(line, can_have_directives);
                    }
                    self.roots.push(Root {
                        node: self.nodes.len(),
                        line: if explicit { line } else { end_of_last },
                    });
                    continue;
                }
                Event::DocumentEnd { .. } => {
                    can_have_directives = span.start.index() != span.end.index();
                    if can_have_directives {
                        self.set_kind(line, LineKind::Mark);
                        end_of_last = line + 1;
                    }
                    continue;
                }
                Event::Anchor { anchor_id, name, .. } => {
                    anchors.insert(anchor_id, self.nodes.len().saturating_sub(1));
                    anchor_names.insert(anchor_id, name.to_string());
                    if let Some(first) = names.insert(name.to_string(), line) {
                        self.double_anchors.push((name.to_string(), [first, line]));
                    }
                    continue;
                }
                Event::SequenceEnd { .. } | Event::MappingEnd { .. } => {
                    open.pop();
                    continue;
                }
                Event::Alias { anchor_id, .. } => {
                    let unknown = || Doubt::new(format!("line {} has an alias without its anchor", line + 1));
                    let target = anchors.get(&anchor_id).copied().ok_or_else(unknown)?;
                    let name = anchor_names.get(&anchor_id).cloned().unwrap_or_default();
                    (Content::Alias { name, target }, false, 0)
                }
                Event::Scalar {
                    value,
                    style,
                    anchor_id,
                    ..
                } => {
                    let is_block = matches!(style, ScalarStyle::Literal { .. } | ScalarStyle::Folded { .. });
                    let is_plain = matches!(style, ScalarStyle::Plain { .. });
                    let value = match style {
                        ScalarStyle::Plain { implicit: true, .. } => String::new(),
                        _ => value.into_owned(),
                    };
                    if is_block && has_blank_end(&value) {
                        for line in line..span.end.line().saturating_sub(1) {
                            self.set_kind(line, LineKind::Content);
                        }
                    }
                    (Content::Text { value, is_plain }, is_block, anchor_id)
                }
                Event::SequenceStart { style, anchor_id, .. } => {
                    (Content::List(Vec::new()), style == StructureStyle::Block, anchor_id)
                }
                Event::MappingStart { style, anchor_id, .. } => {
                    (Content::Map(Vec::new()), style == StructureStyle::Block, anchor_id)
                }
                _ => continue,
            };
            let number = self.nodes.len();
            if let Some(Content::List(below) | Content::Map(below)) = open
                .last()
                .and_then(|parent| self.nodes.get_mut(*parent))
                .map(|node| &mut node.content)
            {
                below.push(number);
            }
            if anchor != 0 {
                anchors.insert(anchor, number);
            }
            if matches!(content, Content::List(_) | Content::Map(_)) {
                open.push(number);
            }
            self.nodes.push(Node {
                content,
                tag,
                is_block,
                line,
                last_line: span.end.line().saturating_sub(1),
            });
        }
        // only now all comments are known
        for number in 0..self.roots.len() {
            let from = self.roots.get(number).map_or(0, |root| root.line);
            let is_other = |line: &usize| matches!(self.kind(*line), LineKind::Mark | LineKind::Content);
            let first = (from..self.lines.len()).find(is_other).unwrap_or(self.lines.len());
            if let Some(root) = self.roots.get_mut(number) {
                root.line = first;
            }
        }
        Ok(())
    }

    /// The lines with `%` above the `---` in this line.
    fn mark_directives(&mut self, start: usize, can_have_directives: bool) {
        for line in (0..start).rev().take_while(|_| can_have_directives) {
            let text = self.line(line);
            if text.starts_with('%') {
                self.set_kind(line, LineKind::Mark);
            } else if self.kind(line) != LineKind::Blank && !text.trim_start().starts_with('#') {
                break;
            }
        }
    }
}
