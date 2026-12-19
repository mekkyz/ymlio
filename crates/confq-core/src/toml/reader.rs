//! Reads TOML 1.1 into a tree. It stops at the first mistake.

use super::scalar::{type_of, unescaped, value};
use super::{Dialect, Layout, Origin, Statement, hcl};
use crate::parser::Json;
use crate::problem::Problem;
use crate::text::{BYTE_ORDER_MARK, Lines, Span, excerpt, offset};
use crate::tree::{Document, Kind, Node, NodeId, Nodes, Style, Syntax, Token, TokenKind, Tree};
use std::collections::HashMap;
use std::sync::OnceLock;

/// Tables in tables. Real files need fewer than ten, and each one takes a part of the stack.
pub(super) const DEEPEST: u32 = 50;

/// Reads a text as TOML. Always returns a tree, a mistake is in [`Tree::problems`].
pub(crate) fn parse_toml(text: &str) -> Tree<'_> {
    parse_as(text, Dialect::Toml)
}

pub(super) fn parse_as(text: &str, dialect: Dialect) -> Tree<'_> {
    let mut reader = Reader {
        text,
        at: 0,
        tokens: Vec::new(),
        nodes: Nodes::with_capacity(text.len() / 16),
        dialect,
        layout: Layout::default(),
        keys: HashMap::new(),
        depths: HashMap::new(),
    };
    let root = reader.add(Kind::Map, Style::Block, Span::new(0, text.len()));
    reader.layout.origins.insert(root, Origin::Header);
    let problems = match reader.start(root) {
        Ok(()) => Vec::new(),
        Err(mistake) => {
            reader.token(TokenKind::Unread, text.len());
            let place = Lines::new(text).place(text, mistake.at);
            vec![Problem::new(mistake.code, mistake.message, mistake.hint).at(place)]
        }
    };
    Tree {
        text,
        tokens: reader.tokens,
        nodes: reader.nodes,
        documents: vec![Document {
            span: Span::new(0, text.len()),
            has_start_mark: false,
            has_end_mark: false,
            root: Some(root),
            tag_prefixes: Vec::new(),
        }],
        problems,
        remarks: Vec::new(),
        syntax: match dialect {
            Dialect::Toml => Syntax::Toml,
            Dialect::Hcl(hcl) => Syntax::Hcl(hcl),
        },
        json: Json::Never,
        toml: Some(reader.layout),
        lines: OnceLock::new(),
        anchors: OnceLock::new(),
        comments: OnceLock::new(),
        large_maps: OnceLock::new(),
        large_lists: OnceLock::new(),
        first_line_end: OnceLock::new(),
        is_quiet: false,
    }
}

pub(super) struct Mistake {
    at: usize,
    code: &'static str,
    message: String,
    hint: &'static str,
}

pub(super) type Read<T = ()> = Result<T, Mistake>;

pub(super) fn wrong<T>(at: usize, code: &'static str, message: impl Into<String>, hint: &'static str) -> Read<T> {
    let message = message.into();
    Err(Mistake {
        at,
        code,
        message,
        hint,
    })
}

pub(super) struct Reader<'text> {
    pub(super) text: &'text str,
    /// The end of the last token.
    pub(super) at: usize,
    tokens: Vec<Token>,
    pub(super) nodes: Nodes,
    dialect: Dialect,
    pub(super) layout: Layout,
    /// The value of each key, to find it again in a large table.
    pub(super) keys: HashMap<(NodeId, String), NodeId>,
    depths: HashMap<NodeId, u32>,
}

impl<'text> Reader<'text> {
    fn start(&mut self, root: NodeId) -> Read {
        if self.text.len() >= u32::MAX as usize {
            return wrong(0, "too-large", "the file is too large", "4 GB are the most");
        }
        if self.text.starts_with(BYTE_ORDER_MARK) {
            self.token(TokenKind::ByteOrderMark, BYTE_ORDER_MARK.len());
        }
        match self.dialect {
            Dialect::Toml => self.read(root),
            Dialect::Hcl(_) => self.read_hcl(root),
        }
    }

    fn read(&mut self, root: NodeId) -> Read {
        let mut table = root;
        loop {
            self.skip_lines()?;
            match self.peek() {
                None => return Ok(()),
                Some(b'[') => table = self.header(root)?,
                Some(_) => self.pair(table, true)?,
            }
            self.blanks();
            self.comment()?;
            if self.peek().is_some() && !self.line_break() {
                let hint = "start a new line for the next key";
                return wrong(self.at, "text-after-value", "something follows on the same line", hint);
            }
        }
    }

    pub(super) fn rest(&self) -> &'text str {
        self.text.get(self.at..).unwrap_or_default()
    }

    pub(super) fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    pub(super) fn token(&mut self, kind: TokenKind, end: usize) {
        if end > self.at {
            let span = Span::new(self.at, end);
            self.tokens.push(Token { kind, span });
            self.at = end;
        }
    }

    pub(super) fn mark(&mut self, kind: TokenKind) {
        self.token(kind, self.at + 1);
    }

    pub(super) fn blanks(&mut self) {
        let rest = self.rest();
        let length = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        self.token(TokenKind::Space, self.at + length);
    }

    /// False if there is none.
    pub(super) fn line_break(&mut self) -> bool {
        let length = match self.rest().as_bytes() {
            [b'\n', ..] => 1,
            [b'\r', b'\n', ..] => 2,
            _ => 0,
        };
        self.token(TokenKind::Break, self.at + length);
        length > 0
    }

    fn comment(&mut self) -> Read {
        if self.peek() != Some(b'#') {
            return Ok(());
        }
        let rest = self.rest();
        let line = rest.split('\n').next().unwrap_or_default();
        let is_broken = line.len() < rest.len();
        let line = line.strip_suffix('\r').filter(|_| is_broken).unwrap_or(line);
        self.check_letters(self.at, line, false)?;
        self.token(TokenKind::Comment, self.at + line.len());
        Ok(())
    }

    /// Skips blanks, comments and empty lines.
    fn skip_lines(&mut self) -> Read {
        loop {
            self.blanks();
            self.comment()?;
            if !self.line_break() {
                return Ok(());
            }
        }
    }

    fn check_letters(&self, start: usize, text: &str, has_lines: bool) -> Read {
        let is_wrong = |(at, letter): &(usize, char)| {
            let is_break = has_lines
                && (*letter == '\n'
                    || *letter == '\r' && text.get(at + 1..).is_some_and(|rest| rest.starts_with('\n')));
            letter.is_ascii_control() && *letter != '\t' && !is_break
        };
        match text.char_indices().find(is_wrong) {
            Some((at, letter)) => {
                let message = format!("the control character U+{:04X} is not allowed here", u32::from(letter));
                wrong(start + at, "control-character", message, "delete it")
            }
            None => Ok(()),
        }
    }

    pub(super) fn add(&mut self, kind: Kind, style: Style, span: Span) -> NodeId {
        self.nodes.add(Node {
            kind,
            style,
            span,
            outer_start: span.start,
            anchor: None,
            tag: None,
            indent: 0,
            text_start: 0,
            has_action: false,
            is_bare: false,
            document: 0,
            parent: None,
            first: None,
            last: None,
            next: None,
        })
    }

    pub(super) fn append(&mut self, parent: NodeId, child: NodeId) {
        if let Some(last) = self.nodes[parent].last {
            self.nodes[last].next = Some(child);
        } else {
            self.nodes[parent].first = Some(child);
        }
        self.nodes[parent].last = Some(child);
        self.nodes[child].parent = Some(parent);
    }

    pub(super) fn deeper(&mut self, parent: NodeId, child: NodeId) -> Read {
        let depth = self.depths.get(&parent).copied().unwrap_or_default() + 1;
        self.depths.insert(child, depth);
        if depth > DEEPEST {
            let message = format!("more than {DEEPEST} tables are in each other");
            return wrong(self.at, "too-deep", message, "");
        }
        Ok(())
    }

    pub(super) fn add_table(&mut self, parent: NodeId, span: Span, origin: Origin) -> Read<NodeId> {
        let kind = if origin == Origin::Tables {
            Kind::List
        } else {
            Kind::Map
        };
        let table = self.add(kind, Style::Block, span);
        self.append(parent, table);
        self.layout.origins.insert(table, origin);
        self.deeper(parent, table)?;
        Ok(table)
    }

    pub(super) fn name(&self, key: NodeId) -> String {
        let node = &self.nodes[key];
        let raw = self.text.get(node.span.range()).unwrap_or_default();
        match self.dialect {
            Dialect::Toml => value(node, raw).into_owned(),
            Dialect::Hcl(_) => hcl::value(node, raw).into_owned(),
        }
    }

    /// Reads the keys between dots, up to the blanks behind the last one.
    fn key(&mut self) -> Read<Vec<NodeId>> {
        let mut keys = Vec::new();
        loop {
            self.blanks();
            let start = self.at;
            let style = match self.peek() {
                Some(quote @ (b'"' | b'\'')) => {
                    if self.rest().starts_with("\"\"\"") || self.rest().starts_with("'''") {
                        return wrong(start, "wrong-key", "a key cannot have three quotes", "use one quote");
                    }
                    self.text(quote)?
                }
                _ => {
                    let is_bare = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_');
                    let rest = self.rest();
                    let length = rest.find(|letter| !is_bare(letter)).unwrap_or(rest.len());
                    if length == 0 {
                        let hint = "a key has letters, digits, - and _, or it is in quotes";
                        return wrong(start, "wrong-key", "a key is missing here", hint);
                    }
                    self.token(TokenKind::Plain, start + length);
                    Style::Plain
                }
            };
            keys.push(self.add(Kind::Scalar, style, Span::new(start, self.at)));
            self.blanks();
            if self.peek() != Some(b'.') {
                return Ok(keys);
            }
            self.mark(TokenKind::Dot);
        }
    }

    fn header(&mut self, root: NodeId) -> Read<NodeId> {
        let start = self.at;
        let is_item = self.rest().starts_with("[[");
        let marks = if is_item { 2 } else { 1 };
        (0..marks).for_each(|_| self.mark(TokenKind::OpenList));
        let keys = self.key()?;
        for _ in 0..marks {
            if self.peek() != Some(b']') {
                let hint = "add the missing ]";
                return wrong(
                    self.at,
                    "unclosed-header",
                    "the name of this table does not end with a ]",
                    hint,
                );
            }
            self.mark(TokenKind::CloseList);
        }
        let span = Span::new(start, self.at);
        let Some((last, around)) = keys.split_last() else {
            return Ok(root);
        };
        let mut table = root;
        for key in around {
            table = self.table_around(table, *key)?;
        }
        let name = (table, self.name(*last));
        let table = match self.keys.get(&name).copied() {
            None => {
                self.append(table, *last);
                let origin = if is_item { Origin::Tables } else { Origin::Header };
                let node = self.add_table(table, span, origin)?;
                self.keys.insert(name, node);
                if is_item {
                    self.add_table(node, span, Origin::Header)?
                } else {
                    node
                }
            }
            Some(known) => match self.layout.origins.get(&known) {
                Some(Origin::Tables) if is_item => self.add_table(known, span, Origin::Header)?,
                Some(Origin::Implied) if !is_item => {
                    self.layout.origins.insert(known, Origin::Header);
                    let node = &mut self.nodes[known];
                    (node.span, node.outer_start) = (span, span.start);
                    known
                }
                _ => return self.twice(*last),
            },
        };
        let statement = self.state(true, span, &keys, table);
        self.layout.statements.push(statement);
        Ok(table)
    }

    /// The table that a header goes through on its way.
    pub(super) fn table_around(&mut self, table: NodeId, key: NodeId) -> Read<NodeId> {
        let name = (table, self.name(key));
        let Some(known) = self.keys.get(&name).copied() else {
            return self.new_table(table, key, name, Origin::Implied);
        };
        match self.layout.origins.get(&known) {
            Some(Origin::Tables) => Ok(self.nodes[known].last.unwrap_or(known)),
            Some(Origin::Implied | Origin::Header | Origin::Dotted) => Ok(known),
            Some(Origin::Inline) | None => self.twice(key),
        }
    }

    fn new_table(&mut self, table: NodeId, key: NodeId, name: (NodeId, String), origin: Origin) -> Read<NodeId> {
        self.append(table, key);
        let node = self.add_table(table, self.nodes[key].span, origin)?;
        self.keys.insert(name, node);
        Ok(node)
    }

    pub(super) fn twice<T>(&self, key: NodeId) -> Read<T> {
        let at = self.nodes[key].span.start as usize;
        let message = format!("{} is already there with another value", excerpt(&self.name(key)));
        wrong(
            at,
            "double-key",
            message,
            "give it another name or remove one of the two",
        )
    }

    pub(super) fn state(&self, is_header: bool, span: Span, keys: &[NodeId], node: NodeId) -> Statement {
        Statement {
            is_header,
            span,
            keys: keys.iter().map(|key| self.nodes[*key].span).collect(),
            node,
        }
    }

    /// Reads `key = value`.
    fn pair(&mut self, table: NodeId, is_statement: bool) -> Read {
        let start = self.at;
        let keys = self.key()?;
        if self.peek() != Some(b'=') {
            let hint = "write key = value";
            return wrong(self.at, "missing-equals", "a = is missing after the key", hint);
        }
        self.mark(TokenKind::Equals);
        self.blanks();
        let Some((last, around)) = keys.split_last() else {
            return Ok(());
        };
        let mut table = table;
        for key in around {
            let name = (table, self.name(*key));
            table = match self.keys.get(&name).copied() {
                None => self.new_table(table, *key, name, Origin::Dotted)?,
                Some(known) if self.layout.origins.get(&known) == Some(&Origin::Dotted) => known,
                Some(_) => return self.twice(*key),
            };
        }
        let name = (table, self.name(*last));
        if self.keys.contains_key(&name) {
            return self.twice(*last);
        }
        self.append(table, *last);
        let value = self.value(table)?;
        self.keys.insert(name, value);
        let statement = self.state(false, Span::new(start, self.at), &keys, value);
        if is_statement {
            self.layout.statements.push(statement);
        } else {
            self.layout.in_brackets.push(statement);
        }
        Ok(())
    }

    fn value(&mut self, parent: NodeId) -> Read<NodeId> {
        let start = self.at;
        let (kind, style) = match self.peek() {
            Some(b'[') => return self.in_brackets(parent, Kind::List),
            Some(b'{') => return self.in_brackets(parent, Kind::Map),
            Some(quote @ (b'"' | b'\'')) => (Kind::Scalar, self.text(quote)?),
            _ => {
                self.word()?;
                (Kind::Scalar, Style::Plain)
            }
        };
        let node = self.add(kind, style, Span::new(start, self.at));
        self.append(parent, node);
        Ok(node)
    }

    fn word(&mut self) -> Read {
        let rest = self.rest();
        let is_end = |letter: char| matches!(letter, ' ' | '\t' | '\r' | '\n' | ',' | ']' | '}' | '#');
        let mut length = rest.find(is_end).unwrap_or(rest.len());
        // a date and its time can have a space between them
        if let Some(clock) = rest.get(length..).and_then(|rest| rest.strip_prefix(' '))
            && length == 10
            && clock.starts_with(|letter: char| letter.is_ascii_digit())
        {
            length += 1 + clock.find(is_end).unwrap_or(clock.len());
        }
        let word = rest.get(..length).unwrap_or_default();
        if word.is_empty() {
            return wrong(
                self.at,
                "missing-value",
                "a value is missing here",
                "write \"\" for an empty text",
            );
        }
        if type_of(word).is_none() {
            let hint = "a text needs quotes, and TOML has no null";
            return wrong(self.at, "wrong-value", "this is no value that TOML knows", hint);
        }
        self.token(TokenKind::Plain, self.at + length);
        Ok(())
    }

    fn text(&mut self, quote: u8) -> Read<Style> {
        let start = self.at;
        let (mark, long, style, kind) = if quote == b'"' {
            ("\"", "\"\"\"", Style::Double, TokenKind::Double)
        } else {
            ("'", "'''", Style::Single, TokenKind::Single)
        };
        let rest = self.rest();
        let is_long = rest.starts_with(long);
        let mark = if is_long { long } else { mark };
        let inside = rest.get(mark.len()..).unwrap_or_default();
        let bytes = inside.as_bytes();
        let mut end = 0;
        while !inside.get(end..).is_some_and(|rest| rest.starts_with(mark)) {
            match bytes.get(end) {
                None => {
                    return wrong(
                        start,
                        "unclosed-quote",
                        "this text does not end",
                        "add the closing quote",
                    );
                }
                Some(b'\n') if !is_long => {
                    return wrong(
                        start,
                        "unclosed-quote",
                        "this text does not end",
                        "add the closing quote",
                    );
                }
                Some(b'\\') if quote == b'"' => end += 2,
                Some(_) => end += 1,
            }
        }
        // one or two quotes can stand in front of the last three
        if is_long {
            let quotes = bytes.iter().skip(end).take_while(|byte| **byte == quote).count();
            end += (quotes - mark.len()).min(2);
        }
        let content = inside.get(..end).unwrap_or_default();
        self.check_letters(start + mark.len(), content, is_long)?;
        if style == Style::Double {
            let content = content.replace("\r\n", "\n");
            if unescaped(&content).is_none() {
                let hint = "write \\\\ for a \\, or put the text in single quotes";
                return wrong(start, "wrong-escape", "a \\ in this text has no meaning in TOML", hint);
            }
        }
        self.token(kind, start + 2 * mark.len() + end);
        Ok(style)
    }

    fn in_brackets(&mut self, parent: NodeId, kind: Kind) -> Read<NodeId> {
        let start = self.at;
        let (open, close, end) = if kind == Kind::Map {
            (TokenKind::OpenMap, TokenKind::CloseMap, b'}')
        } else {
            (TokenKind::OpenList, TokenKind::CloseList, b']')
        };
        self.mark(open);
        let node = self.add(kind, Style::Flow, Span::new(start, start));
        self.append(parent, node);
        self.deeper(parent, node)?;
        let mut needs_comma = false;
        loop {
            self.skip_lines()?;
            match self.peek() {
                None => {
                    return wrong(
                        start,
                        "unclosed-bracket",
                        "this bracket is not closed",
                        "add the closing bracket",
                    );
                }
                Some(byte) if byte == end => break,
                Some(b',') if needs_comma => {
                    self.mark(TokenKind::Comma);
                    needs_comma = false;
                }
                Some(_) if needs_comma => {
                    return wrong(
                        self.at,
                        "missing-comma",
                        "a comma is missing here",
                        "put a comma between two values",
                    );
                }
                Some(_) => {
                    if kind == Kind::Map {
                        self.pair(node, false)?;
                    } else {
                        self.value(node)?;
                    }
                    needs_comma = true;
                }
            }
        }
        self.mark(close);
        self.nodes[node].span.end = offset(self.at);
        self.layout.origins.insert(node, Origin::Inline);
        Ok(node)
    }
}
