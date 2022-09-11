//! Going on after a mistake, to find more of them in one run.

use super::{Around, Expected, Fault, Finding, Next, Parser, Restart, State, is_break, is_space};
use crate::find::plural;
use crate::text::line_start;
use crate::tree::TokenKind;

/// A line such as `port: 80`, inside of a text that was not closed.
pub(super) fn is_like_key(line: &str) -> bool {
    let line = line.trim_start().trim_start_matches("- ");
    line.split_once(':').is_some_and(|(key, value)| {
        !key.is_empty() && !key.contains(' ') && (value.is_empty() || value.starts_with(' '))
    })
}

impl Parser<'_> {
    pub(super) fn recover(&mut self, mut fault: Fault) {
        self.blame_quote(&mut fault);
        self.blame_bracket(&mut fault);
        self.explain(&mut fault.finding);
        let Fault { finding, restart } = fault;
        let mut from = finding.at;
        let is_second_value = finding.code == "second-value";
        // one conflict has three marks, so the first one says it all
        let is_known = finding.code == "merge-conflict" && self.problems.iter().any(|known| known.code == finding.code);
        if !is_known {
            self.problems.push(finding);
        }
        if let State::End = self.state {
            return;
        }
        let is_last = self.problems.len() >= self.options.most_problems;
        if let Some(restart) = restart {
            if !is_last {
                self.go_back(restart.at, restart.tokens);
            }
            from = 0;
        }
        while self.frame().around.is_flow() {
            self.frames.pop();
        }
        self.has_seen_action = false;
        self.other_branch = None;
        if is_last {
            self.take(TokenKind::Unread, self.bytes.len());
        } else if is_second_value {
            self.finish_document();
            return;
        }
        let is_between = self.documents.is_empty() || matches!(self.state, State::BetweenDocuments);
        let end = self.end_of_damage(from.max(self.position), is_between);
        self.take(TokenKind::Unread, end);
        self.directives = None;
        if is_between {
            return;
        }
        let frame = self.frame();
        if frame.around == Around::BlockMap && frame.next == Next::Value {
            self.attach_empty();
        }
        let has_value = self.documents.last().is_some_and(|document| document.root.is_some());
        self.state = if has_value {
            State::AfterNode
        } else {
            State::Node(Expected {
                column: -1,
                may_open: true,
                is_fresh: true,
                may_be_list_below_key: false,
                is_key: false,
            })
        };
    }

    /// The start of the next line that fits to one of the open maps and lists.
    fn end_of_damage(&self, from: usize, only_this_line: bool) -> usize {
        let mut at = self.next_line(from);
        while !only_this_line && !self.is_at_end(at) && !self.is_mark_at(at) && !self.is_line_fitting(at) {
            at = self.next_line(at);
        }
        at
    }

    fn is_line_fitting(&self, line: usize) -> bool {
        let spaces = self.spaces(line);
        let at = line + spaces;
        if is_break(self.byte(at)) || matches!(self.byte(at), Some(b'#' | b'\t')) {
            return false;
        }
        let is_dash = self.byte(at) == Some(b'-') && is_space(self.byte(at + 1));
        if self.frames.is_empty() {
            return is_dash || self.starts_with_key(at);
        }
        let spaces = super::column(spaces);
        // the columns only grow, so deep nesting costs no time here
        let first = self.frames.partition_point(|frame| frame.column < spaces);
        let mut same = self
            .frames
            .iter()
            .skip(first)
            .take_while(|frame| frame.column == spaces)
            .peekable();
        if same.peek().is_none() {
            return spaces < self.frame().column && (is_dash || self.starts_with_key(at));
        }
        same.take(2).any(|frame| match frame.around {
            Around::BlockList => is_dash,
            _ => !is_dash && self.starts_with_key(at),
        })
    }

    /// A quote that was forgotten is closed by the next one far below. Then the mistake is shown where the quote was
    /// opened.
    fn blame_quote(&self, fault: &mut Fault) {
        let is_gap = |kind| {
            matches!(
                kind,
                TokenKind::Space | TokenKind::Break | TokenKind::Comment | TokenKind::Colon
            )
        };
        let (start, end, index) = if fault.finding.code == "wrong-escape" {
            (self.position, fault.finding.at, self.tokens.len())
        } else {
            let Some(index) = self.tokens.iter().rposition(|token| !is_gap(token.kind)) else {
                return;
            };
            let Some(token) = self.tokens.get(index) else { return };
            if !matches!(token.kind, TokenKind::Double | TokenKind::Single) {
                return;
            }
            (token.span.start as usize, token.span.end as usize, index)
        };
        let text = self.slice(start, end);
        if !text.contains('\n') || fault.finding.at < start {
            return;
        }
        let has_break_between = self.slice(end, fault.finding.at.max(end)).contains('\n');
        if has_break_between || !text.lines().skip(1).any(is_like_key) {
            return;
        }
        let lines = plural(text.matches('\n').count(), "line");
        let message = format!("the quote opened here ends only {lines} below, and what follows makes no sense");
        let hint = "add the missing quote at the end of this line";
        fault.finding = Finding::new(start, "unclosed-quote", message, hint);
        fault.restart = Some(Restart {
            at: start,
            tokens: index,
        });
    }

    /// A bracket that was forgotten swallows the keys below it. Then the mistake is shown where the bracket was opened.
    fn blame_bracket(&self, fault: &mut Fault) {
        let Some(frame) = self.frames.iter().find(|frame| frame.around.is_flow()) else {
            return;
        };
        let Some(node) = frame.node.filter(|_| fault.restart.is_none()) else {
            return;
        };
        let start = self.nodes[node].span.start as usize;
        let last = line_start(self.text, fault.finding.at.max(self.position).min(self.bytes.len()));
        let mut line = self.next_line(start);
        let mut before = self.rest_of_line(start);
        while line <= last && !self.is_at_end(line) {
            let at = line + self.spaces(line);
            let is_dash = self.byte(at) == Some(b'-') && is_space(self.byte(at + 1));
            let is_outside = super::column(at - line) <= self.flow_column && (is_dash || self.starts_with_key(at));
            if is_outside && !before.ends_with([',', '[', '{', ':']) {
                let (mark, close) = if self.byte(start) == Some(b'{') {
                    ("{", "}")
                } else {
                    ("[", "]")
                };
                let message = format!("the {mark} is not closed before the next line that starts with a key");
                let hint = format!("add a {close}, or put the text in quotes if the {mark} belongs to it");
                fault.finding = Finding::new(start, "unclosed-bracket", message, hint);
                fault.restart = Some(Restart {
                    at: start,
                    tokens: frame.tokens,
                });
                return;
            }
            before = self.rest_of_line(at);
            line = self.next_line(line);
        }
    }
}
