//! Single values: plain, quoted and block text, and aliases.

use super::mistakes::quote_hint;
use super::{Parsed, Parser, Properties, column, fault, is_break, is_flow_mark, is_space};
use crate::text::{excerpt, offset};
use crate::tree::{Kind, NodeId, Style, TokenKind};
use crate::value::escape;

impl Parser<'_> {
    /// Reads a plain or quoted text or an alias. The second value tells whether a colon may follow directly.
    pub(super) fn scalar(&mut self, properties: Properties, is_flow: bool, column: i64) -> Parsed<(NodeId, bool)> {
        let start = self.position;
        let byte = self.byte(start);
        let (kind, style, token, end) = match byte {
            Some(b'"') => (Kind::Scalar, Style::Double, TokenKind::Double, self.double_end(column)?),
            Some(b'\'') => (Kind::Scalar, Style::Single, TokenKind::Single, self.single_end(column)?),
            Some(b'*') => (
                Kind::Alias,
                Style::Plain,
                TokenKind::Alias,
                self.alias_end(properties, is_flow)?,
            ),
            _ => {
                self.check_plain_start(is_flow)?;
                (
                    Kind::Scalar,
                    Style::Plain,
                    TokenKind::Plain,
                    self.plain_end(is_flow, column)?,
                )
            }
        };
        let node = self.add_node(kind, style, properties, start, end);
        if !self.actions.is_empty() {
            let has_seen_action = std::mem::take(&mut self.has_seen_action);
            self.nodes[node].has_action = has_seen_action || self.has_action_between(start, end);
        }
        self.take(token, end);
        Ok((node, matches!(byte, Some(b'"' | b'\''))))
    }

    fn alias_end(&mut self, properties: Properties, is_flow: bool) -> Parsed<usize> {
        let start = self.position;
        let end = self.name_end(start + 1);
        let hint = "put the text in quotes if the * belongs to it";
        if end == start + 1 {
            return fault(start, "empty-alias", "a name is missing after the *", hint);
        }
        if properties.is_any() {
            return fault(
                start,
                "alias-with-property",
                "an alias cannot have an anchor or a tag of its own",
                "remove it",
            );
        }
        if !is_flow && !is_space(self.byte(end)) {
            return fault(
                end,
                "wrong-alias",
                "this character cannot be in the name of an alias",
                hint,
            );
        }
        self.note_unusual_name(start, end);
        Ok(end)
    }

    fn check_plain_start(&mut self, is_flow: bool) -> Parsed {
        let at = self.position;
        let Some(byte) = self.byte(at) else { return Ok(()) };
        let next = self.byte(at + 1);
        let is_wrong = match byte {
            b'-' | b'?' | b':' => is_space(next) || (is_flow && is_flow_mark(next)),
            b'{' => self.action_end(at).is_none(),
            _ => b",[]}#&*!|>'\"%@`".contains(&byte),
        };
        if !is_wrong {
            if is_flow && matches!(byte, b'?' | b':') {
                let message = format!(
                    "some programs read a {} in brackets as the mark of a key",
                    char::from(byte)
                );
                self.note(at, "mark-in-brackets", &message, "put the value in quotes");
            }
            return Ok(());
        }
        let character = char::from(byte);
        match byte {
            b'|' | b'>' => fault(
                at,
                "block-text-in-brackets",
                "a block of text cannot be inside brackets",
                "use quotes",
            ),
            b'-' | b'?' | b':' => fault(
                at,
                "unexpected-character",
                format!("\"{character}\" has no meaning here"),
                "put it in quotes",
            ),
            _ => {
                let message = format!("a value cannot start with {character}");
                let hint = if is_flow {
                    "put the value in quotes".into()
                } else {
                    quote_hint(self.rest_of_line(at))
                };
                fault(at, "reserved-character", message, hint)
            }
        }
    }

    /// The end of the plain text that starts here.
    fn plain_end(&mut self, is_flow: bool, around: i64) -> Parsed<usize> {
        let mut at = self.position;
        let mut end = at;
        loop {
            while let Some(byte) = self.byte(at) {
                match byte {
                    b' ' | b'\t' => {
                        at = self.skip_blanks(at);
                        if self.byte(at) == Some(b'#') {
                            return Ok(end);
                        }
                        continue;
                    }
                    b'\n' | b'\r' => break,
                    b':' if self.is_colon_after_plain(at, is_flow) => return Ok(end),
                    b'{' if let Some(action_end) = self.action_end(at) => {
                        (at, end) = (action_end, action_end);
                        continue;
                    }
                    b',' | b'[' | b']' | b'{' | b'}' if is_flow => return Ok(end),
                    _ => {}
                }
                at += 1;
                end = at;
            }
            let Some(next) = self.next_plain_line(at, is_flow, around)? else {
                return Ok(end);
            };
            at = next;
        }
    }

    fn is_colon_after_plain(&self, at: usize, is_flow: bool) -> bool {
        let next = self.byte(at + 1);
        is_space(next)
            || (is_flow && is_flow_mark(next))
            || (!is_flow && at > self.position && self.has(at + 1, b"{{-") && self.action_line_end(at + 1).is_some())
    }

    /// The first character of the next line that belongs to a plain text.
    fn next_plain_line(&mut self, from: usize, is_flow: bool, around: i64) -> Parsed<Option<usize>> {
        let (mut line, mut at) = (from, from);
        while is_break(self.byte(at)) {
            line = at + self.break_length(at);
            at = self.skip_blanks(line);
        }
        let byte = self.byte(at);
        if matches!(byte, None | Some(b'#')) || (at == line && self.is_mark_at(at)) {
            return Ok(None);
        }
        let spaces = column(self.spaces(line));
        if (!is_flow && spaces <= around) || self.action_line_end(at).is_some() {
            return Ok(None);
        }
        if is_flow && !is_flow_mark(byte) {
            self.flow_margin(at, spaces)?;
        }
        Ok(Some(at))
    }

    /// Checks the start of a new line inside quotes.
    fn quoted_line(&mut self, quote: usize, line: usize, around: i64) -> Parsed<usize> {
        let at = self.skip_blanks(line);
        if is_break(self.byte(at)) || self.is_at_end(at) {
            return Ok(at);
        }
        if at == line && self.is_mark_at(at) {
            let message = "the quote is not closed before the next document";
            return fault(quote, "unclosed-quote", message, "add the missing quote");
        }
        if column(self.spaces(line)) <= around {
            let message = "the lines inside brackets and quotes must be indented further than the key around them";
            self.remark(
                at,
                "flow-indentation",
                message,
                "add a space in front, most programs read it anyway",
            )?;
        }
        Ok(at)
    }

    fn unclosed_quote(&self, quote: usize) -> Parsed<usize> {
        let message = format!("the quote {} is never closed", self.slice(quote, quote + 1));
        let mut below = self.slice(quote, self.bytes.len()).lines().skip(1);
        let hint = if below.any(super::recover::is_like_key) {
            "add the missing quote at the end of this line"
        } else {
            "add the missing quote at the end of the text"
        };
        fault(quote, "unclosed-quote", message, hint)
    }

    fn single_end(&mut self, around: i64) -> Parsed<usize> {
        let start = self.position;
        let mut at = start + 1;
        loop {
            at = match self.byte(at) {
                None => return self.unclosed_quote(start),
                Some(b'\'') if self.byte(at + 1) == Some(b'\'') => at + 2,
                Some(b'\'') => return Ok(at + 1),
                Some(b'\n' | b'\r') => self.quoted_line(start, at + self.break_length(at), around)?,
                Some(b'{') => self.action_end(at).unwrap_or(at + 1),
                Some(_) => at + 1,
            }
        }
    }

    fn double_end(&mut self, around: i64) -> Parsed<usize> {
        let start = self.position;
        let mut at = start + 1;
        loop {
            at = match self.byte(at) {
                None => return self.unclosed_quote(start),
                Some(b'"') => return Ok(at + 1),
                Some(b'\\') if self.is_at_end(at + 1) => return self.unclosed_quote(start),
                Some(b'\\') if is_break(self.byte(at + 1)) => {
                    self.quoted_line(start, at + 1 + self.break_length(at + 1), around)?
                }
                Some(b'\\') => match escape(self.text, at) {
                    Some((_, end)) => end,
                    None => {
                        let letter = self.text.get(at + 1..).and_then(|rest| rest.chars().next());
                        let end = at + 1 + letter.map_or(0, char::len_utf8);
                        let message = format!("{} is not an escape that YAML knows", excerpt(self.slice(at, end)));
                        return fault(
                            at,
                            "wrong-escape",
                            message,
                            "write \\\\ for a backslash, or use single quotes",
                        );
                    }
                },
                Some(b'\n' | b'\r') => self.quoted_line(start, at + self.break_length(at), around)?,
                Some(b'{') => self.action_end(at).unwrap_or(at + 1),
                Some(_) => at + 1,
            }
        }
    }

    /// Reads `|` or `>` with the text below.
    pub(super) fn block_text(&mut self, node: NodeId, around: i64) -> Parsed {
        let (given, keeps_all) = self.block_header()?;
        let start = self.position;
        let mut lines = BlockLines::new(start, given.map(|given| around.max(0) + given), around + 1);
        self.block_lines(&mut lines)?;
        let end = if keeps_all { lines.at } else { lines.end };
        let target_indent = lines.indent.unwrap_or_else(|| {
            let blanks = lines.deepest_blank.map_or(0, |(spaces, _)| spaces);
            blanks.max(around + 1)
        });
        let has_action = lines.has_action || self.has_action_between(start, end);
        let solid_end = self.solid_end;
        if target_indent == 0 && end > start {
            let message = "some programs want at least one space before the text below | and >";
            self.note(start, "text-without-indentation", message, "indent the text");
        }
        let target = &mut self.nodes[node];
        target.indent = u32::try_from(target_indent).unwrap_or(u32::MAX);
        target.has_action = has_action;
        // without any text the node ends with its marks
        let (text_start, text_end) = if end == start {
            (solid_end, solid_end)
        } else {
            (start, end)
        };
        target.text_start = offset(text_start);
        target.span.end = offset(text_end);
        self.take(TokenKind::BlockText, end);
        self.check_tabs_below_block_text()
    }

    /// Reads the line of `|` or `>`. Returns the number for the indentation and whether all line breaks are kept.
    fn block_header(&mut self) -> Parsed<(Option<i64>, bool)> {
        let start = self.position;
        let (mut end, mut given, mut ending) = (start + 1, None, None);
        loop {
            match self.byte(end) {
                Some(digit @ b'1'..=b'9') if given.is_none() => given = Some(i64::from(digit - b'0')),
                Some(mark @ (b'+' | b'-')) if ending.is_none() => ending = Some(mark),
                _ => break,
            }
            end += 1;
        }
        self.take(TokenKind::BlockHeader, end);
        let at = self.skip_blanks(end);
        let is_comment = at > end && self.byte(at) == Some(b'#');
        let action_end = if at > end { self.action_line_end(at) } else { None };
        if !self.is_at_end(at) && !is_break(self.byte(at)) && !is_comment && action_end.is_none() {
            let mark = excerpt(self.slice(start, end));
            if at == end {
                let message = format!("{mark} may only be followed by + or - and a number from 1 to 9");
                let hint = "remove the other characters, or use quotes if this is a value on one line";
                return fault(at, "wrong-block-mark", message, hint);
            }
            let message = format!("nothing may follow {mark} on its line");
            let hint = "start the text on the next line, or use quotes";
            return fault(at, "text-after-block-mark", message, hint);
        }
        self.take(TokenKind::Space, at);
        if let Some(end) = action_end {
            self.take(TokenKind::Template, end);
            self.take(TokenKind::Space, self.skip_blanks(end));
        }
        if self.byte(self.position) == Some(b'#') {
            self.take(TokenKind::Comment, self.line_end(self.position));
        }
        self.take(TokenKind::Break, self.position + self.break_length(self.position));
        Ok((given, ending == Some(b'+')))
    }

    /// Finds the end of the lines that belong to a block of text.
    fn block_lines(&self, lines: &mut BlockLines) -> Parsed {
        while !self.is_at_end(lines.at) {
            let at = lines.at;
            let count = self.spaces(at);
            let (spaces, text) = (column(count), at + count);
            if self.is_at_end(text) || is_break(self.byte(text)) {
                lines.at = text + self.break_length(text);
                match lines.indent {
                    Some(indent) if spaces > indent => lines.end = lines.at,
                    None if lines.deepest_blank.is_none_or(|(deepest, _)| spaces > deepest) => {
                        lines.deepest_blank = Some((spaces, at));
                    }
                    _ => {}
                }
                continue;
            }
            if spaces == 0 && self.is_mark_at(at) {
                break;
            }
            let least = lines.indent.unwrap_or(lines.least_indent);
            if spaces < least {
                let Some(next) = self.after_actions_inside(at, least) else {
                    break;
                };
                (lines.at, lines.end, lines.has_action) = (next, next, true);
                continue;
            }
            if let (None, Some((blanks, blank))) = (lines.indent, lines.deepest_blank)
                && blanks > spaces
            {
                let message = "this empty line has more spaces than the text below it";
                return fault(
                    blank,
                    "blank-line-too-deep",
                    message,
                    "remove the spaces on the empty line",
                );
            }
            lines.indent.get_or_insert(spaces);
            lines.at = self.next_line(text);
            lines.end = lines.at;
        }
        Ok(())
    }

    /// Skips lines with nothing but actions that are followed by more of the text.
    fn after_actions_inside(&self, mut line: usize, indent: i64) -> Option<usize> {
        if self.actions.is_empty() {
            return None;
        }
        let mut has_action = false;
        loop {
            let at = self.skip_blanks(line);
            if self.is_at_end(at) {
                return None;
            }
            if is_break(self.byte(at)) {
                line = at + self.break_length(at);
            } else if let Some(end) = self.action_line_end(at) {
                has_action = true;
                line = self.next_line(end);
            } else {
                return (has_action && column(self.spaces(line)) >= indent).then_some(line);
            }
        }
    }

    /// A tab on the first line after the text is not indentation and no comment either.
    fn check_tabs_below_block_text(&self) -> Parsed {
        let mut line = self.position;
        loop {
            let after = self.skip_blanks(line);
            let margin = line + self.spaces(line);
            if !is_break(self.byte(after)) {
                if self.byte(after) == Some(b'#') && after > margin {
                    let message = "a tab is used for the indentation after a block of text";
                    return fault(margin, "tab", message, "use spaces, YAML does not allow tabs here");
                }
                return Ok(());
            }
            if self.byte(margin) == Some(b'\t') {
                return fault(
                    margin,
                    "tab",
                    "a tab stands on an empty line after a block of text",
                    "remove it",
                );
            }
            line = after + self.break_length(after);
        }
    }
}

/// How far the lines below `|` and `>` are read.
#[derive(Debug)]
struct BlockLines {
    at: usize,
    /// The end of the last line with text.
    end: usize,
    indent: Option<i64>,
    least_indent: i64,
    /// The empty line with the most spaces before the first text.
    deepest_blank: Option<(i64, usize)>,
    has_action: bool,
}

impl BlockLines {
    fn new(start: usize, indent: Option<i64>, least_indent: i64) -> BlockLines {
        BlockLines {
            at: start,
            end: start,
            indent,
            least_indent,
            deepest_blank: None,
            has_action: false,
        }
    }
}
