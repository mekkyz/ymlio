//! Block maps and lists.

use super::mistakes::quote_hint;
use super::{
    Around, Expected, LONGEST_KEY, Next, Parsed, Parser, Properties, Slot, State, fault, is_flow_mark, is_space,
};
use crate::text::{Span, excerpt};
use crate::tree::{Kind, NodeId, Style, TokenKind};
use crate::value::{expand_tag, handle_length};

pub(super) const NO_TABS: &str = "use spaces, YAML does not allow tabs here";

impl Parser<'_> {
    pub(super) fn close_block(&mut self) {
        let frame = self.frame();
        if frame.around == Around::BlockMap && frame.next == Next::Value {
            self.attach_empty();
        }
        if let Some(node) = frame.node {
            self.end_with_last_child(node);
        }
        self.frames.pop();
    }

    pub(super) fn block_node(&mut self, expected: Expected) -> Parsed {
        let (mut outer, mut inner) = (Properties::default(), Properties::default());
        let (mut column, mut line) = (0, 0);
        let Expected {
            mut may_open,
            mut is_fresh,
            is_key,
            ..
        } = expected;
        loop {
            let before = self.position;
            if self.skip_gap()? {
                if is_key {
                    let hint = "put the key on the same line";
                    return fault(
                        before,
                        "missing-key",
                        "there is an anchor or a tag here without a key",
                        hint,
                    );
                }
                if inner.is_any() {
                    outer = self.join_properties(outer, std::mem::take(&mut inner))?;
                }
                (may_open, is_fresh) = (true, true);
            }
            let at = self.position;
            let mut tab = None;
            if is_fresh {
                tab = self.margin().and_then(|margin| margin.tab);
            } else if may_open && self.slice(before, at).contains('\t') {
                tab = Some(before);
            }
            may_open &= tab.is_none();
            let byte = self.byte(at);
            let is_before_space = is_space(self.byte(at + 1));
            if byte.is_none() || self.is_mark(at) {
                if is_key {
                    let hint = "add the key and its colon, or remove this line";
                    return fault(
                        at,
                        "missing-key",
                        "there is an anchor or a tag here without a key",
                        hint,
                    );
                }
                let properties = self.join_properties(outer, inner)?;
                return self.finish_empty(properties);
            }
            if is_fresh && !is_key && !inner.is_any() {
                let column = self.margin_spaces();
                let is_list = byte == Some(b'-') && is_before_space && tab.is_none();
                let is_list_below_key = expected.may_be_list_below_key && column == expected.column && is_list;
                if column <= expected.column && !is_list_below_key {
                    return self.finish_empty(outer);
                }
            }
            if !inner.is_any() {
                column = super::column(at.saturating_sub(self.line_start));
                line = self.line;
            }
            if matches!(byte, Some(b'&' | b'!')) {
                self.property(&mut inner, false)?;
                continue;
            }
            if !inner.is_any() {
                self.has_seen_action &= !is_fresh || outer.is_any();
            }
            let expected = Expected {
                may_open,
                is_fresh,
                ..expected
            };
            let slot = Slot {
                expected,
                outer,
                start: inner.start.unwrap_or(at),
                column,
                line,
            };
            return match byte {
                Some(b'-') if is_before_space => {
                    self.may_open(&slot, at, tab, "a list")?;
                    if let Some(start) = inner.start {
                        let message = "an anchor or a tag cannot be on the line of the first dash";
                        return fault(
                            start,
                            "property-before-list",
                            message,
                            "put it on the line before the list",
                        );
                    }
                    let node = self.add_node(Kind::List, Style::Block, outer, at, at + 1);
                    self.attach(node);
                    self.open(Around::BlockList, node, column, Next::Entry);
                    self.dash(column);
                    Ok(())
                }
                Some(b'?') if is_before_space => {
                    self.may_open(&slot, at, tab, "a map")?;
                    if let Some(start) = inner.start {
                        let message = "an anchor or a tag cannot come before the question mark";
                        return fault(start, "property-before-key", message, "put it on the line before");
                    }
                    let node = self.add_node(Kind::Map, Style::Block, outer, at, at + 1);
                    self.attach(node);
                    self.open(Around::BlockMap, node, column, Next::Entry);
                    self.explicit_key(column);
                    Ok(())
                }
                Some(b':') if is_before_space => {
                    let key = self.add_node(Kind::Scalar, Style::Empty, inner, at, at);
                    self.complete_block_node(key, slot)
                }
                Some(b'[' | b'{') if self.action_end(at).is_none() => {
                    self.flow_column = expected.column;
                    self.open_brackets(inner, Some(slot), self.line);
                    Ok(())
                }
                Some(b'|' | b'>') => {
                    if is_key {
                        return fault(
                            at,
                            "block-text-as-key",
                            "a block of text cannot be a key here",
                            "use quotes",
                        );
                    }
                    let properties = self.join_properties(outer, inner)?;
                    let style = if byte == Some(b'|') {
                        Style::Literal
                    } else {
                        Style::Folded
                    };
                    let node = self.add_node(Kind::Scalar, style, properties, at, at + 1);
                    self.block_text(node, expected.column)?;
                    self.attach(node);
                    self.state = State::AfterNode;
                    Ok(())
                }
                _ => {
                    let (node, _) = self.scalar(inner, false, expected.column)?;
                    self.complete_block_node(node, slot)
                }
            };
        }
    }

    fn finish_empty(&mut self, properties: Properties) -> Parsed {
        let node = self.add_empty(properties);
        self.attach(node);
        self.state = State::AfterNode;
        Ok(())
    }

    pub(super) fn dash(&mut self, column: i64) {
        self.has_seen_action = false;
        self.take(TokenKind::Dash, self.position + 1);
        // an action above the dash does not belong to the item
        self.has_seen_action = false;
        self.state = State::Node(Expected {
            column,
            may_open: true,
            is_fresh: false,
            may_be_list_below_key: false,
            is_key: false,
        });
    }

    fn explicit_key(&mut self, column: i64) {
        self.has_seen_action = false;
        self.take(TokenKind::Question, self.position + 1);
        self.expect_map_value(column, true);
    }

    pub(super) fn expect_map_value(&mut self, column: i64, may_open: bool) {
        self.state = State::Node(Expected {
            column,
            may_open,
            is_fresh: false,
            may_be_list_below_key: true,
            is_key: false,
        });
    }

    fn may_open(&self, slot: &Slot, at: usize, tab: Option<usize>, what: &str) -> Parsed {
        if slot.expected.is_key {
            let message = "this line starts with a dash, but the lines before it are keys of a map";
            let hint = "use more spaces if it belongs to the key above, or remove the dash";
            return fault(at, "unexpected-dash", message, hint);
        }
        if slot.expected.may_open {
            return Ok(());
        }
        if let Some(tab) = tab {
            return fault(tab, "tab", "a tab is used for the indentation", NO_TABS);
        }
        let hint = "start it on the next line, or put the text in quotes if it is a plain value";
        fault(
            at,
            "collection-on-key-line",
            format!("{what} cannot start on this line"),
            hint,
        )
    }

    pub(super) fn property(&mut self, properties: &mut Properties, is_flow: bool) -> Parsed {
        let start = self.position;
        if self.byte(start) == Some(b'&') {
            let end = self.name_end(start + 1);
            if end == start + 1 {
                let hint = "put the text in quotes if the & belongs to it";
                return fault(start, "empty-anchor", "a name is missing after the &", hint);
            }
            if properties.anchor.is_some() {
                return fault(
                    start,
                    "two-anchors",
                    "a value can have only one anchor",
                    "remove one of them",
                );
            }
            self.note_unusual_name(start, end);
            properties.anchor = Some(Span::new(start, end));
            self.take(TokenKind::Anchor, end);
        } else {
            let end = self.tag_end(start)?;
            if properties.tag.is_some() {
                return fault(start, "two-tags", "a value can have only one tag", "remove one of them");
            }
            self.check_tag(start, end)?;
            if self.slice(start, end).contains(['*', '(']) {
                let message = "the text after a ! is read as a tag and not as a value";
                self.note(
                    start,
                    "text-as-tag",
                    message,
                    "put the text in quotes if the ! belongs to it",
                );
            }
            properties.tag = Some(Span::new(start, end));
            self.take(TokenKind::Tag, end);
        }
        properties.start.get_or_insert(start);
        let after = self.byte(self.position);
        if !is_space(after) && !(is_flow && is_flow_mark(after)) {
            let hint = "add a space, or put the text in quotes";
            return fault(
                self.position,
                "missing-space",
                "a space is missing after the anchor or tag",
                hint,
            );
        }
        Ok(())
    }

    /// libyaml ends an anchor name at the first other character.
    pub(super) fn note_unusual_name(&mut self, start: usize, end: usize) {
        let is_usual = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
        if !self.slice(start + 1, end).bytes().all(is_usual) {
            let message = "some programs allow only English letters, digits, - and _ in the name of an anchor";
            self.note(start, "unusual-anchor-name", message, "choose a simpler name");
        }
    }

    /// The end of the name of an anchor, an alias or a tag.
    pub(super) fn name_end(&self, mut at: usize) -> usize {
        while !is_space(self.byte(at)) && !is_flow_mark(self.byte(at)) {
            at += 1;
        }
        at
    }

    fn tag_end(&self, start: usize) -> Parsed<usize> {
        if self.byte(start + 1) != Some(b'<') {
            return Ok(self.name_end(start + 1));
        }
        let mut end = start + 1;
        while !is_space(self.byte(end)) && self.byte(end) != Some(b'>') {
            end += 1;
        }
        if self.byte(end) != Some(b'>') || end == start + 2 {
            let hint = "add the >, or put the text in quotes if it is a value";
            return fault(
                start,
                "wrong-tag",
                "a tag that starts with !< needs a > at its end",
                hint,
            );
        }
        Ok(end + 1)
    }

    fn check_tag(&mut self, start: usize, end: usize) -> Parsed {
        let raw = self.slice(start, end);
        let is_hexadecimal = |at: usize| raw.as_bytes().get(at).is_some_and(u8::is_ascii_hexdigit);
        let percents = raw.match_indices('%').map(|(place, _)| place);
        if let Some(wrong) = percents
            .into_iter()
            .find(|place| !is_hexadecimal(place + 1) || !is_hexadecimal(place + 2))
        {
            let message = "a % in a tag needs two hexadecimal digits after it";
            return fault(
                start + wrong,
                "wrong-tag",
                message,
                "write %25 for the character itself",
            );
        }
        let other_letters = "a tag may only hold English letters and some signs, this one has others";
        let is_allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"-#;/?:@&=+$_.~*'()%".contains(&byte);
        if let Some(rest) = raw.strip_prefix("!<") {
            let name = rest.strip_suffix('>').unwrap_or(rest);
            let is_other = |byte: u8| !is_allowed(byte) && !b"!,[]".contains(&byte);
            return match name.bytes().position(is_other) {
                Some(place) => self.remark(start + 2 + place, "letter-in-tag", other_letters, "write them as %XX"),
                None => Ok(()),
            };
        }
        let (handle, suffix) = raw.split_at_checked(handle_length(raw)).unwrap_or((raw, ""));
        if let Some(place) = suffix.bytes().position(|byte| !is_allowed(byte)) {
            let at = start + handle.len() + place;
            if self.byte(at).is_some_and(|byte| byte.is_ascii()) {
                let hint = "put the text in quotes if the ! belongs to it";
                return fault(at, "wrong-tag", "this character is not allowed in a tag", hint);
            }
            self.remark(at, "letter-in-tag", other_letters, "write them as %XX")?;
        }
        let prefixes = self
            .documents
            .last()
            .map(|document| document.tag_prefixes.as_slice())
            .unwrap_or_default();
        if expand_tag(raw, prefixes).is_none() {
            let hint = format!("add a line \"%TAG {handle} ...\" before the document");
            return fault(
                start,
                "unknown-tag-prefix",
                format!("the tag prefix {handle} is not known"),
                hint,
            );
        }
        Ok(())
    }

    /// If a colon follows, the node is a key.
    pub(super) fn complete_block_node(&mut self, node: NodeId, slot: Slot) -> Parsed {
        let at = self.skip_blanks(self.position);
        let is_before_action = || self.has(at + 1, b"{{") && self.action_line_end(at + 1).is_some();
        let is_key = self.byte(at) == Some(b':') && (is_space(self.byte(at + 1)) || is_before_action());
        if !is_key {
            return self.complete_value(node, slot);
        }
        if slot.line != self.line {
            return self.key_over_lines(node, slot);
        }
        let expected = slot.expected;
        if !expected.is_key && !expected.may_open {
            if expected.is_fresh {
                return fault(self.line_start, "tab", "a tab is used for the indentation", NO_TABS);
            }
            if self.documents.last().is_some_and(|document| document.root.is_none()) {
                let message = "a map cannot start on the line of the ---";
                return fault(
                    slot.start,
                    "collection-on-key-line",
                    message,
                    "start it on the next line",
                );
            }
            let start = self.nodes[node].span.start as usize;
            let message = format!(
                "{} has a colon with a space, so it looks like a second key",
                excerpt(self.rest_of_line(start))
            );
            let mut hint = quote_hint(self.rest_of_line(start));
            if self.slice(start, at).contains(", ") {
                hint.insert_str(0, "write each key on its own line, or ");
            }
            return fault(at, "second-colon", message, hint);
        }
        self.check_key_length(slot.start)?;
        if !expected.is_key {
            let map = self.add_node(Kind::Map, Style::Block, slot.outer, slot.start, self.position);
            self.attach(map);
            self.open(Around::BlockMap, map, slot.column, Next::Entry);
        }
        self.attach(node);
        self.take(TokenKind::Space, at);
        self.take(TokenKind::Colon, at + 1);
        self.expect_map_value(slot.column, false);
        Ok(())
    }

    pub(super) fn complete_value(&mut self, id: NodeId, slot: Slot) -> Parsed {
        let node = self.nodes[id];
        let start = node.span.start as usize;
        if slot.expected.is_key {
            return self.missing_colon(id, slot);
        }
        let outer_start = node.outer_start as usize;
        let own = Properties {
            anchor: node.anchor,
            tag: node.tag,
            start: (outer_start != start).then_some(outer_start),
        };
        let joined = self.join_properties(slot.outer, own)?;
        if joined.is_any() && node.kind == Kind::Alias {
            return fault(
                start,
                "alias-with-property",
                "an alias cannot have an anchor or a tag of its own",
                "remove it",
            );
        }
        let target = &mut self.nodes[id];
        (target.anchor, target.tag) = (joined.anchor, joined.tag);
        target.outer_start = Span::new(joined.start.unwrap_or(start), start).start;
        self.attach(id);
        self.state = State::AfterNode;
        Ok(())
    }

    fn check_key_length(&mut self, start: usize) -> Parsed {
        let key = self.slice(start, self.position);
        if key.len() > LONGEST_KEY && key.chars().count() > LONGEST_KEY {
            let message = "this key is longer than 1024 characters, which YAML does not allow";
            self.remark(
                start,
                "long-key",
                message,
                "write \"? \" before it and the colon on the next line",
            )?;
        }
        Ok(())
    }

    /// Continues with the end of the document or the next entry of an open collection.
    pub(super) fn after_node(&mut self) -> Parsed {
        self.skip_gap()?;
        let at = self.position;
        if self.is_at_end(at) || self.is_mark(at) {
            self.finish_document();
            return Ok(());
        }
        let Some(margin) = self.margin() else {
            return Err(self.text_after_value(at).into());
        };
        if self.other_branch(at, margin)? {
            return Ok(());
        }
        if let Some(tab) = margin.tab {
            return self.tab(at, tab);
        }
        let byte = self.byte(at).filter(|_| is_space(self.byte(at + 1)));
        loop {
            let frame = self.frame();
            if frame.around == Around::Document {
                return self.text_after_document(at);
            }
            if margin.spaces < frame.column {
                let outer = self.frames.iter().nth_back(1).map_or(-1, |outer| outer.column);
                if outer < margin.spaces {
                    return self.wrong_column(at, margin.spaces);
                }
                self.close_block();
                continue;
            }
            if margin.spaces > frame.column {
                return self.wrong_column(at, margin.spaces);
            }
            if frame.around == Around::BlockList {
                if byte == Some(b'-') {
                    self.dash(margin.spaces);
                    return Ok(());
                }
                let below = self.frames.iter().nth_back(1);
                if below.is_some_and(|below| below.around == Around::BlockMap && below.column == margin.spaces) {
                    self.close_block();
                    continue;
                }
                return Err(self.missing_dash(at).into());
            }
            if frame.next == Next::Value {
                if byte == Some(b':') {
                    self.take(TokenKind::Colon, at + 1);
                    self.expect_map_value(margin.spaces, true);
                    return Ok(());
                }
                self.attach_empty();
            }
            if byte == Some(b'?') {
                self.explicit_key(margin.spaces);
                return Ok(());
            }
            self.expect_key(margin.spaces);
            return Ok(());
        }
    }

    fn text_after_document(&self, at: usize) -> Parsed {
        if self.byte(at) == Some(b'%') {
            let message = "a line with % needs a line with ... before it";
            return fault(at, "directive-without-end", message, "add a line with ... above it");
        }
        let hint = "indent it in the same way as the first line, or start a new document with ---";
        fault(
            at,
            "second-value",
            "the document is already complete, but more text follows",
            hint,
        )
    }
}
