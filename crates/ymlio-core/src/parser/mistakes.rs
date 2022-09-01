//! Typical mistakes of people: what is wrong in words, and how to go on reading.

use super::{Around, Expected, Finding, Frame, Next, Parsed, Parser, Slot, State, is_break, is_space};
use crate::find::plural;
use crate::text::{Span, excerpt, line_start, offset};
use crate::tree::{Kind, NodeId, Style, TokenKind};

/// Blanks and line breaks. Other characters that Rust calls white belong to the text.
const WHITE: [char; 4] = [' ', '\t', '\n', '\r'];

/// How to write a value that YAML cannot read without quotes.
pub(super) fn quote_hint(value: &str) -> String {
    const LONGEST: usize = 50;
    let value = value.split(" #").next().unwrap_or(value).trim_end_matches(WHITE);
    let quote = if !value.contains(['"', '\\']) {
        '"'
    } else if value.contains('\'') {
        return "put the whole value in quotes".into();
    } else {
        '\''
    };
    if value.len() > LONGEST || value.chars().any(char::is_control) {
        return "put the whole value in quotes".into();
    }
    format!("put the whole value in quotes: {quote}{value}{quote}")
}

/// `<<<<<<< HEAD`, `=======` and the like.
fn is_conflict_mark(line: &str) -> bool {
    ["<<<<<<<", "=======", ">>>>>>>", "|||||||"].iter().any(|mark| {
        line.strip_prefix(mark)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    })
}

/// Spaces that look like normal ones, often copied from a web page.
fn is_foreign_space(character: char) -> bool {
    !character.is_ascii() && character.is_whitespace() || matches!(character, '\u{200B}' | '\u{FEFF}')
}

/// The place of the colon in `port:80`, but not in `https://x`, `80:80`, `a::b` and `C:\x`.
fn colon_without_space(line: &str) -> Option<usize> {
    let colon = line.find(':')?;
    let (key, rest) = (line.get(..colon)?, line.get(colon + 1..)?);
    let is_name = key.starts_with(|first: char| first.is_alphabetic() || matches!(first, '_' | '.' | '/'));
    let is_word = key
        .chars()
        .all(|letter| letter.is_alphanumeric() || matches!(letter, '_' | '-' | '.' | '/'));
    let is_drive = key.len() == 1 && rest.starts_with(['\\', '/']);
    (is_name && is_word && !is_drive && !rest.is_empty() && !rest.starts_with([':', ' ']) && !rest.starts_with("//"))
        .then_some(colon)
}

impl Parser<'_> {
    /// Notes a mistake to go on at the same place. After the last one that is wanted, reading ends.
    pub(super) fn report(&mut self, mut finding: Finding) -> Parsed {
        self.explain(&mut finding);
        if self.problems.len() + 1 >= self.options.most_problems {
            return Err(finding.into());
        }
        self.problems.push(finding);
        Ok(())
    }

    /// The text of the line from here on, without blanks at its end.
    pub(super) fn rest_of_line(&self, at: usize) -> &str {
        self.slice(at, self.line_end(at)).trim_end_matches([' ', '\t'])
    }

    /// Takes tokens back, to read from this place again.
    pub(super) fn go_back(&mut self, at: usize, tokens: usize) {
        let end = self.position;
        self.tokens.truncate(tokens);
        self.line -= self.slice(at, end).matches('\n').count().min(self.line - 1);
        self.line -= self
            .slice(at, end)
            .replace("\r\n", "")
            .matches('\r')
            .count()
            .min(self.line - 1);
        self.position = at;
        self.line_start = line_start(self.text, at);
    }

    /// Why a line without a colon is no key, if it looks like one of the usual mistakes.
    fn why_no_key(&self, start: usize) -> Option<Finding> {
        let line = self.rest_of_line(start);
        let shown = excerpt(line);
        if matches!(line, "---" | "...") {
            let message = format!("the line with {line} has spaces at its start, so it is read as a text");
            return Some(Finding::new(start, "indented-mark", message, "remove the spaces"));
        }
        if let Some(colon) = colon_without_space(line) {
            let (key, value) = line.split_at_checked(colon)?;
            let hint = format!("write {}", excerpt(&format!("{key}: {}", value.get(1..)?)));
            let message = format!("a space is missing after the colon in {shown}");
            return Some(Finding::new(start + colon + 1, "no-space-after-colon", message, hint));
        }
        if let Some(place) = line.find('：') {
            let message = format!("the colon in {shown} is not the normal one");
            return Some(Finding::new(
                start + place,
                "foreign-colon",
                message,
                "write : and a space after it",
            ));
        }
        if line.starts_with("//") || line.starts_with("/*") {
            let message = format!("{shown} is no comment in YAML");
            return Some(Finding::new(
                start,
                "foreign-comment",
                message,
                "start a comment with #",
            ));
        }
        let (key, value) = line.split_once('=')?;
        let is_name = |text: &str| !text.is_empty() && !text.trim_end().contains([' ', '"', '\'', '(', '$']);
        let value = value.trim_start_matches('>').trim_start();
        is_name(key).then(|| {
            let hint = format!("write {}", excerpt(&format!("{}: {value}", key.trim_end())));
            let message = format!("{shown} has an equals sign and not a colon");
            Finding::new(start + key.len(), "equals-sign", message, hint)
        })
    }

    fn foreign_space(&self, start: usize) -> Finding {
        let space = self.rest_of_line(start).chars().next().unwrap_or(' ');
        let message = format!(
            "this line starts with the character U+{:04X}, which looks like a space but is none",
            u32::from(space)
        );
        Finding::new(start, "foreign-space", message, "delete it and type normal spaces")
    }

    /// A text stands where a key should be, but no colon follows.
    pub(super) fn missing_colon(&mut self, node: NodeId, slot: Slot) -> Parsed {
        let start = self.nodes[node].span.start as usize;
        let end = start + self.rest_of_line(start).len().min(self.nodes[node].span.len());
        let is_plain = self.nodes[node].style == Style::Plain && self.nodes[node].kind == Kind::Scalar;
        let below = self.next_content(end);
        let has_value_below = below.is_some_and(|below| {
            let column = super::column(self.spaces(line_start(self.text, below)));
            let is_dash = self.byte(below) == Some(b'-') && is_space(self.byte(below + 1));
            column > slot.column || column == slot.column && is_dash && !self.is_below_item(start)
        });
        let finding = match self.why_no_key(start).filter(|_| is_plain) {
            Some(finding) => finding,
            None if self.is_below_item(start) && !has_value_below => self.missing_dash(start),
            None if self.is_over_item(start) => {
                let message = format!(
                    "a space is missing after the dash of {}",
                    excerpt(self.slice(start, end))
                );
                Finding::new(
                    start + 1,
                    "no-space-after-dash",
                    message,
                    "write a dash, a space and then the value",
                )
            }
            None => {
                let message = format!("a colon is missing after {}", excerpt(self.slice(start, end)));
                let hint = "add a colon and a space after the key, or indent the line if it belongs to the value above";
                Finding::new(end, "missing-colon", message, hint)
            }
        };
        let is_split = finding.code == "no-space-after-colon";
        if is_plain && (is_split || finding.code != "no-space-after-dash" && has_value_below) {
            return self.read_as_key(node, slot, finding);
        }
        Err(finding.into())
    }

    /// The line before is an item in the same column.
    fn is_below_item(&self, start: usize) -> bool {
        let line = line_start(self.text, start);
        let before = line_start(self.text, self.slice(0, line).trim_end_matches(WHITE).len());
        let spaces = self.spaces(before);
        let is_dash = self.byte(before + spaces) == Some(b'-') && is_space(self.byte(before + spaces + 1));
        before < line && spaces == start - line && is_dash
    }

    /// `-443` right below or above an item such as `- 80`.
    fn is_over_item(&self, start: usize) -> bool {
        if self.byte(start) != Some(b'-') || self.byte(start + 1) == Some(b'-') {
            return false;
        }
        let is_item = |at: usize| self.byte(at) == Some(b'-') && is_space(self.byte(at + 1));
        let before = self.slice(0, line_start(self.text, start)).trim_end_matches(WHITE);
        let before = line_start(self.text, before.len());
        let after = self.next_content(self.line_end(start));
        is_item(before + self.spaces(before)) || after.is_some_and(is_item)
    }

    /// The next text after this line that is no comment.
    fn next_content(&self, from: usize) -> Option<usize> {
        let mut line = self.next_line(from);
        while !self.is_at_end(line) {
            let at = self.skip_blanks(line);
            if !is_break(self.byte(at)) && self.byte(at) != Some(b'#') && !self.is_at_end(at) {
                return Some(at);
            }
            line = self.next_line(line);
        }
        None
    }

    /// A colon follows a text of several lines, so its first line is no key and its last line is one.
    pub(super) fn key_over_lines(&mut self, node: NodeId, slot: Slot) -> Parsed {
        let Span { start, .. } = self.nodes[node].span;
        let start = start as usize;
        let first = excerpt(self.rest_of_line(start));
        let is_plain = self.nodes[node].style == Style::Plain && self.nodes[node].kind == Kind::Scalar;
        if !is_plain {
            let message = format!("the key that starts with {first} goes over several lines");
            let hint = "write it on one line, or write \"? \" before it";
            return super::fault(start, "key-over-lines", message, hint);
        }
        if slot.expected.may_open || slot.expected.is_key {
            let finding = self.why_no_key(start);
            if let Some(finding) = finding.filter(|_| slot.expected.is_fresh) {
                return self.missing_colon_or(node, slot, finding);
            }
            let is_item = self.frame().around == Around::BlockList;
            let finding = self.why_no_key(start);
            if let Some(finding) = finding.filter(|finding| is_item && finding.code == "no-space-after-colon") {
                return self.read_as_key(node, slot, finding);
            }
        }
        let is_further_left = !slot.expected.is_key && super::column(self.spaces(self.line_start)) < slot.column;
        if slot.expected.is_fresh && !is_further_left {
            let message = format!("{first} has no colon, so it and the next line are read as one key");
            let hint = "add a colon after it, or put the whole text in quotes";
            return self.missing_colon_or(node, slot, Finding::new(start, "key-over-lines", message, hint));
        }
        // the value ends on the line before, then this line is wrong by its indentation
        let line = self.slice(start, self.line_start).trim_end_matches(WHITE);
        let end = start + line.len();
        self.go_back(start, self.tokens.len().saturating_sub(1));
        self.nodes[node].span.end = offset(end);
        self.take(TokenKind::Plain, end);
        self.complete_value(node, slot)
    }

    fn missing_colon_or(&mut self, node: NodeId, slot: Slot, finding: Finding) -> Parsed {
        if matches!(finding.code, "no-space-after-colon" | "key-over-lines") {
            return self.read_as_key(node, slot, finding);
        }
        Err(finding.into())
    }

    /// Goes on as if the first line of a text were a key with its colon.
    fn read_as_key(&mut self, node: NodeId, slot: Slot, finding: Finding) -> Parsed {
        let start = self.nodes[node].span.start as usize;
        let is_split = finding.code == "no-space-after-colon";
        let end = if is_split {
            finding.at - 1
        } else {
            start + self.rest_of_line(start).len()
        };
        let is_last_token = self
            .tokens
            .last()
            .is_some_and(|token| token.span.start as usize == start);
        if !is_last_token || end <= start {
            return Err(finding.into());
        }
        self.report(finding)?;
        self.go_back(start, self.tokens.len() - 1);
        self.nodes[node].span.end = offset(end);
        self.take(TokenKind::Plain, end);
        if !slot.expected.is_key {
            let map = self.add_node(Kind::Map, Style::Block, slot.outer, slot.start, end);
            self.attach(map);
            self.open(Around::BlockMap, map, slot.column, Next::Entry);
        }
        self.attach(node);
        if is_split {
            self.take(TokenKind::Colon, end + 1);
        }
        self.expect_map_value(slot.column, false);
        Ok(())
    }

    /// A line starts between the columns of the open maps and lists, or deeper than all of them.
    pub(super) fn wrong_column(&mut self, at: usize, spaces: i64) -> Parsed {
        let is_dash = self.byte(at) == Some(b'-') && is_space(self.byte(at + 1));
        let fits = |frame: &Frame| match frame.around {
            Around::BlockList => is_dash,
            Around::BlockMap => !is_dash && self.starts_with_key(at),
            _ => false,
        };
        let mut frame = self.frame();
        let outer = self.frames.iter().rev().nth(1).copied().unwrap_or(Frame::DOCUMENT);
        let is_deeper = spaces > frame.column;
        let mut closes_inner = false;
        if !is_deeper && !fits(&frame) && fits(&outer) {
            (frame, closes_inner) = (outer, true);
        }
        let is_fitting = fits(&frame);
        let first = self
            .odd_first_line(frame, outer, spaces)
            .filter(|_| !closes_inner && is_fitting);
        let finding = match first {
            Some(first) => {
                let [own, below] = [frame.column, spaces].map(spaces_in_words);
                let message = format!("this line has {own}, but the lines below it have {spaces}");
                Finding::new(first, "wrong-indentation", message, format!("use {below}"))
            }
            None => self.wrong_indentation(at, spaces, frame),
        };
        if !is_fitting {
            return Err(finding.into());
        }
        self.report(finding)?;
        if closes_inner {
            self.close_block();
        }
        let (like_this, like_first) = self.votes_below(frame.column, spaces);
        if first.is_some() || like_this > like_first {
            self.change_frame(|frame| frame.column = spaces);
        }
        if is_dash {
            self.dash(spaces);
        } else {
            self.expect_key(spaces);
        }
        Ok(())
    }

    pub(super) fn expect_key(&mut self, column: i64) {
        self.state = State::Node(Expected {
            column,
            may_open: false,
            is_fresh: true,
            may_be_list_below_key: false,
            is_key: true,
        });
    }

    fn wrong_indentation(&self, at: usize, spaces: i64, frame: Frame) -> Finding {
        let (own, wanted) = (spaces_in_words(spaces), spaces_in_words(frame.column));
        let is_list = frame.around == Around::BlockList;
        let what = if is_list { "items" } else { "keys" };
        let above = frame
            .node
            .and_then(|node| self.nodes[node].last)
            .map(|last| self.nodes[last]);
        let block = above.filter(|above| matches!(above.style, Style::Literal | Style::Folded));
        let plain = above.filter(|above| above.style == Style::Plain && above.kind == Kind::Scalar);
        if let Some(block) = block.filter(|_| spaces > frame.column) {
            let first = spaces_in_words(block.indent.into());
            let message = format!("this line has {own}, but the text above it starts with {first}");
            let hint = format!("use at least {first} if it belongs to the text, or {wanted} if it does not");
            return Finding::new(at, "wrong-indentation", message, hint);
        }
        let mut hint = format!("use {wanted}, like the {what} before it");
        if self.is_after_action() {
            hint.push_str(", because the text of every branch has to fit to the text around it");
        }
        let message = match plain.filter(|_| spaces > frame.column) {
            Some(plain) => {
                let value = excerpt(self.rest_of_line(plain.span.start as usize));
                if is_list && self.starts_with_key(at) {
                    hint = format!("write a colon after {value} if this line belongs to it");
                }
                format!("this line has {own}, so it is read as a part of the value {value} above")
            }
            None => format!("this line has {own}, but the {what} before it have {}", frame.column),
        };
        Finding::new(at, "wrong-indentation", message, hint)
    }

    /// A line stands among the items of a list without a dash.
    pub(super) fn missing_dash(&self, at: usize) -> Finding {
        if self.is_over_item(at) {
            let message = format!(
                "a space is missing after the dash of {}",
                excerpt(self.rest_of_line(at))
            );
            return Finding::new(
                at + 1,
                "no-space-after-dash",
                message,
                "write a dash, a space and then the value",
            );
        }
        let message = "this line is among the items of a list, but it has no dash";
        let mut hint = String::from("write \"- \" before it, or use more spaces if it belongs to the item above");
        if self.is_after_action() {
            hint.push_str(", because the text of every branch has to fit to the text around it");
        }
        Finding::new(at, "missing-dash", message, hint)
    }

    /// Only blanks and comments are between this place and the last action of a template.
    pub(super) fn is_after_action(&self) -> bool {
        let is_gap = |kind| matches!(kind, TokenKind::Space | TokenKind::Break | TokenKind::Comment);
        let last = self.tokens.iter().rev().find(|token| !is_gap(token.kind));
        last.is_some_and(|token| token.kind == TokenKind::Template)
    }

    /// Which of two columns the lines below have: the one of the line that is read now, or the one of the map or list.
    fn votes_below(&self, column: i64, spaces: i64) -> (usize, usize) {
        const MOST_LINES: usize = 200;
        let (mut like_this, mut like_first) = (0, 0);
        let mut lowest = spaces;
        let mut next = self.next_content(self.line_start);
        for _ in 0..MOST_LINES {
            let Some(at) = next else { break };
            let found = super::column(self.spaces(line_start(self.text, at)));
            if found < spaces.min(column) {
                break;
            }
            // a deeper line belongs to the line before it
            if found <= lowest {
                lowest = found;
                like_this += usize::from(found == spaces);
                like_first += usize::from(found == column);
            }
            next = self.next_content(at);
        }
        (like_this, like_first)
    }

    /// The first line of a map or a list, if it is the odd one and not the line that is read now.
    fn odd_first_line(&self, frame: Frame, outer: Frame, spaces: i64) -> Option<usize> {
        let first = self.nodes[frame.node?].first?;
        let start = self.nodes[first].outer_start as usize;
        let line = line_start(self.text, start);
        let is_start_of_line = line + self.spaces(line) == start;
        let entry_length = if frame.around == Around::BlockMap { 2 } else { 1 };
        let mut children = std::iter::successors(Some(first), |child| self.nodes[*child].next);
        if !is_start_of_line || frame.column == 0 || children.nth(entry_length).is_some() {
            return None;
        }
        let (like_this, like_first) = self.votes_below(frame.column, spaces);
        let around = if frame.column == outer.column { -1 } else { outer.column };
        let is_usual = |column: i64| {
            if around < 0 {
                column == 0
            } else {
                column - around == self.usual_step()
            }
        };
        let is_odd = like_this > like_first || like_this == like_first && is_usual(spaces) && !is_usual(frame.column);
        is_odd.then_some(start)
    }

    /// By how many spaces the open maps and lists are deeper than the ones around them.
    fn usual_step(&self) -> i64 {
        let columns: Vec<_> = self.frames.iter().map(|frame| frame.column).collect();
        let steps = columns.windows(2).filter_map(|pair| match pair {
            [outer, inner] if inner > outer => Some(inner - outer),
            _ => None,
        });
        let mut steps: Vec<_> = steps.collect();
        // the last one belongs to the line in question
        steps.pop();
        steps.last().copied().unwrap_or(2)
    }

    /// Text follows on the line of a complete value.
    pub(super) fn text_after_value(&self, at: usize) -> Finding {
        let rest = excerpt(self.rest_of_line(at));
        let before = self.tokens.iter().rev().find(|token| token.kind != TokenKind::Space);
        let is_close = before.is_some_and(|token| token.span.end as usize == at);
        let kind = before.map(|token| token.kind);
        let (code, message, hint) = match (kind, self.byte(at)) {
            (_, Some(mark @ (b']' | b'}'))) => {
                let mark = char::from(mark);
                (
                    "extra-bracket",
                    format!("this {mark} closes nothing"),
                    "remove it, or add the bracket that opens it",
                )
            }
            (_, Some(b',')) => (
                "extra-comma",
                "a comma after a value has no meaning here".into(),
                "remove it, or put { } around all the lines as in JSON",
            ),
            (Some(TokenKind::Single), _) if is_close => (
                "quote-in-quotes",
                format!("the single quotes end before {rest}"),
                "write '' for a quote inside of single quotes, or use double quotes around the text",
            ),
            (Some(TokenKind::Double), _) if is_close => (
                "quote-in-quotes",
                format!("the double quotes end before {rest}"),
                "write \\\" for a quote inside of double quotes, or use single quotes around the text",
            ),
            (Some(TokenKind::Single | TokenKind::Double), _) => (
                "text-after-value",
                format!("{rest} stands behind the closing quote"),
                "put the whole value in quotes",
            ),
            (Some(TokenKind::CloseList | TokenKind::CloseMap), _) => (
                "text-after-value",
                format!("{rest} stands behind the closing bracket"),
                "put the whole value in quotes, or start a new line",
            ),
            _ => (
                "text-after-value",
                format!("{rest} does not belong to the value before it"),
                "put the whole value in quotes, or start a new line",
            ),
        };
        Finding::new(at, code, message, hint)
    }

    /// A tab is the indentation of a line. It is read as if it stood in the column of the lines before it.
    pub(super) fn tab(&mut self, at: usize, tab: usize) -> Parsed {
        let finding = Finding::new(tab, "tab", "a tab is used for the indentation", super::block::NO_TABS);
        let Some(depth) = self.depth_of_tab(at) else {
            return Err(finding.into());
        };
        // the lines right below have the same mistake
        let before = self.slice(0, self.line_start).trim_end_matches(['\n', '\r']);
        let before = line_start(self.text, before.len());
        let is_known = self.problems.last().is_some_and(|known| known.code == "tab")
            && self.slice(before, self.skip_blanks(before)).contains('\t');
        if !is_known {
            self.report(finding)?;
        }
        while self.frames.len() > depth {
            self.close_block();
        }
        let frame = self.frame();
        if frame.next == Next::Value {
            self.attach_empty();
        }
        if frame.around == Around::BlockList {
            self.dash(frame.column);
        } else {
            self.expect_key(frame.column);
        }
        Ok(())
    }

    /// How many maps and lists stay open for a line with a tab. The line below tells which of them it belongs to.
    fn depth_of_tab(&self, at: usize) -> Option<usize> {
        let is_dash = self.byte(at) == Some(b'-') && is_space(self.byte(at + 1));
        let wanted = match (is_dash, self.starts_with_key(at)) {
            (true, _) => Around::BlockList,
            (_, true) => Around::BlockMap,
            _ => return None,
        };
        let has_value_below = self.rest_of_line(at).ends_with(':');
        let below = self.next_content(at).map(|below| line_start(self.text, below));
        let below = below.map_or(-1, |line| super::column(self.spaces(line)));
        let is_right = |frame: &Frame| frame.around == wanted && (!has_value_below || frame.column < below);
        let place = self.frames.iter().rposition(is_right);
        place
            .or_else(|| self.frames.iter().rposition(|frame| frame.around == wanted))
            .map(|place| place + 1)
    }

    /// Says it better if the line has a mistake that explains all others.
    pub(super) fn explain(&self, finding: &mut Finding) {
        let line = line_start(self.text, finding.at.min(self.bytes.len()));
        if is_conflict_mark(self.rest_of_line(line)) {
            let hint = "keep one of the two versions and remove the lines with <<<<<<<, ======= and >>>>>>>";
            *finding = Finding::new(
                line,
                "merge-conflict",
                "this line is a mark of a merge conflict in git",
                hint,
            );
            return;
        }
        if self.rest_of_line(line).starts_with("```") {
            let message = "this line is a mark of Markdown, it is no YAML";
            *finding = Finding::new(line, "markdown", message, "remove the lines with ```");
            return;
        }
        let before = self.slice(0, line).trim_end_matches(['\n', '\r', ' ']);
        for line in [line_start(self.text, before.len()), line] {
            if self.rest_of_line(line).starts_with(is_foreign_space) && line != 0 {
                *finding = self.foreign_space(line);
                return;
            }
            let start = line + self.spaces(line);
            let item = self.rest_of_line(start);
            if item.starts_with(['–', '—']) && item.contains(' ') {
                let message = format!("the dash of {} is longer than the normal one", excerpt(item));
                *finding = Finding::new(start, "foreign-dash", message, "write - and a space after it");
                return;
            }
        }
        let dash = line + self.spaces(line);
        let is_word = |at: usize| self.slice(at, self.bytes.len()).starts_with(char::is_alphanumeric);
        if finding.code == "wrong-indentation" && self.byte(dash) == Some(b'-') && is_word(dash + 1) {
            let message = format!(
                "a space is missing after the dash of {}",
                excerpt(self.rest_of_line(dash))
            );
            *finding = Finding::new(
                dash + 1,
                "no-space-after-dash",
                message,
                "write a dash, a space and then the value",
            );
            return;
        }
        let is_gap = |kind| matches!(kind, TokenKind::Space | TokenKind::Break | TokenKind::Comment);
        let last = self
            .tokens
            .iter()
            .rev()
            .find(|token| !is_gap(token.kind) && (token.span.end as usize) <= line);
        let last = last.filter(|_| finding.code != "blank-line-too-deep");
        if last.is_some_and(|token| token.kind == TokenKind::BlockHeader && line > token.span.end as usize) {
            let mark = last.map_or("", |token| {
                self.slice(token.span.start as usize, token.span.end as usize)
            });
            let message = format!("the text below {mark} needs more spaces than the line above it");
            *finding = Finding::new(
                line,
                "text-not-indented",
                message,
                "indent all lines of the text by 2 spaces",
            );
        }
    }
}

/// `1 space` and `2 spaces`.
fn spaces_in_words(count: i64) -> String {
    plural(usize::try_from(count).unwrap_or(0), "space")
}

#[cfg(test)]
mod tests {
    use super::{colon_without_space, quote_hint};

    #[test]
    fn only_a_forgotten_space_counts() {
        for (line, place) in [
            ("port:80", 4),
            ("name:web server", 4),
            ("my-key.x:'a'", 8),
            ("größe:1", 7),
            ("a:b:c", 1),
            ("path:/mnt", 4),
        ] {
            assert_eq!(colon_without_space(line), Some(place), "{line}");
        }
        for line in [
            "https://x",
            "80:80",
            "a::b",
            "C:\\x",
            "a b:c",
            "a:",
            ":80",
            "\"a\":1",
            "12:30",
            "a: b",
        ] {
            assert_eq!(colon_without_space(line), None, "{line}");
        }
    }

    #[test]
    fn hints_show_the_value_in_quotes() {
        assert_eq!(quote_hint("@me # why"), "put the whole value in quotes: \"@me\"");
        assert_eq!(quote_hint("%\"x\""), "put the whole value in quotes: '%\"x\"'");
        assert_eq!(quote_hint("%\"it's\""), "put the whole value in quotes");
        assert_eq!(quote_hint(&"x".repeat(51)), "put the whole value in quotes");
    }
}
