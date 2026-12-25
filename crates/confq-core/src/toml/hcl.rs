//! Reads HCL, the language of Terraform and OpenTofu, into the same tree. An expression such as `var.x` is one value as written.

use super::hcl_replace::is_hcl_value;
use super::reader::{Read, Reader, wrong};
use super::scalar::unescaped;
use super::{Dialect, Origin};
use crate::lines::{line_end, line_start_of_text, lines, next_line, slice};
use crate::path::{Path, Step};
use crate::problem::{Problem, Result};
use crate::text::{Span, offset};
use crate::tree::{Kind, Node, NodeId, Style, TokenKind, Tree};
use std::borrow::Cow;
use std::ops::Range;

/// How deep quotes, brackets and `${ }` can be in each other in one expression.
const DEEPEST: usize = 100;

/// The kinds of HCL, the language of Terraform.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Hcl {
    /// `.hcl` and `.nomad`, as in Terragrunt, Packer, Nomad and Docker Bake.
    #[default]
    Plain,
    /// `.tf` and `.tofu`, which have only blocks at the top.
    Terraform,
    /// `.tfvars` and `.pkrvars.hcl`, which have only values at the top.
    Variables,
}

impl Hcl {
    /// Knows the names of Terraform, OpenTofu, Terragrunt, Packer and Nomad files.
    pub fn of_name(name: &str) -> Option<Hcl> {
        let name = name.strip_suffix(".example").unwrap_or(name);
        let name = name.to_ascii_lowercase();
        let (_, end) = name.rsplit_once('.')?;
        match end {
            "tf" | "tofu" => Some(Hcl::Terraform),
            "tfvars" => Some(Hcl::Variables),
            "hcl" if name.ends_with(".pkrvars.hcl") => Some(Hcl::Variables),
            "hcl" | "nomad" => Some(Hcl::Plain),
            _ => None,
        }
    }
}

/// Reads a text as HCL. Always returns a tree, a mistake is in [`Tree::problems`].
pub(crate) fn parse_hcl(text: &str) -> Tree<'_> {
    Dialect::Hcl(Hcl::Plain).parse(text)
}

/// The name at the start, as in `for_each`.
fn name_length(text: &str) -> usize {
    let is_name = |letter: char| letter.is_alphanumeric() || matches!(letter, '_' | '-');
    let length = text.find(|letter| !is_name(letter)).unwrap_or(text.len());
    let is_number = text.starts_with(|first: char| first.is_ascii_digit() || first == '-');
    if is_number { 0 } else { length }
}

/// True for a name without quotes.
pub(super) fn is_name(text: &str) -> bool {
    !text.is_empty() && name_length(text) == text.len()
}

/// True for `aws.west` or `a["b"]`, which is a name as a key and is not calculated there.
pub(super) fn is_reference(text: &str) -> bool {
    let mut at = name_length(text);
    let mut is_right = at > 0;
    while is_right && at < text.len() {
        let rest = slice(text, at, text.len());
        let end = match rest.as_bytes() {
            [b'.', ..] => {
                let is_part = |letter: char| letter.is_alphanumeric() || matches!(letter, '_' | '-');
                let part = rest.get(1..).unwrap_or_default();
                at + 1 + part.find(|letter| !is_part(letter)).unwrap_or(part.len())
            }
            [b'[', ..] => skip(text, at + 1, b"]", 0).map_or(at, |found| found.at + 1),
            _ => at,
        };
        is_right = end > at + 1;
        at = end;
    }
    is_right
}

/// A key of a map. `for` would start an expression, and `${ }` is one in quotes too.
pub(super) fn written_key(key: &str) -> String {
    if is_name(key) && key != "for" {
        key.to_string()
    } else {
        written(key, false)
    }
}

/// True for a key such as `(var.x)`, which is calculated. `(old)` is more likely a text.
pub(super) fn is_calculated(key: &str) -> bool {
    let inside = key.strip_prefix('(').and_then(|key| key.strip_suffix(')'));
    inside.is_some_and(|inside| inside.contains('.') && is_reference(inside))
}

fn in_brackets(key: &str) -> Option<&str> {
    key.strip_prefix('(')?.strip_suffix(')')
}

/// The expression of a key such as `(var.x)`, or `"${(var.x)}"` in JSON. `None` for a text and for `"a-${var.x}"`.
fn expression_of(key: &str) -> Option<&str> {
    let in_quotes = key.strip_prefix("${").and_then(|key| key.strip_suffix('}'));
    let mut inside = in_quotes.or_else(|| in_brackets(key))?.trim();
    while let Some(less) = in_brackets(inside).filter(|less| !less.contains(['(', ')'])) {
        inside = less.trim();
    }
    (in_quotes.is_none() || is_hcl_value(inside)).then_some(inside)
}

/// The same path with the keys as the file has them, because `(var.x)` and `"${var.x}"` are one key.
pub(super) fn with_keys_of<'path>(dialect: Dialect, text: &str, path: &'path Path) -> Result<Cow<'path, Path>> {
    if !path
        .steps()
        .iter()
        .filter_map(Step::as_key)
        .any(|key| expression_of(key).is_some())
    {
        return Ok(Cow::Borrowed(path));
    }
    let tree = &dialect.parse(text).valid()?;
    let mut steps: Vec<Step> = Vec::new();
    for step in path.steps() {
        let known = step.as_key().and_then(|key| {
            let expression = expression_of(key)?;
            let map = tree.find(0, &steps.iter().cloned().collect()).ok()?.value;
            let is_same = |(other, _): &(NodeId, NodeId)| {
                let is_text = tree.raw(tree.node(*other).span).starts_with("\"(");
                !is_text && expression_of(&tree.value(*other)) == Some(expression)
            };
            let is_there = tree.entries(map).any(|(other, _)| tree.value(other) == key);
            let (other, _) = tree.entries(map).filter(|_| !is_there).find(is_same)?;
            Some(Step::Key(tree.value(other).into_owned()))
        });
        steps.push(known.unwrap_or_else(|| step.clone()));
    }
    Ok(Cow::Owned(steps.into_iter().collect()))
}

/// A new key from a path, which has the form that `paths` shows.
pub(super) fn key_in_path(key: &str) -> String {
    if is_calculated(key) {
        key.to_string()
    } else {
        written_key(key)
    }
}

/// Stops at a `${` that nobody can read.
pub(super) fn check_keys(steps: &[Step]) -> Result<()> {
    let has_mistake = |key: &&str| key.contains(['$', '%']) && !is_hcl_value(&written(key, false));
    match steps.iter().filter_map(Step::as_key).find(has_mistake) {
        Some(key) => {
            let message = format!("{key} cannot be a key, because a ${{ or %{{ in it starts nothing that HCL can read");
            Err(Problem::new(
                "wrong-key",
                message,
                "write $${ or %%{ if it is only a text",
            ))
        }
        None => Ok(()),
    }
}

/// The end of the line, also behind a comment that goes on.
pub(super) fn comments_end(tree: &Tree, at: usize) -> usize {
    let mut end = line_end(tree.text(), at);
    let comments = tree.all_comments();
    let goes_on = |end: usize| {
        let mut comments = comments.iter().map(|comment| comment.span);
        comments.find(|span| (span.start as usize) < end && end < span.end as usize)
    };
    while let Some(comment) = goes_on(end) {
        end = line_end(tree.text(), comment.end as usize);
    }
    end
}

/// The end of the comment that starts here.
fn comment_end(text: &str, at: usize) -> Option<usize> {
    let rest = text.get(at..)?;
    if rest.starts_with('#') || rest.starts_with("//") {
        return Some(line_end(text, at));
    }
    let inside = rest.strip_prefix("/*")?;
    Some(inside.find("*/").map_or(text.len(), |end| at + end + 4))
}

/// Such as the comments between a bracket and the `for` in it.
fn without_comments_above(text: &str) -> &str {
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches([' ', '\t', '\r', '\n']);
        match comment_end(rest, 0).filter(|end| *end > 0) {
            Some(end) => rest = slice(rest, end, rest.len()),
            None => return rest,
        }
    }
}

/// The end of the text in quotes that starts here, with everything in its `${ }`.
fn quote_end(text: &str, start: usize, depth: usize) -> Read<usize> {
    let bytes = text.as_bytes();
    let mut at = start + 1;
    loop {
        at = match (bytes.get(at), bytes.get(at + 1)) {
            (None | Some(b'\n'), _) => {
                return wrong(
                    start,
                    "unclosed-quote",
                    "this text does not end",
                    "add the closing quote",
                );
            }
            (Some(b'"'), _) => return Ok(at + 1),
            (Some(b'\\'), _) => at + 2,
            _ => after_letter(text, at, depth)?,
        };
    }
}

/// Goes one letter further in a text, or over a whole `${ }`. `$${` is no start of one.
fn after_letter(text: &str, at: usize, depth: usize) -> Read<usize> {
    let rest = text.as_bytes().get(at..).unwrap_or_default();
    match rest {
        [b'$', b'$', b'{', ..] | [b'%', b'%', b'{', ..] => Ok(at + 3),
        [b'$' | b'%', b'{', ..] => Ok(skip(text, at + 2, b"}", depth + 1)?.at + 1),
        _ => Ok(at + 1),
    }
}

/// `<<END`, its lines and the line with the end mark.
struct Heredoc {
    /// The start of the first line.
    body: usize,
    /// The start of the line with the end mark.
    last_line: usize,
    end: usize,
    is_indented: bool,
}

fn heredoc(text: &str, at: usize) -> Option<Heredoc> {
    let rest = text.get(at..)?.strip_prefix("<<")?;
    let name = rest.strip_prefix('-');
    let is_indented = name.is_some();
    let name = name.unwrap_or(rest);
    let name = name.get(..name_length(name)).filter(|name| !name.is_empty())?;
    let body = next_line(text, at);
    if slice(text, at, body).trim_end().len() != 2 + usize::from(is_indented) + name.len() {
        return None;
    }
    let mut last_line = body;
    for line in lines(slice(text, body, text.len())) {
        let blanks = line.len() - line.trim_start_matches([' ', '\t']).len();
        if line.trim_matches([' ', '\t', '\r', '\n']) == name {
            return Some(Heredoc {
                body,
                last_line,
                end: last_line + blanks + name.len(),
                is_indented,
            });
        }
        last_line += line.len();
    }
    None
}

/// Finds a mistake in the `${ }` of its lines.
fn check_templates(text: &str, heredoc: &Heredoc, depth: usize) -> Read {
    let body = slice(text, 0, heredoc.last_line);
    let mut at = heredoc.body;
    while at < body.len() {
        at = after_letter(body, at, depth)?;
    }
    Ok(())
}

/// True if it ends with the mark of a `<<END`. Nothing can follow on this line.
pub(super) fn ends_with_mark(value: &str) -> bool {
    let last = value.rsplit_once('\n').map(|(_, last)| last.trim());
    value.contains("<<") && last.is_some_and(is_name)
}

struct Skipped {
    /// The end of the last thing that is no blank and no comment.
    end: usize,
    /// Where it stopped.
    at: usize,
}

/// Goes to the end of an expression: to one of these letters outside of all brackets, or to the end of the text.
fn skip(text: &str, start: usize, ends: &[u8], depth: usize) -> Read<Skipped> {
    if depth > DEEPEST {
        return wrong(start, "too-deep", "this expression has too many levels", "");
    }
    let bytes = text.as_bytes();
    let (mut at, mut end) = (start, start);
    let mut open: Vec<(u8, usize)> = Vec::new();
    while let Some(byte) = bytes.get(at) {
        if open.is_empty() && ends.contains(byte) {
            return Ok(Skipped { end, at });
        }
        if let Some(comment) = comment_end(text, at) {
            at = comment;
            continue;
        }
        at = match byte {
            b' ' | b'\t' | b'\r' | b'\n' => {
                at += 1;
                continue;
            }
            b'"' => quote_end(text, at, depth)?,
            b'<' if text.get(at..).is_some_and(|rest| rest.starts_with("<<")) => match heredoc(text, at) {
                Some(found) => {
                    check_templates(text, &found, depth)?;
                    found.end
                }
                None => {
                    return wrong(
                        at,
                        "unclosed-heredoc",
                        "this text does not end",
                        "add its end mark on a line of its own",
                    );
                }
            },
            b'(' | b'[' | b'{' => {
                let close = match byte {
                    b'(' => b')',
                    b'[' => b']',
                    _ => b'}',
                };
                open.push((close, at));
                at + 1
            }
            b')' | b']' | b'}' => match open.pop() {
                Some((close, _)) if close == *byte => at + 1,
                Some((_, start)) => {
                    return wrong(
                        start,
                        "unclosed-bracket",
                        "this bracket is not closed",
                        "add the closing bracket",
                    );
                }
                None => {
                    return wrong(
                        at,
                        "wrong-bracket",
                        "this bracket closes nothing",
                        "remove it or open it first",
                    );
                }
            },
            _ => at + 1,
        };
        end = at;
    }
    match open.last() {
        Some((_, start)) => wrong(
            *start,
            "unclosed-bracket",
            "this bracket is not closed",
            "add the closing bracket",
        ),
        None if ends == b"}" => wrong(start, "unclosed-bracket", "this ${ is not closed", "add the closing }"),
        None => Ok(Skipped { end, at }),
    }
}

impl Reader<'_> {
    pub(super) fn read_hcl(&mut self, root: NodeId) -> Read {
        self.body(root, None)
    }

    fn hcl_comments(&mut self) -> Read {
        self.blanks();
        while let Some(end) = comment_end(self.text, self.at) {
            if slice(self.text, self.at, self.at + 2) == "/*" && !slice(self.text, self.at, end).ends_with("*/") {
                return wrong(self.at, "unclosed-comment", "this comment does not end", "add */");
            }
            self.token(TokenKind::Comment, end);
            self.blanks();
        }
        Ok(())
    }

    fn hcl_lines(&mut self) -> Read {
        self.hcl_comments()?;
        while self.line_break() {
            self.hcl_comments()?;
        }
        Ok(())
    }

    /// The lines of the file or of a block, up to its `}`.
    fn body(&mut self, table: NodeId, open: Option<usize>) -> Read {
        loop {
            self.hcl_lines()?;
            match (self.peek(), open) {
                (None, None) => return Ok(()),
                (None, Some(start)) => {
                    return wrong(
                        start,
                        "unclosed-bracket",
                        "this block is not closed",
                        "add the closing }",
                    );
                }
                (Some(b'}'), Some(_)) => return Ok(()),
                _ => self.statement(table)?,
            }
            self.hcl_comments()?;
            let is_end = self.peek() == Some(b'}') && open.is_some();
            if self.peek().is_some() && !is_end && !self.line_break() {
                let hint = "start a new line for the next name";
                return wrong(self.at, "text-after-value", "something follows on the same line", hint);
            }
        }
    }

    /// `name = value`, or a block with its labels.
    fn statement(&mut self, table: NodeId) -> Read {
        let start = self.at;
        let mut keys = Vec::new();
        loop {
            self.blanks();
            let at = self.at;
            let length = name_length(self.rest());
            let style = match self.peek() {
                Some(b'"') if !keys.is_empty() => {
                    let end = quote_end(self.text, at, 0)?;
                    self.token(TokenKind::Double, end);
                    Style::Double
                }
                Some(b'{') if !keys.is_empty() => return self.block(table, start, &keys),
                Some(b'=') if keys.len() == 1 => break,
                _ if length > 0 => {
                    self.token(TokenKind::Plain, at + length);
                    Style::Plain
                }
                _ => {
                    let hint = "write name = value, or a block such as resource \"a\" \"b\" { }";
                    return wrong(at, "wrong-key", "a name, a = or a { is missing here", hint);
                }
            };
            keys.push(self.add(Kind::Scalar, style, Span::new(at, self.at)));
        }
        self.mark(TokenKind::Equals);
        let Some(key) = keys.first().copied() else {
            return Ok(());
        };
        let name = (table, self.name(key));
        if self.keys.contains_key(&name) {
            return self.twice(key);
        }
        self.append(table, key);
        let value = self.expression(table, b"\n}")?;
        self.keys.insert(name, value);
        let statement = self.state(false, Span::new(start, self.at), &keys, value);
        self.layout.statements.push(statement);
        Ok(())
    }

    fn block(&mut self, table: NodeId, start: usize, keys: &[NodeId]) -> Read {
        let open = self.at;
        self.mark(TokenKind::OpenMap);
        let Some((last, around)) = keys.split_last() else {
            return Ok(());
        };
        let mut table = table;
        for key in around {
            table = self.table_around(table, *key)?;
        }
        let name = (table, self.name(*last));
        let span = Span::new(open, open);
        let known = self.keys.get(&name).copied();
        let node = match known.map(|known| (known, self.layout.origins.get(&known).copied())) {
            None => {
                self.append(table, *last);
                let node = self.add_table(table, span, Origin::Header)?;
                self.keys.insert(name, node);
                node
            }
            Some((list, Some(Origin::Tables))) => self.add_table(list, span, Origin::Header)?,
            Some((first, Some(Origin::Header))) => {
                let list = self.make_list(first);
                self.keys.insert(name, list);
                self.add_table(list, span, Origin::Header)?
            }
            _ => return self.twice(*last),
        };
        self.body(node, Some(open))?;
        self.mark(TokenKind::CloseMap);
        self.nodes[node].span.end = offset(self.at);
        let statement = self.state(true, Span::new(start, self.at), keys, node);
        self.layout.statements.push(statement);
        Ok(())
    }

    /// A second block of the same name makes a list of both.
    fn make_list(&mut self, first: NodeId) -> NodeId {
        let node = self.nodes[first];
        let list = self.add(Kind::List, Style::Block, node.span);
        self.layout.origins.insert(list, Origin::Tables);
        self.nodes[list].parent = node.parent;
        self.nodes[list].next = node.next;
        (self.nodes[list].first, self.nodes[list].last) = (Some(first), Some(first));
        (self.nodes[first].parent, self.nodes[first].next) = (Some(list), None);
        if let Some(parent) = node.parent {
            let mut before = self.nodes[parent].first;
            while let Some(id) = before {
                before = self.nodes[id].next;
                if before == Some(first) {
                    self.nodes[id].next = Some(list);
                }
            }
            if self.nodes[parent].last == Some(first) {
                self.nodes[parent].last = Some(list);
            }
        }
        list
    }

    /// Reads a value up to one of these letters.
    fn expression(&mut self, parent: NodeId, ends: &[u8]) -> Read<NodeId> {
        self.hcl_comments()?;
        let start = self.at;
        let end = skip(self.text, start, ends, 0)?.end;
        if end == start {
            return wrong(
                start,
                "missing-value",
                "a value is missing here",
                "write \"\" for an empty text",
            );
        }
        let raw = slice(self.text, start, end);
        for (open, kind, close) in [('[', Kind::List, b"]"), ('{', Kind::Map, b"}")] {
            if !raw.starts_with(open) {
                continue;
            }
            let is_whole = skip(self.text, start + 1, close, 0)?.at + 1 == end;
            let first = without_comments_above(raw.get(1..).unwrap_or_default());
            if is_whole && first.get(..name_length(first)) != Some("for") {
                return self.hcl_brackets(parent, kind);
            }
        }
        let is_text = raw.starts_with('"') && quote_end(self.text, start, 0)? == end;
        let is_heredoc = heredoc(self.text, start).is_some_and(|found| found.end == end);
        let (style, token) = match () {
            () if is_text => (Style::Double, TokenKind::Double),
            () if is_heredoc => (Style::Literal, TokenKind::BlockText),
            () => (Style::Plain, TokenKind::Plain),
        };
        self.token(token, end);
        let node = self.add(Kind::Scalar, style, Span::new(start, end));
        self.append(parent, node);
        Ok(node)
    }

    fn hcl_brackets(&mut self, parent: NodeId, kind: Kind) -> Read<NodeId> {
        let start = self.at;
        let is_map = kind == Kind::Map;
        let (open, close, end) = if is_map {
            (TokenKind::OpenMap, TokenKind::CloseMap, b'}')
        } else {
            (TokenKind::OpenList, TokenKind::CloseList, b']')
        };
        self.mark(open);
        let node = self.add(kind, Style::Flow, Span::new(start, start));
        self.append(parent, node);
        self.deeper(parent, node)?;
        loop {
            self.hcl_lines()?;
            if self.peek() == Some(end) {
                break;
            }
            if is_map {
                let key = self.object_key()?;
                self.append(node, key);
                self.expression(node, b"\n,}")?;
            } else {
                self.expression(node, b",]")?;
            }
            let at = self.at;
            self.hcl_lines()?;
            let has_line = slice(self.text, at, self.at).contains('\n');
            match self.peek() {
                Some(b',') => self.mark(TokenKind::Comma),
                Some(byte) if byte == end || is_map && has_line => {}
                _ => {
                    return wrong(
                        self.at,
                        "missing-comma",
                        "a comma is missing here",
                        "put one between two values",
                    );
                }
            }
        }
        self.mark(close);
        self.nodes[node].span.end = offset(self.at);
        self.layout.origins.insert(node, Origin::Inline);
        Ok(node)
    }

    /// `a =`, `"a" =`, `(var.a) =` or the same with a colon.
    fn object_key(&mut self) -> Read<NodeId> {
        let start = self.at;
        let end = skip(self.text, start, b"=:\n,}", 0)?.end;
        let is_text = self.peek() == Some(b'"') && quote_end(self.text, start, 0)? == end;
        let (style, token) = if is_text {
            (Style::Double, TokenKind::Double)
        } else {
            (Style::Plain, TokenKind::Plain)
        };
        self.token(token, end);
        self.hcl_comments()?;
        let mark = match self.peek() {
            Some(b'=') if end > start => TokenKind::Equals,
            Some(b':') if end > start => TokenKind::Colon,
            _ => {
                return wrong(
                    self.at,
                    "missing-equals",
                    "a = is missing after the key",
                    "write key = value",
                );
            }
        };
        self.mark(mark);
        Ok(self.add(Kind::Scalar, style, Span::new(start, end)))
    }
}

/// How the scalar is meant, for people and for the proof.
pub(super) fn kind_of(raw: &str) -> &'static str {
    let is_number = |raw: &str| {
        let digits = raw.strip_prefix('-').unwrap_or(raw);
        digits.starts_with(|first: char| first.is_ascii_digit()) && digits.parse::<f64>().is_ok()
    };
    match raw {
        "true" | "false" => "true or false",
        "null" => "null",
        _ if raw.starts_with("<<") => "a text",
        _ if raw.starts_with('"') && quote_end(raw, 0, 0).is_ok_and(|end| end == raw.len()) => "a text",
        _ if is_number(raw) => "a number",
        _ => "an expression",
    }
}

/// An expression without its comments and its layout, to compare two of them. Blanks count only between two words, and a
/// line break only where it can separate the entries of a map.
fn without_layout(text: &str) -> String {
    let is_word = |letter: char| letter.is_alphanumeric() || matches!(letter, '_' | '-' | '.' | '"');
    let mut result = String::new();
    let mut gap = None;
    let mut at = 0;
    while let Some(first) = slice(text, at, text.len()).chars().next() {
        if let Some(end) = comment_end(text, at) {
            gap = gap.or(Some(' '));
            at = end;
            continue;
        }
        if first.is_whitespace() {
            gap = if first == '\n' { Some(first) } else { gap.or(Some(' ')) };
            at += first.len_utf8();
            continue;
        }
        if let Some(found) = heredoc(text, at) {
            result.push_str(&format!("<<\n{}>>", long_text(text, &found)));
            gap = None;
            at = found.end;
            continue;
        }
        let quote = (first == '"').then(|| quote_end(text, at, 0).ok()).flatten();
        let end = match quote {
            Some(end) => Some(end),
            None => Some(at + name_length(slice(text, at, text.len()))).filter(|end| *end > at),
        };
        let end = end.unwrap_or(at + first.len_utf8());
        let last = result.chars().next_back();
        let is_between = match gap.take() {
            Some('\n') => {
                !last.is_none_or(|last| ",([{?:=+*/%&|<>!".contains(last)) && !")]},?:=+*/%&|<>".contains(first)
            }
            Some(_) => last.is_some_and(is_word) && is_word(first),
            None => false,
        };
        if is_between {
            result.push(' ');
        }
        if quote.is_some() {
            result.push_str(&text_without_layout(slice(text, at, end)));
        } else {
            result.push_str(slice(text, at, end));
        }
        at = end;
    }
    result
}

/// The same for each `${ }` in a text.
fn text_without_layout(text: &str) -> String {
    let piece = |(is_template, piece): (bool, &str)| {
        let inside = piece.get(2..piece.len().saturating_sub(1)).unwrap_or_default();
        if is_template && !takes_blanks(inside) {
            format!("{}{}}}", slice(piece, 0, 2), without_layout(inside))
        } else {
            piece.to_string()
        }
    };
    pieces(text).into_iter().map(piece).collect()
}

/// True for the marks in `${~ x ~}`, which take away the blanks around it.
fn takes_blanks(inside: &str) -> bool {
    inside.starts_with('~') || inside.ends_with('~')
}

/// An expression as Terraform writes it in JSON. The end mark of a long text needs a line of its own.
pub(super) fn in_braces(expression: &str) -> String {
    let end = if ends_with_mark(expression) { "\n" } else { "" };
    format!("${{{expression}{end}}}")
}

/// The expression in a text that is only `${ }`, which means the same without the quotes.
pub(super) fn only_expression(text: &str) -> Option<&str> {
    let inside = text.strip_prefix("${")?.strip_suffix('}')?;
    let is_whole = |text: &str| after_letter(text, 0, 0).is_ok_and(|end| end == text.len());
    // hcl2json writes no line break behind the end mark of a long text
    let is_whole = is_whole(text) || ends_with_mark(inside) && is_whole(&in_braces(inside));
    (is_whole && !takes_blanks(inside)).then(|| inside.trim())
}

/// The same for a value with an expression in it, `None` for any other. A mark in front tells `var.x` from the text
/// "var.x", and `"${var.x}"` means the same as `var.x`.
pub(super) fn meaning(raw: &str, value: &str) -> Option<String> {
    let mark = |text: &str| format!("\0{}", without_layout(text));
    match kind_of(raw) {
        "an expression" => return Some(mark(raw)),
        "a text" if value.contains("${") || value.contains("%{") => {}
        _ => return None,
    }
    if let Some(only) = only_expression(value) {
        return Some(mark(only));
    }
    Some(text_without_layout(value))
}

/// The text of a scalar. `${ }` stays as it is written, also in a text.
pub(super) fn value<'text>(node: &Node, raw: &'text str) -> Cow<'text, str> {
    match node.style {
        Style::Double => text_of(raw),
        Style::Literal => heredoc(raw, 0).map_or(Cow::Borrowed(raw), |found| Cow::Owned(long_text(raw, &found))),
        _ => Cow::Borrowed(raw),
    }
}

/// The text between the marks.
fn long_text(text: &str, found: &Heredoc) -> String {
    let body = slice(text, found.body, found.last_line);
    let margin = if found.is_indented { margin_of(body) } else { 0 };
    let line = |line: &str| {
        let start = if line.trim().is_empty() { 0 } else { margin };
        slice(line, start, line.len()).replace("\r\n", "\n")
    };
    text_lines(body).into_iter().map(line).collect()
}

/// A name or a text in quotes.
pub(super) fn text_of(raw: &str) -> Cow<'_, str> {
    match raw.strip_prefix('"').and_then(|raw| raw.strip_suffix('"')) {
        Some(inside) if inside.contains('\\') => Cow::Owned(without_escapes(inside)),
        Some(inside) => Cow::Borrowed(inside),
        None => Cow::Borrowed(raw),
    }
}

/// The lines of a long text. A line break in `${ }` is a part of the expression.
fn text_lines(body: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let (mut start, mut at) = (0, 0);
    while at < body.len() {
        let is_end = body.as_bytes().get(at) == Some(&b'\n');
        at = after_letter(body, at, 0).unwrap_or(at + 1);
        if is_end || at >= body.len() {
            found.push(slice(body, start, at));
            start = at;
        }
    }
    found
}

fn margin_of(body: &str) -> usize {
    let filled = text_lines(body).into_iter().filter(|line| !line.trim().is_empty());
    let blanks = filled.map(|line| line.len() - line.trim_start_matches([' ', '\t']).len());
    blanks.min().unwrap_or(0)
}

/// Cuts a text into what is written and its `${ }`.
fn pieces(text: &str) -> Vec<(bool, &str)> {
    let mut found = Vec::new();
    let (mut start, mut at) = (0, 0);
    while at < text.len() {
        let next = match text.as_bytes().get(at) {
            Some(b'\\') => at + 2,
            _ => after_letter(text, at, 0).unwrap_or(at + 1),
        };
        let is_template = slice(text, at, next).ends_with('}');
        let is_template = is_template && slice(text, at, next).starts_with(['$', '%']) && next > at + 1;
        if is_template {
            found.extend([(false, slice(text, start, at)), (true, slice(text, at, next))]);
            start = next;
        }
        at = next;
    }
    found.push((false, slice(text, start, text.len())));
    found
}

fn without_escapes(inside: &str) -> String {
    let piece = |(is_template, piece): (bool, &str)| match is_template {
        true => piece.to_string(),
        false => unescaped(piece).unwrap_or_else(|| piece.to_string()),
    };
    pieces(inside).into_iter().map(piece).collect()
}

/// The same text for a place where `${` and `%{` would start something.
fn without_templates(text: &str) -> String {
    text.replace("${", "$${").replace("%{", "%%{")
}

/// A text in quotes. With `is_literal`, `${` means nothing and gets another `$`.
pub(super) fn written(text: &str, is_literal: bool) -> String {
    let escaped = |text: &str| {
        let text = text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
        text.replace('\r', "\\r").replace('\t', "\\t")
    };
    if is_literal {
        return format!("\"{}\"", without_templates(&escaped(text)));
    }
    // a \ in a new text is a letter, so only ${ } matters here
    let mut result = String::from("\"");
    let mut rest = text;
    while let Some(at) = rest.find(['$', '%']) {
        let end = after_letter(rest, at, 0).unwrap_or(at + 1);
        result.push_str(&escaped(slice(rest, 0, at)));
        result.push_str(slice(rest, at, end));
        rest = slice(rest, end, rest.len());
    }
    result + &escaped(rest) + "\""
}

/// The new lines of a heredoc, with its margin and its end mark. `is_literal` is the same as in [`written`].
pub(super) fn in_heredoc(old: &str, text: &str, newline: &str, is_literal: bool) -> Option<String> {
    let found = heredoc(old, 0).filter(|_| text.ends_with('\n') && !text.contains('\r'))?;
    let text = &if is_literal {
        without_templates(text)
    } else {
        text.to_string()
    };
    let mark = slice(old, found.last_line, found.end).trim();
    if text_lines(text).iter().any(|line| line.trim() == mark) {
        return None;
    }
    let body = slice(old, found.body, found.last_line);
    // Terraform would take a margin of the new text for the one of the file
    let mut filled = text_lines(text)
        .into_iter()
        .filter(|line| !line.trim().is_empty())
        .peekable();
    let has_margin = filled.peek().is_some() && filled.all(|line| line.starts_with(char::is_whitespace));
    let start = slice(old, 0, found.body);
    let start = if has_margin {
        start.replacen("<<-", "<<", 1)
    } else {
        start.to_string()
    };
    let margin = if found.is_indented && !has_margin {
        text_lines(body)
            .into_iter()
            .find(|line| !line.trim().is_empty())
            .map_or("", |line| slice(line, 0, margin_of(body)))
    } else {
        ""
    };
    let line = |line: &str| {
        let line = line.trim_end_matches('\n');
        let margin = if line.trim().is_empty() { "" } else { margin };
        format!("{margin}{}{newline}", line.replace('\n', newline))
    };
    let new: String = text_lines(text).into_iter().map(line).collect();
    Some(format!("{start}{new}{}", slice(old, found.last_line, old.len())))
}

/// The first names of a reference such as `var.size`.
const ROOTS: [&str; 16] = [
    "var",
    "local",
    "module",
    "each",
    "count",
    "path",
    "self",
    "terraform",
    "data",
    "dependency",
    "include",
    "values",
    "feature",
    "source",
    "build",
    "inputs",
];

/// The first name of `var.x` or `aws_instance.web.id`, also behind a `!` or a `-`.
fn root_of(text: &str) -> Option<&str> {
    let text = text.trim_start_matches(['!', '-']);
    let (name, rest) = text.split_at_checked(name_length(text))?;
    let is_path = rest.starts_with('[')
        || rest.strip_prefix('.').is_some_and(|rest| {
            rest.starts_with(|first: char| first.is_alphanumeric() || first == '_' || first == '*')
        });
    (is_path && (ROOTS.contains(&name) || name.contains('_'))).then_some(name)
}

/// The first name of something that can also be a text, such as `my_file.txt`.
pub(super) fn unsure_root(text: &str) -> Option<&str> {
    root_of(text).filter(|root| !["var", "local", "module", "each"].contains(root))
}

/// True if a value without quotes means an expression and not a text, such as `var.x`, `[1, 2]` or `5 * var.x`.
pub(super) fn is_expression(text: &str) -> bool {
    let text = text.trim();
    let is_call = || {
        let name = text.split('(').next().unwrap_or_default();
        name.len() < text.len() && is_name(&name.replace("::", "_"))
    };
    let has_reference = || {
        let mut words =
            text.split(|letter: char| !letter.is_alphanumeric() && !matches!(letter, '_' | '-' | '.' | '['));
        let is_reference =
            |word: &str| root_of(word).is_some_and(|root| ["var", "local", "module", "each"].contains(&root));
        !text.contains("${") && words.any(is_reference)
    };
    text.starts_with(['[', '{', '(', '"'])
        || text.starts_with("<<")
        || kind_of(text) != "an expression"
        || is_call()
        || root_of(text).is_some()
        || has_reference()
}

/// The same where Terraform wants something special, such as a type.
pub(super) fn is_expression_at(dialect: Dialect, path: &Path, text: &str) -> bool {
    let keys: Vec<&str> = path.steps().iter().filter_map(Step::as_key).collect();
    if dialect == Dialect::Hcl(Hcl::Variables) && kind_of(text) == "an expression" {
        return text.trim_start().starts_with(['[', '{']);
    }
    if matches!(keys.last(), Some(&("version" | "required_version"))) && kind_of(text) == "a number" {
        return false;
    }
    let wants_name = matches!(
        keys.as_slice(),
        ["variable", _, "type"]
            | ["module", _, "providers", _]
            | ["resource" | "data" | "ephemeral", _, _, "provider"]
            | [.., "lifecycle", "ignore_changes"]
            | ["moved" | "import" | "removed", "from" | "to" | "provider"]
            | ["resource", _, _, "provisioner", _, "when" | "on_failure"]
    );
    let is_reference = |text: &str| text.split('.').all(is_name);
    wants_name && dialect == Dialect::Hcl(Hcl::Terraform) && is_reference(text) || is_expression(text)
}

/// The body of a block without its braces and its margin.
pub(super) fn shown_block(raw: &str) -> String {
    let inside = raw
        .strip_prefix('{')
        .and_then(|raw| raw.strip_suffix('}'))
        .unwrap_or(raw);
    if !inside.contains('\n') {
        return format!("{}\n", inside.trim());
    }
    let first = next_line(inside, 0);
    let is_empty = without_comments_above(slice(inside, 0, first)).is_empty();
    let last = line_start_of_text(inside, inside.len());
    let (start, end) = (if is_empty { first } else { 0 }, inside.trim_end().len().max(first));
    if end <= last {
        without_margin(slice(inside, start, last))
    } else {
        without_margin(slice(inside, start, end)) + "\n"
    }
}

/// The lines without the blanks that all of them start with. In a `<<END`, blanks are a part of the text and stay.
pub(super) fn without_margin(text: &str) -> String {
    let texts = long_texts(text);
    let mut end = 0;
    let lines: Vec<(&str, bool)> = lines(text)
        .map(|line| {
            let start = end;
            end += line.len();
            (line, texts.iter().any(|text| text.contains(&start)))
        })
        .collect();
    let blanks = |line: &str| line.len() - line.trim_start_matches([' ', '\t']).len();
    let others = lines
        .iter()
        .filter(|(line, is_text)| !is_text && !line.trim().is_empty());
    let margin = others.map(|(line, _)| blanks(line)).min().unwrap_or(0);
    let shown = lines.iter().map(|(line, is_text)| {
        let gone = if *is_text { 0 } else { margin.min(blanks(line)) };
        slice(line, gone, line.len())
    });
    shown.collect()
}

/// Where the lines of each `<<END` are, without the ones of `<<-END`.
fn long_texts(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        at = match (text.as_bytes().get(at), heredoc(text, at)) {
            (_, Some(long)) => {
                if !long.is_indented {
                    found.push(long.body..long.last_line);
                }
                long.end
            }
            (Some(b'"'), _) => quote_end(text, at, 0).unwrap_or(at + 1),
            _ => comment_end(text, at).unwrap_or(at + 1),
        };
    }
    found
}
