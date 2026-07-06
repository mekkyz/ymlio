//! The parser. It has its own stack, so deep nesting cannot overflow.

mod block;
mod branches;
mod characters;
mod documents;
mod flow;
mod json;
mod mistakes;
mod recover;
mod scalar;
pub(crate) mod template;
pub(crate) mod ways;

use crate::problem::Problem;
use crate::settings::{Settings, parse_settings};
use crate::text::{Lines, Span, break_length, offset};
use crate::toml::{parse_toml, reads_as_toml};
use crate::tree::{Document, Kind, Node, NodeId, Nodes, Style, Syntax, TagPrefix, Token, TokenKind, Tree};
pub use json::Json;
pub(crate) use json::{
    UNCLEAR, closed_comments, end_before, first_bracket, has_action, has_comments, is_commented, is_other_number,
    masked, parse_json, parse_json_value, parse_part, without_comments,
};
use std::collections::HashMap;
use std::sync::OnceLock;
pub(crate) use template::without_actions;

/// When `{{ }}`, `{% %}` and `{# #}` are read as template actions.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Templates {
    /// Only if the text has them and is not valid YAML otherwise.
    #[default]
    IfNeeded,
    /// Always.
    Always,
    /// Never.
    Never,
}

/// Options for [`parse_with`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Options {
    /// Refuse what YAML 1.2.2 forbids even if common programs read it.
    pub is_strict: bool,
    /// When to read template actions.
    pub templates: Templates,
    /// When to read JSON with comments.
    pub json: Json,
    /// Stop after this many mistakes.
    pub most_problems: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            is_strict: false,
            templates: Templates::default(),
            json: Json::default(),
            most_problems: 20,
        }
    }
}

/// Parses a text. Always returns a tree, mistakes are in [`Tree::problems`].
pub fn parse(text: &str) -> Tree<'_> {
    parse_with(text, Options::default())
}

/// Parses the text of a file, whose name tells if it is JSON, TOML, `.env` or INI.
pub fn parse_named<'text>(name: &str, text: &'text str) -> Tree<'text> {
    if reads_as_toml(name, text) {
        return parse_toml(text);
    }
    if let Some(settings) = Settings::of(name, text) {
        return parse_settings(text, settings);
    }
    parse_as(text, Json::of_name(name))
}

/// Parses a text that can be JSON with comments.
pub fn parse_as(text: &str, json: Json) -> Tree<'_> {
    let options = Options {
        json,
        ..Options::default()
    };
    parse_with(text, options)
}

/// Parses a text that must be JSON, also if YAML could read it.
pub fn parse_only_json(text: &str) -> Tree<'_> {
    let options = Options {
        json: Json::Expected,
        ..Options::default()
    };
    parse_json(text, Syntax::Json, options)
}

/// Parses a text with options.
pub fn parse_with(text: &str, options: Options) -> Tree<'_> {
    if options.templates == Templates::Always {
        return parse_template(text, options);
    }
    if options.json != Json::Never
        && let Some(tree) = json::parse(text, options)
    {
        // some programs write a value on each line and call the file .json
        let lines = (options.json == Json::Expected && !tree.problems.is_empty())
            .then(|| json::parse_unnamed_lines(text, options));
        return lines.flatten().unwrap_or(tree);
    }
    let plain = Parser::new(text, options, Reading::Plain).parse();
    if options.json == Json::IfClear
        && !plain.problems.is_empty()
        && let Some(tree) = json::parse_unnamed_lines(text, options)
    {
        return tree;
    }
    if options.templates == Templates::Never || plain.problems.is_empty() || !template::has_marks(text) {
        return plain;
    }
    let template = parse_template(text, options);
    // the same mistake again, so the actions are not the cause
    if template.problems.first() == plain.problems.first() {
        plain
    } else {
        template
    }
}

fn parse_template(text: &str, options: Options) -> Tree<'_> {
    let tree = Parser::new(text, options, Reading::Template).parse();
    if tree.problems.is_empty() || !template::has_definition(text) {
        return tree;
    }
    let other = Parser::new(text, options, Reading::WithoutDefinitions).parse();
    if other.problems.is_empty() { other } else { tree }
}

/// Why a definition is not read, although the template around it is.
pub(crate) fn problem_in_definition(text: &str) -> Option<Problem> {
    let tree = Parser::new(text, Options::default(), Reading::Template).parse();
    tree.problems.into_iter().next()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Reading {
    Plain,
    Template,
    /// `{{ define }}` to `{{ end }}` is a single action, because its content is rendered elsewhere.
    WithoutDefinitions,
    /// Each line is a document of its own.
    Lines,
}

pub(crate) const MOST_REMARKS: usize = 100;
/// The most characters of a key without a question mark.
pub(crate) const LONGEST_KEY: usize = 1024;

type Parsed<Value = ()> = Result<Value, Box<Fault>>;

/// A problem before its line has been computed.
#[derive(Debug)]
struct Finding {
    at: usize,
    code: &'static str,
    message: String,
    hint: String,
}

impl Finding {
    fn new(at: usize, code: &'static str, message: impl Into<String>, hint: impl Into<String>) -> Finding {
        Finding {
            at,
            code,
            message: message.into(),
            hint: hint.into(),
        }
    }
}

#[derive(Debug)]
struct Fault {
    finding: Finding,
    /// Where an open bracket started, to continue after its line.
    restart: Option<Restart>,
}

#[derive(Clone, Copy, Debug)]
struct Restart {
    at: usize,
    /// The number of tokens before it.
    tokens: usize,
}

impl From<Finding> for Box<Fault> {
    fn from(finding: Finding) -> Box<Fault> {
        Box::new(Fault { finding, restart: None })
    }
}

fn fault<Value>(at: usize, code: &'static str, message: impl Into<String>, hint: impl Into<String>) -> Parsed<Value> {
    Err(Finding::new(at, code, message, hint).into())
}

/// The anchor and the tag before a node.
#[derive(Clone, Copy, Default, Debug)]
struct Properties {
    anchor: Option<Span>,
    tag: Option<Span>,
    start: Option<usize>,
}

impl Properties {
    fn is_any(&self) -> bool {
        self.start.is_some()
    }
}

/// A position where a block node is expected.
#[derive(Clone, Copy, Debug)]
struct Expected {
    /// The column of the parent, -1 for the document.
    column: i64,
    /// A map or a list may start on this line.
    may_open: bool,
    /// Only blanks come before it on its line.
    is_fresh: bool,
    /// A list may start in the column of its key.
    may_be_list_below_key: bool,
    /// A key of an open map is expected.
    is_key: bool,
}

/// What happens to a node once it is complete.
#[derive(Clone, Copy, Debug)]
struct Slot {
    expected: Expected,
    outer: Properties,
    start: usize,
    column: i64,
    line: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Around {
    Document,
    BlockList,
    BlockMap,
    FlowList,
    FlowMap,
    /// A pair without braces in a list.
    FlowPair,
}

impl Around {
    fn is_flow(self) -> bool {
        matches!(self, Around::FlowList | Around::FlowMap | Around::FlowPair)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Next {
    /// A key, an item or the end.
    Entry,
    /// The key after a question mark.
    ExplicitKey,
    Colon,
    Value,
    /// A comma or the end.
    Comma,
}

/// The last item of a flow list, which can still become a key.
#[derive(Clone, Copy, Debug)]
struct Item {
    node: NodeId,
    line: usize,
    /// Quoted or in brackets, so a colon may follow directly.
    is_closed: bool,
}

/// An open map or list.
#[derive(Clone, Copy, Debug)]
struct Frame {
    around: Around,
    node: Option<NodeId>,
    column: i64,
    next: Next,
    slot: Option<Slot>,
    line: usize,
    item: Option<Item>,
    /// The last key was quoted or in brackets, so a colon may follow directly.
    is_key_closed: bool,
    /// The number of tokens before the bracket.
    tokens: usize,
}

impl Frame {
    const DOCUMENT: Frame = Frame {
        around: Around::Document,
        node: None,
        column: -1,
        next: Next::Entry,
        slot: None,
        line: 1,
        item: None,
        is_key_closed: false,
        tokens: 0,
    };
}

#[derive(Clone, Copy, Debug)]
enum State {
    BetweenDocuments,
    Node(Expected),
    AfterNode,
    InBrackets,
    End,
}

/// The spaces before a place and the first tab among them.
#[derive(Clone, Copy, Debug)]
struct Margin {
    spaces: i64,
    tab: Option<usize>,
}

struct Parser<'text> {
    text: &'text str,
    bytes: &'text [u8],
    options: Options,
    reading: Reading,
    actions: Vec<Span>,
    /// How each action relates to the others.
    links: Vec<template::Link>,
    /// The start of each `if` by the index of its action.
    starts: HashMap<usize, branches::Start>,
    /// The action with the `else` if it directly precedes this place.
    other_branch: Option<usize>,
    /// True if this is only one branch of a larger text.
    is_branch: bool,
    /// The number of the first line, larger in a branch.
    first_line: usize,
    position: usize,
    line: usize,
    line_start: usize,
    state: State,
    /// The open collections.
    frames: Vec<Frame>,
    tokens: Vec<Token>,
    nodes: Nodes,
    documents: Vec<Document>,
    problems: Vec<Finding>,
    remarks: Vec<Finding>,
    /// The end of the last token other than blanks and comments.
    solid_end: usize,
    /// The next document needs `---` because the last one has no `...`.
    needs_start_mark: bool,
    /// The first `%` line before a document.
    directives: Option<usize>,
    has_version: bool,
    tag_prefixes: Vec<TagPrefix>,
    /// The column around the outermost bracket.
    flow_column: i64,
    has_seen_action: bool,
}

fn column(count: usize) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

pub(crate) fn is_space(byte: Option<u8>) -> bool {
    matches!(byte, None | Some(b' ' | b'\t' | b'\n' | b'\r'))
}

fn is_break(byte: Option<u8>) -> bool {
    matches!(byte, Some(b'\n' | b'\r'))
}

fn is_flow_mark(byte: Option<u8>) -> bool {
    matches!(byte, Some(b',' | b'[' | b']' | b'{' | b'}'))
}

impl<'text> Parser<'text> {
    fn new(text: &'text str, options: Options, reading: Reading) -> Parser<'text> {
        let (actions, links) = match reading {
            Reading::Plain | Reading::Lines => (Vec::new(), Vec::new()),
            Reading::Template => template::read(text),
            Reading::WithoutDefinitions => template::read_without_definitions(text),
        };
        Parser {
            text,
            bytes: text.as_bytes(),
            options,
            reading,
            actions,
            links,
            starts: HashMap::new(),
            other_branch: None,
            is_branch: false,
            first_line: 1,
            position: 0,
            line: 1,
            line_start: 0,
            state: State::BetweenDocuments,
            frames: Vec::new(),
            tokens: Vec::with_capacity(text.len() / 4 + 4),
            nodes: Nodes::with_capacity(text.len() / 16 + 4),
            documents: Vec::new(),
            problems: Vec::new(),
            remarks: Vec::new(),
            solid_end: 0,
            needs_start_mark: false,
            directives: None,
            has_version: false,
            tag_prefixes: Vec::new(),
            flow_column: -1,
            has_seen_action: false,
        }
    }

    fn parse(mut self) -> Tree<'text> {
        if u32::try_from(self.text.len()).is_ok_and(|length| length < u32::MAX) {
            if self.reading == Reading::Lines {
                self.run_lines();
            } else {
                self.run();
            }
        } else {
            self.problems.push(Finding::new(
                0,
                "too-large",
                "the file is larger than 4 GB",
                "split it with another program",
            ));
        }
        characters::check(self.text, &self.tokens, &mut self.problems, &mut self.remarks);
        let lines = OnceLock::new();
        let placed = |finding: Finding| {
            let place = lines.get_or_init(|| Lines::new(self.text)).place(self.text, finding.at);
            Problem::new(finding.code, finding.message, finding.hint).at(place)
        };
        let problems = self.problems.into_iter().map(placed).collect();
        let remarks = self.remarks.into_iter().map(placed).collect();
        Tree {
            text: self.text,
            tokens: self.tokens,
            nodes: self.nodes,
            documents: self.documents,
            problems,
            remarks,
            syntax: match self.reading {
                Reading::Plain => Syntax::Yaml,
                Reading::Lines => Syntax::JsonLines,
                Reading::Template | Reading::WithoutDefinitions => Syntax::Template,
            },
            json: self.options.json,
            toml: None,
            lines,
            anchors: OnceLock::new(),
            comments: OnceLock::new(),
            large_maps: OnceLock::new(),
            large_lists: OnceLock::new(),
        }
    }

    fn run(&mut self) {
        loop {
            let result = match self.state {
                State::BetweenDocuments => self.between_documents(),
                State::Node(expected) => self.block_node(expected),
                State::AfterNode => self.after_node(),
                State::InBrackets => self.in_brackets(),
                State::End => return,
            };
            if let Err(fault) = result {
                self.recover(*fault);
            }
        }
    }

    /// Every line is read as if the text ended there.
    fn run_lines(&mut self) {
        let text = self.text;
        loop {
            self.show(text, text.len());
            let end = self.line_end(self.position);
            if self.problems.len() >= self.options.most_problems {
                self.take(TokenKind::Unread, text.len());
                return;
            }
            self.show(text, end);
            self.state = State::BetweenDocuments;
            self.needs_start_mark = false;
            self.run();
            self.show(text, text.len());
            if self.is_at_end(end) {
                return;
            }
            self.take(TokenKind::Break, end + self.break_length(end));
        }
    }

    fn show(&mut self, text: &'text str, end: usize) {
        self.text = text.get(..end).unwrap_or(text);
        self.bytes = self.text.as_bytes();
    }

    fn byte(&self, at: usize) -> Option<u8> {
        self.bytes.get(at).copied()
    }

    fn has(&self, at: usize, text: &[u8]) -> bool {
        self.bytes.get(at..).is_some_and(|rest| rest.starts_with(text))
    }

    fn slice(&self, start: usize, end: usize) -> &'text str {
        self.text.get(start..end).unwrap_or_default()
    }

    fn is_at_end(&self, at: usize) -> bool {
        at >= self.bytes.len()
    }

    fn break_length(&self, at: usize) -> usize {
        break_length(self.bytes, at)
    }

    fn skip_blanks(&self, mut at: usize) -> usize {
        while matches!(self.byte(at), Some(b' ' | b'\t')) {
            at += 1;
        }
        at
    }

    fn line_end(&self, mut at: usize) -> usize {
        while !self.is_at_end(at) && !is_break(self.byte(at)) {
            at += 1;
        }
        at
    }

    fn next_line(&self, at: usize) -> usize {
        let end = self.line_end(at);
        end + self.break_length(end)
    }

    fn spaces(&self, at: usize) -> usize {
        self.bytes
            .get(at..)
            .unwrap_or_default()
            .iter()
            .take_while(|byte| **byte == b' ')
            .count()
    }

    fn is_dash(&self, at: usize) -> bool {
        self.byte(at) == Some(b'-') && is_space(self.byte(at + 1))
    }

    /// `---` or `...` here, which must be the start of a line.
    fn is_mark_at(&self, at: usize) -> bool {
        (self.has(at, b"---") || self.has(at, b"...")) && is_space(self.byte(at + 3))
    }

    /// `---` or `...` at the start of the current line.
    fn is_mark(&self, at: usize) -> bool {
        at == self.line_start && self.is_mark_at(at)
    }

    /// The margin if only blanks come before this place.
    fn margin(&self) -> Option<Margin> {
        let spaces = self.spaces(self.line_start);
        let after = self.line_start + spaces;
        if after >= self.position {
            return Some(Margin {
                spaces: column(self.position.saturating_sub(self.line_start)),
                tab: None,
            });
        }
        (self.skip_blanks(after) >= self.position).then_some(Margin {
            spaces: column(spaces),
            tab: Some(after),
        })
    }

    fn margin_spaces(&self) -> i64 {
        self.margin().map_or(0, |margin| margin.spaces)
    }

    fn take(&mut self, kind: TokenKind, end: usize) {
        use TokenKind::{
            BlockText, Break, Colon, Comma, Comment, Dash, Double, Plain, Question, Single, Space, Template, Unread,
        };
        let start = self.position;
        if end <= start {
            return;
        }
        self.tokens.push(Token {
            kind,
            span: Span::new(start, end),
        });
        if matches!(
            kind,
            Break | Plain | Single | Double | BlockText | Template | Comment | Unread
        ) {
            let mut at = start;
            while at < end {
                let length = self.break_length(at);
                if length > 0 && at + length <= end {
                    self.line += 1;
                    self.line_start = at + length;
                }
                at += length.max(1);
            }
        }
        self.position = end;
        if matches!(kind, Dash | Question | Colon | Comma) {
            // an action before the mark does not belong to what follows it
            self.has_seen_action = false;
        }
        if !matches!(kind, Space | Break | Comment | Template | Unread) {
            self.solid_end = end;
            self.other_branch = None;
        }
    }

    fn remark(&mut self, at: usize, code: &'static str, message: &str, hint: &str) -> Parsed {
        if self.options.is_strict {
            return fault(at, code, message, hint);
        }
        self.note(at, code, message, hint);
        Ok(())
    }

    /// For things that YAML 1.2.2 allows but older programs read differently.
    fn note(&mut self, at: usize, code: &'static str, message: &str, hint: &str) {
        if self.remarks.len() < MOST_REMARKS {
            self.remarks.push(Finding::new(at, code, message, hint));
        }
    }

    /// Skips blanks, comments and actions. Returns true if a new line was started.
    fn skip_gap(&mut self) -> Parsed<bool> {
        let mut is_new_line = false;
        loop {
            let at = self.skip_blanks(self.position);
            self.take(TokenKind::Space, at);
            match self.byte(at) {
                Some(b'\n' | b'\r') => {
                    self.take(TokenKind::Break, at + self.break_length(at));
                    is_new_line = true;
                }
                Some(b'#') => self.comment(at)?,
                Some(b'{') if !self.actions.is_empty() => {
                    let Some(end) = self.action_line_end(at) else {
                        return Ok(is_new_line);
                    };
                    let is_alone = self.margin().is_some();
                    let is_after = matches!(self.state, State::AfterNode | State::InBrackets);
                    let has_no_text =
                        self.has(at, b"{{-") || self.slice(at, end).contains("nindent") || self.is_silent(at, end);
                    if !is_alone && !is_after && !has_no_text {
                        return Ok(is_new_line);
                    }
                    self.has_seen_action |= !self.is_silent(at, end);
                    self.note_branches(at, end);
                    self.take(TokenKind::Template, end);
                }
                _ => return Ok(is_new_line),
            }
        }
    }

    fn comment(&mut self, at: usize) -> Parsed {
        let follows = |token: &Token| {
            matches!(
                token.kind,
                TokenKind::Space | TokenKind::Template | TokenKind::ByteOrderMark
            )
        };
        if at != self.line_start && !self.tokens.last().is_none_or(follows) {
            let hint = "add a space before the #, or put the text in quotes if the # belongs to it";
            self.remark(
                at,
                "comment-without-space",
                "a comment needs a space before the #",
                hint,
            )?;
        }
        let mut end = self.line_end(at);
        let mut inside = at;
        while !self.actions.is_empty() && inside < end {
            // an action can span several lines
            inside = self.action_end(inside).unwrap_or(inside + 1);
            if inside > end {
                end = self.line_end(inside);
            }
        }
        self.take(TokenKind::Comment, end);
        Ok(())
    }

    fn add_node(&mut self, kind: Kind, style: Style, properties: Properties, start: usize, end: usize) -> NodeId {
        self.nodes.add(Node {
            kind,
            style,
            span: Span::new(start, end),
            outer_start: offset(properties.start.unwrap_or(start)),
            anchor: properties.anchor,
            tag: properties.tag,
            indent: 0,
            text_start: 0,
            has_action: false,
            is_bare: false,
            document: offset(self.documents.len().saturating_sub(1)),
            parent: None,
            first: None,
            last: None,
            next: None,
        })
    }

    fn add_empty(&mut self, properties: Properties) -> NodeId {
        let node = self.add_node(Kind::Scalar, Style::Empty, properties, self.solid_end, self.solid_end);
        self.nodes[node].has_action = std::mem::take(&mut self.has_seen_action);
        node
    }

    /// The innermost open collection.
    fn frame(&self) -> Frame {
        self.frames.last().copied().unwrap_or(Frame::DOCUMENT)
    }

    fn change_frame(&mut self, change: impl FnOnce(&mut Frame)) {
        if let Some(frame) = self.frames.last_mut() {
            change(frame);
        }
    }

    fn set_next(&mut self, next: Next) {
        self.change_frame(|frame| frame.next = next);
    }

    fn attach(&mut self, child: NodeId) {
        let frame = self.frame();
        let Some(parent) = frame.node else {
            if let Some(document) = self.documents.last_mut() {
                document.root = Some(child);
            }
            return;
        };
        let was_value = frame.next == Next::Value;
        match frame.around {
            Around::BlockMap => self.set_next(if was_value { Next::Entry } else { Next::Value }),
            Around::FlowMap | Around::FlowPair => self.set_next(if was_value { Next::Comma } else { Next::Colon }),
            Around::FlowList => self.set_next(Next::Comma),
            Around::Document | Around::BlockList => {}
        }
        self.nodes[child].parent = Some(parent);
        match self.nodes[parent].last {
            None => self.nodes[parent].first = Some(child),
            Some(last) => self.nodes[last].next = Some(child),
        }
        self.nodes[parent].last = Some(child);
    }

    fn attach_empty(&mut self) {
        let node = self.add_empty(Properties::default());
        self.attach(node);
    }

    fn open(&mut self, around: Around, node: NodeId, column: i64, next: Next) {
        self.nodes[node].indent = u32::try_from(column.max(0)).unwrap_or(u32::MAX);
        self.frames.push(Frame {
            around,
            node: Some(node),
            column,
            next,
            line: self.line,
            tokens: self.tokens.len(),
            ..Frame::DOCUMENT
        });
    }

    fn end_with_last_child(&mut self, node: NodeId) {
        if let Some(last) = self.nodes[node].last {
            let end = self.nodes[last].span.end;
            self.nodes[node].span.end = end.max(self.nodes[node].span.end);
        }
    }

    /// Each of the two may occur only once.
    fn join_properties(&self, outer: Properties, inner: Properties) -> Parsed<Properties> {
        let join = |one: Option<Span>, two: Option<Span>, code, message| match (one, two) {
            (Some(_), Some(second)) => fault(second.start as usize, code, message, "remove one of them"),
            _ => Ok(one.or(two)),
        };
        Ok(Properties {
            anchor: join(
                outer.anchor,
                inner.anchor,
                "two-anchors",
                "a value can have only one anchor",
            )?,
            tag: join(outer.tag, inner.tag, "two-tags", "a value can have only one tag")?,
            start: outer.start.or(inner.start),
        })
    }
}
