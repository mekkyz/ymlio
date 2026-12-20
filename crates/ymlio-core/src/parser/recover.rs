//! Going on after a mistake, to find more of them in one run.

use super::{Around, Fault, Finding, Next, Parser, Restart, State, is_break};
use crate::text::{Lines, line_start};
use crate::tree::TokenKind;

impl Parser<'_> {
    pub(super) fn recover(&mut self, mut fault: Fault) {
        self.blame_quote(&mut fault);
        let Fault { finding, restart } = fault;
        let mut from = finding.at;
        self.problems.push(finding);
        if let State::End = self.state {
            return;
        }
        let is_last = self.problems.len() >= self.options.most_problems;
        if let Some(restart) = restart {
            if !is_last {
                self.tokens.truncate(restart.tokens);
                self.position = restart.at;
                let before = self.slice(0, restart.at);
                self.line = Lines::new(before).place(before, restart.at).line;
                self.line_start = line_start(self.text, restart.at);
            }
            from = 0;
        }
        while self.frame().around.is_flow() {
            self.frames.pop();
        }
        self.has_seen_action = false;
        if is_last {
            self.take(TokenKind::Unread, self.bytes.len());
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
        self.state = State::AfterNode;
    }

    /// The start of the next line that is not deeper than the open map or list.
    fn end_of_damage(&self, from: usize, only_this_line: bool) -> usize {
        let column = self.frame().column;
        let mut at = self.next_line(from);
        while !only_this_line && !self.is_at_end(at) && !self.is_mark_at(at) {
            let spaces = self.spaces(at);
            let byte = self.byte(at + spaces);
            let has_text = !is_break(byte) && !matches!(byte, Some(b'#' | b'\t'));
            if super::column(spaces) <= column && has_text {
                break;
            }
            at = self.next_line(at);
        }
        at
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
        let Some(index) = self.tokens.iter().rposition(|token| !is_gap(token.kind)) else {
            return;
        };
        let Some(token) = self.tokens.get(index) else { return };
        let (start, end) = (token.span.start as usize, token.span.end as usize);
        let text = self.slice(start, end);
        if !matches!(token.kind, TokenKind::Double | TokenKind::Single)
            || !text.contains('\n')
            || fault.finding.at < start
        {
            return;
        }
        let is_like_key = |line: &str| {
            line.trim_start().split_once(':').is_some_and(|(key, value)| {
                !key.is_empty() && !key.contains(' ') && (value.is_empty() || value.starts_with(' '))
            })
        };
        let has_break_between = self.slice(end, fault.finding.at.max(end)).contains('\n');
        if has_break_between || !text.lines().skip(1).any(is_like_key) {
            return;
        }
        let lines = text.matches('\n').count();
        let message = format!("the quote opened here ends only {lines} lines below, and what follows makes no sense");
        fault.finding = Finding::new(
            start,
            "unclosed-quote",
            message,
            "add the missing quote at the end of this line",
        );
        fault.restart = Some(Restart {
            at: start,
            tokens: index,
        });
    }
}
