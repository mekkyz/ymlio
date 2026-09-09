//! Flow maps and lists.

use super::{
    Around, Fault, Finding, Frame, Item, Next, Parsed, Parser, Properties, Restart, Slot, State, fault, is_flow_mark,
    is_space,
};
use crate::text::{offset, shown_key};
use crate::tree::{Kind, NodeId, Style, TokenKind};

impl Parser<'_> {
    pub(super) fn open_brackets(&mut self, properties: Properties, slot: Option<Slot>, line: usize) {
        let at = self.position;
        let (kind, around, token) = match self.byte(at) {
            Some(b'{') => (Kind::Map, Around::FlowMap, TokenKind::OpenMap),
            _ => (Kind::List, Around::FlowList, TokenKind::OpenList),
        };
        let node = self.add_node(kind, Style::Flow, properties, at, at + 1);
        self.open(around, node, 0, Next::Entry);
        self.change_frame(|frame| (frame.slot, frame.line) = (slot, line));
        self.take(token, at + 1);
        self.state = State::InBrackets;
    }

    fn close_brackets(&mut self) -> Parsed {
        let frame = self.frame();
        let Some(node) = frame.node else { return Ok(()) };
        let is_map = frame.around == Around::FlowMap;
        self.take(
            if is_map {
                TokenKind::CloseMap
            } else {
                TokenKind::CloseList
            },
            self.position + 1,
        );
        self.nodes[node].span.end = offset(self.position);
        self.frames.pop();
        match frame.slot {
            Some(slot) => self.complete_block_node(node, slot),
            None => {
                self.complete_flow_node(Item {
                    node,
                    line: frame.line,
                    is_closed: true,
                });
                Ok(())
            }
        }
    }

    fn complete_flow_node(&mut self, item: Item) {
        if self.frame().around == Around::FlowList {
            self.change_frame(|frame| (frame.item, frame.next) = (Some(item), Next::Comma));
            return;
        }
        self.change_frame(|frame| frame.is_key_closed = item.is_closed);
        self.attach(item.node);
        self.close_pair();
    }

    /// Closes a pair without braces once it has its value.
    fn close_pair(&mut self) {
        let frame = self.frame();
        if frame.around != Around::FlowPair || frame.next != Next::Comma {
            return;
        }
        if let Some(node) = frame.node {
            self.end_with_last_child(node);
            self.frames.pop();
            self.attach(node);
        }
    }

    fn open_pair(&mut self, start: usize, next: Next) {
        let node = self.add_node(Kind::Map, Style::Flow, Properties::default(), start, start);
        self.nodes[node].is_bare = true;
        self.open(Around::FlowPair, node, 0, next);
    }

    pub(super) fn in_brackets(&mut self) -> Parsed {
        let is_new_line = self.skip_gap()?;
        let at = self.position;
        if self.is_at_end(at) || self.is_mark(at) {
            return self.unclosed(at);
        }
        if is_new_line {
            self.flow_margin(at, self.margin_spaces())?;
        }
        let byte = self.byte(at);
        let frame = self.frame();
        let is_close = byte == Some(if frame.around == Around::FlowMap { b'}' } else { b']' });
        let after = self.byte(at + 1);
        let may_follow_directly = match frame.next {
            Next::Colon => frame.is_key_closed,
            Next::Comma => frame.item.is_some_and(|item| item.is_closed),
            _ => false,
        };
        let is_colon = byte == Some(b':') && (is_space(after) || is_flow_mark(after) || may_follow_directly);
        let is_end = is_close || byte == Some(b',');
        match frame.next {
            Next::Comma => self.after_entry(at, is_close, is_colon),
            Next::Colon if is_colon => {
                self.check_space_after_colon(at, frame.is_key_closed)?;
                self.take(TokenKind::Colon, at + 1);
                self.set_next(Next::Value);
                Ok(())
            }
            Next::Colon if is_end => {
                self.set_next(Next::Value);
                self.attach_empty();
                self.close_pair();
                Ok(())
            }
            Next::Colon if matches!(byte, Some(b']' | b'}')) => self.wrong_close(at),
            Next::Colon => {
                let hint = "write \"key: value\" and a comma between two pairs";
                fault(at, "missing-comma", "a colon or a comma is missing after the key", hint)
            }
            Next::Value if is_end => {
                self.attach_empty();
                self.close_pair();
                Ok(())
            }
            Next::ExplicitKey if is_end || is_colon => {
                self.change_frame(|frame| frame.is_key_closed = false);
                self.attach_empty();
                Ok(())
            }
            Next::Entry if is_close => self.close_brackets(),
            Next::Entry if byte == Some(b',') => {
                fault(at, "extra-comma", "there is nothing before this comma", "remove it")
            }
            Next::Entry => {
                let is_question = byte == Some(b'?') && is_space(after);
                if frame.around == Around::FlowList && (is_question || is_colon) {
                    self.open_pair(at, if is_question { Next::ExplicitKey } else { Next::Entry });
                }
                if is_question {
                    self.take(TokenKind::Question, at + 1);
                    self.set_next(Next::ExplicitKey);
                    return Ok(());
                }
                if is_colon {
                    let message = "some programs refuse a colon without a key before it in brackets";
                    self.note(
                        at,
                        "empty-key-in-brackets",
                        message,
                        "write null as the key, or use quotes",
                    );
                    let key = self.add_node(Kind::Scalar, Style::Empty, Properties::default(), at, at);
                    self.nodes[key].has_action = std::mem::take(&mut self.has_seen_action);
                    self.change_frame(|frame| frame.is_key_closed = false);
                    self.attach(key);
                    return Ok(());
                }
                self.flow_node()
            }
            Next::Value | Next::ExplicitKey => self.flow_node(),
        }
    }

    /// Expects a comma, the end, or a colon that turns the last item into a key.
    fn after_entry(&mut self, at: usize, is_close: bool, is_colon: bool) -> Parsed {
        let item = self.frame().item;
        if let (true, Some(key)) = (is_colon, item) {
            self.change_frame(|frame| frame.item = None);
            if key.line != self.line {
                let start = self.nodes[key.node].span.start as usize;
                let message = "a key in brackets has to be on the line of its colon";
                let hint = "put it on one line, or put braces around the pair";
                return fault(start, "key-over-lines", message, hint);
            }
            self.check_space_after_colon(at, key.is_closed)?;
            self.open_pair(self.nodes[key.node].outer_start as usize, Next::Entry);
            self.attach(key.node);
            self.set_next(Next::Value);
            self.take(TokenKind::Colon, at + 1);
            return Ok(());
        }
        let byte = self.byte(at);
        if is_close || byte == Some(b',') {
            if let Some(item) = item {
                self.change_frame(|frame| frame.item = None);
                self.attach(item.node);
            }
            if is_close {
                return self.close_brackets();
            }
            self.take(TokenKind::Comma, at + 1);
            self.set_next(Next::Entry);
            return Ok(());
        }
        if matches!(byte, Some(b']' | b'}')) {
            return self.wrong_close(at);
        }
        if is_colon {
            return Err(self.second_colon_in_brackets(at).into());
        }
        let after = self.text_after_value(at);
        if after.code == "quote-in-quotes" {
            return Err(after.into());
        }
        let hint = "add a comma, or put the whole text in quotes";
        fault(at, "missing-comma", "a comma is missing between two entries", hint)
    }

    /// `{a:{b: 1}}` is only allowed if the key is in quotes or brackets.
    fn check_space_after_colon(&mut self, at: usize, is_key_closed: bool) -> Parsed {
        let is_bracket = matches!(self.byte(at + 1), Some(b'{' | b'['));
        if is_key_closed || !is_bracket || self.action_end(at + 1).is_some() {
            return Ok(());
        }
        let message = "a space is missing after the colon";
        self.remark(
            at + 1,
            "no-space-after-colon",
            message,
            "add it, many programs refuse the text without it",
        )
    }

    /// `{a: 1 b: 2}` has no comma before the second key.
    fn second_colon_in_brackets(&self, at: usize) -> Finding {
        let before = self.tokens.iter().rev().find(|token| token.kind != TokenKind::Space);
        let text = before.map_or("", |token| {
            self.slice(token.span.start as usize, token.span.end as usize)
        });
        let is_plain = before.is_some_and(|token| token.kind == TokenKind::Plain);
        match text.rsplit_once([' ', '\t', '\n']).filter(|_| is_plain) {
            Some((_, key)) => {
                let place = before.map_or(at, |token| token.span.end as usize - key.len());
                let message = format!("a comma is missing before {}", shown_key(key));
                Finding::new(
                    place,
                    "missing-comma",
                    message,
                    "add it, or put the whole text in quotes",
                )
            }
            None => Finding::new(
                at,
                "second-colon",
                "this colon belongs to no key",
                "put the text in quotes",
            ),
        }
    }

    fn flow_node(&mut self) -> Parsed {
        let mut properties = Properties::default();
        let mut line = self.line;
        loop {
            let is_new_line = self.skip_gap()?;
            let at = self.position;
            if self.is_at_end(at) || self.is_mark(at) {
                return self.unclosed(at);
            }
            if is_new_line {
                self.flow_margin(at, self.margin_spaces())?;
            }
            if !properties.is_any() {
                line = self.line;
            }
            let after = self.byte(at + 1);
            match self.byte(at) {
                Some(b'&' | b'!') => {
                    self.property(&mut properties, true)?;
                    continue;
                }
                Some(b',' | b']' | b'}') if !properties.is_any() => return self.wrong_close(at),
                Some(b',' | b']' | b'}') => {
                    let node = self.add_empty(properties);
                    self.complete_flow_node(Item {
                        node,
                        line,
                        is_closed: false,
                    });
                }
                Some(b':') if properties.is_any() && (is_space(after) || is_flow_mark(after)) => {
                    let node = self.add_empty(properties);
                    self.complete_flow_node(Item {
                        node,
                        line,
                        is_closed: false,
                    });
                }
                Some(b'[' | b'{') if self.action_end(at).is_none() => self.open_brackets(properties, None, line),
                _ => {
                    let (node, is_closed) = self.scalar(properties, true, self.flow_column)?;
                    self.complete_flow_node(Item { node, line, is_closed });
                }
            }
            return Ok(());
        }
    }

    pub(super) fn flow_margin(&mut self, at: usize, spaces: i64) -> Parsed {
        if spaces > self.flow_column {
            return Ok(());
        }
        let message = "the lines inside brackets and quotes must be indented further than the key around them";
        self.remark(
            at,
            "flow-indentation",
            message,
            "add a space in front, most programs read it anyway",
        )
    }

    /// The innermost open bracket with its two marks.
    fn open_bracket(&self) -> Option<(NodeId, &'static str, &'static str)> {
        let is_bracket = |frame: &&Frame| matches!(frame.around, Around::FlowList | Around::FlowMap);
        let node = self.frames.iter().rev().find(is_bracket)?.node?;
        Some(if self.nodes[node].kind == Kind::Map {
            (node, "{", "}")
        } else {
            (node, "[", "]")
        })
    }

    fn unclosed(&mut self, at: usize) -> Parsed {
        let Some((node, mark, close)) = self.open_bracket() else {
            return Ok(());
        };
        let message = if self.is_at_end(at) {
            format!("the {mark} is never closed")
        } else {
            format!("the {mark} is not closed before the next document")
        };
        let hint = format!("add a {close}, or put the text in quotes if the {mark} belongs to it");
        let outermost = self.frames.iter().rev().find(|frame| frame.slot.is_some()).copied();
        fault(self.nodes[node].span.start as usize, "unclosed-bracket", message, hint).map_err(|fault: Box<Fault>| {
            let restart = outermost.and_then(|frame| {
                Some(Restart {
                    at: self.nodes[frame.node?].span.start as usize,
                    tokens: frame.tokens,
                })
            });
            Box::new(Fault { restart, ..*fault })
        })
    }

    fn wrong_close(&self, at: usize) -> Parsed {
        let (mark, close) = self.open_bracket().map_or(("[", "]"), |(_, mark, close)| (mark, close));
        let found = self.slice(at, at + 1);
        let message = format!("{found} closes nothing, the open bracket is {mark}");
        fault(at, "wrong-bracket", message, format!("write {close} here"))
    }
}
