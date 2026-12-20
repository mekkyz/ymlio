//! The text between documents: marks and lines with `%`.

use super::{Expected, Margin, Parsed, Parser, State, fault};
use crate::text::{Span, offset};
use crate::tree::{Document, TagPrefix, TokenKind};

const BYTE_ORDER_MARK: &[u8] = b"\xEF\xBB\xBF";

impl Parser<'_> {
    pub(super) fn between_documents(&mut self) -> Parsed {
        loop {
            if self.is_at_byte_order_mark() {
                if self.position > 0 {
                    let message =
                        "some programs read this mark U+FEFF as a text, because it is not at the start of the file";
                    let hint = "remove it, it often stays when files are joined";
                    self.note(self.position, "late-byte-order-mark", message, hint);
                }
                self.take(TokenKind::ByteOrderMark, self.position + BYTE_ORDER_MARK.len());
                self.line_start = self.position;
            }
            if !self.skip_gap()? && !self.is_at_byte_order_mark() {
                break;
            }
        }
        self.has_seen_action = false;
        let at = self.position;
        if self.is_at_end(at) {
            self.state = State::End;
            return self.no_open_directives();
        }
        if at == self.line_start && self.byte(at) == Some(b'%') && !self.needs_start_mark {
            return self.directive();
        }
        if self.is_mark(at) && self.byte(at) == Some(b'.') {
            self.no_open_directives()?;
            self.take(TokenKind::DocumentEnd, at + 3);
            self.needs_start_mark = false;
            return self.rest_is_empty("...");
        }
        let has_start_mark = self.is_mark(at);
        if !has_start_mark && let Some(directive) = self.directives.take() {
            let hint = "add a line with --- below the lines with %";
            let message = "a line with % needs a line with --- after it";
            return fault(directive, "directive-without-document", message, hint);
        }
        self.start_document(has_start_mark);
        Ok(())
    }

    fn is_at_byte_order_mark(&self) -> bool {
        self.position == self.line_start && self.has(self.position, BYTE_ORDER_MARK)
    }

    fn no_open_directives(&mut self) -> Parsed {
        match self.directives.take() {
            Some(at) => {
                let message = "a line with % needs a document after it";
                fault(
                    at,
                    "directive-without-document",
                    message,
                    "add a line with --- below it",
                )
            }
            None => Ok(()),
        }
    }

    fn start_document(&mut self, has_start_mark: bool) {
        let at = self.position;
        let start = self.directives.take().unwrap_or(at);
        self.has_version = false;
        self.documents.push(Document {
            span: Span::new(start, start),
            has_start_mark,
            has_end_mark: false,
            root: None,
            tag_prefixes: std::mem::take(&mut self.tag_prefixes),
        });
        self.frames.clear();
        self.solid_end = at;
        if has_start_mark {
            self.take(TokenKind::DocumentStart, at + 3);
        }
        let has_tab = matches!(self.margin(), Some(Margin { tab: Some(_), .. }));
        self.state = State::Node(Expected {
            column: -1,
            may_open: !has_start_mark && !has_tab,
            is_fresh: !has_start_mark,
            may_be_list_below_key: false,
            is_key: false,
        });
    }

    pub(super) fn finish_document(&mut self) {
        while !self.frames.is_empty() {
            self.close_block();
        }
        if self.documents.last().is_some_and(|document| document.root.is_none()) {
            self.attach_empty();
        }
        let has_end_mark = self.byte(self.position) == Some(b'.') && self.is_mark(self.position);
        let end = offset(self.solid_end);
        if let Some(document) = self.documents.last_mut() {
            document.span.end = end;
            document.has_end_mark = has_end_mark;
        }
        self.needs_start_mark = true;
        self.has_seen_action = false;
        self.state = State::BetweenDocuments;
    }

    fn rest_is_empty(&mut self, after: &str) -> Parsed {
        if !self.skip_gap()? && !self.is_at_end(self.position) {
            let message = format!("nothing but a comment may follow {after} on its line");
            return fault(self.position, "text-after-mark", message, "put it on the next line");
        }
        Ok(())
    }

    fn directive(&mut self) -> Parsed {
        let start = self.position;
        let line = self.slice(start, self.line_end(start));
        let comment = line.match_indices('#').map(|(place, _)| place);
        let is_after_blank = |place: &usize| line.get(..*place).is_some_and(|before| before.ends_with([' ', '\t']));
        let body = line
            .get(..comment.clone().find(is_after_blank).unwrap_or(line.len()))
            .unwrap_or_default();
        let body = body.trim_end_matches([' ', '\t']);
        let end = start + body.len();
        self.directives.get_or_insert(start);
        let mut words = body
            .strip_prefix('%')
            .unwrap_or(body)
            .split([' ', '\t'])
            .filter(|word| !word.is_empty());
        let result = match words.next() {
            Some("YAML") => self.version(start, &words.collect::<Vec<_>>()),
            Some("TAG") => self.tag_prefix(start, &words.collect::<Vec<_>>()),
            Some(_) => Ok(()),
            None => {
                let hint = "put the text in quotes if it is a value";
                return fault(start, "wrong-directive", "a name is missing after the %", hint);
            }
        };
        self.take(TokenKind::Directive, end);
        result?;
        self.rest_is_empty("a line with %")
    }

    fn version(&mut self, start: usize, words: &[&str]) -> Parsed {
        if std::mem::replace(&mut self.has_version, true) {
            let message = "%YAML is there twice for one document";
            return fault(start, "double-directive", message, "remove one of the lines");
        }
        let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
        let [version] = words else { return wrong_version(start) };
        match version.split_once('.') {
            Some(("1", small)) if is_number(small) => Ok(()),
            Some((large, small)) if is_number(large) && is_number(small) => fault(
                start,
                "unknown-version",
                "only YAML 1 is known",
                "write %YAML 1.2 or remove the line",
            ),
            _ => wrong_version(start),
        }
    }

    fn tag_prefix(&mut self, start: usize, words: &[&str]) -> Parsed {
        let is_name = |text: &str| text.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        let is_handle = |text: &str| {
            let inside = text.strip_prefix('!').and_then(|rest| rest.strip_suffix('!'));
            text == "!" || inside.is_some_and(is_name)
        };
        match words {
            [handle, prefix] if is_handle(handle) => {
                if self.tag_prefixes.iter().any(|known| known.handle == *handle) {
                    let message = format!("%TAG is there twice for {handle}");
                    return fault(start, "double-directive", message, "remove one of the lines");
                }
                self.tag_prefixes.push(TagPrefix {
                    handle: (*handle).into(),
                    prefix: (*prefix).into(),
                });
                Ok(())
            }
            _ => fault(
                start,
                "wrong-directive",
                "this line needs the form %TAG !name! prefix",
                "write it in this form, or remove the line",
            ),
        }
    }
}

fn wrong_version(start: usize) -> Parsed {
    fault(
        start,
        "wrong-directive",
        "this line needs the form %YAML 1.2",
        "write %YAML 1.2",
    )
}
