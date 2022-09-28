//! The other branches of an `if` in a template, when they stand in place of the same value.

use super::{Around, Expected, Frame, Margin, Next, Parsed, Parser, State, fault, is_space};
use crate::text::offset;
use crate::tree::{Kind, NodeId, Style, TokenKind};

/// What was expected where an `if` starts.
#[derive(Clone, Copy, Debug)]
pub(super) struct Start {
    document: usize,
    /// The number of maps and lists that were open.
    depth: usize,
    around: Option<NodeId>,
    /// The last child of the map or list at that time.
    before: Option<NodeId>,
}

impl Parser<'_> {
    /// Remembers where the actions of one token start and end a branch.
    pub(super) fn note_branches(&mut self, start: usize, end: usize) {
        let first = self.actions.partition_point(|action| (action.start as usize) < start);
        let last = self.actions.partition_point(|action| (action.start as usize) < end);
        for index in first..last {
            let Some(link) = self.links.get(index).copied() else {
                return;
            };
            if link.opens() {
                let start = self.other_start().or_else(|| self.start_of_value());
                if let Some(start) = start {
                    self.starts.insert(index, start);
                }
            } else if link.is_else() {
                self.other_branch = Some(index);
            } else if link.ends() {
                self.other_branch = None;
            }
        }
    }

    /// The start of the `if` whose `else` was the last thing before this place.
    fn other_start(&self) -> Option<Start> {
        let link = self.links.get(self.other_branch?)?;
        self.starts.get(&link.first?).copied()
    }

    fn start_of_value(&self) -> Option<Start> {
        let document = match self.state {
            State::BetweenDocuments => {
                return Some(Start {
                    document: self.documents.len(),
                    depth: 0,
                    around: None,
                    before: None,
                });
            }
            State::Node(Expected { is_key: false, .. }) => self.documents.len().checked_sub(1)?,
            _ => return None,
        };
        let around = self.frame().node;
        let before = around.and_then(|around| self.nodes[around].last);
        Some(Start {
            document,
            depth: self.frames.len(),
            around,
            before,
        })
    }

    /// The value that the first branches have written, if nothing else came after it.
    fn value_since(&self, start: Start) -> Option<NodeId> {
        if start.document + 1 != self.documents.len() || self.frames.len() < start.depth {
            return None;
        }
        let Some(around) = start.around else {
            return self.documents.last()?.root;
        };
        let frame = self.frames.get(start.depth.checked_sub(1)?)?;
        let value = match start.before {
            Some(before) => self.nodes[before].next,
            None => self.nodes[around].first,
        };
        value.filter(|value| frame.node == Some(around) && self.nodes[around].last == Some(*value))
    }

    /// Reads the text after an `else` if it stands in place of a value that is already there. Maps and lists go on in
    /// their new column. Everything else is kept as a part of the template, and the value has an action then.
    /// Returns true if the text was taken.
    pub(super) fn other_branch(&mut self, at: usize, margin: Margin) -> Parsed<bool> {
        let start = self.other_start();
        let next = self.other_branch.take().and_then(|index| self.links.get(index)?.next);
        let (Some(start), Some(next), None) = (start, next, margin.tab) else {
            return Ok(false);
        };
        let Some(value) = self
            .value_since(start)
            .filter(|value| self.nodes[*value].style != Style::Empty)
        else {
            return Ok(false);
        };
        let is_dash = self.is_dash(at);
        let around = start.depth.checked_sub(1).and_then(|index| self.frames.get(index));
        let around = around.copied().unwrap_or(Frame::DOCUMENT);
        let is_below_key = is_dash && around.around == Around::BlockMap && margin.spaces == around.column;
        if margin.spaces <= around.column && !is_below_key {
            return Ok(false);
        }
        let node = self.nodes[value];
        let is_same_kind = match node.kind {
            Kind::List => is_dash,
            Kind::Map => !is_dash && self.starts_with_key(at),
            Kind::Scalar | Kind::Alias => false,
        };
        if node.style == Style::Block && is_same_kind {
            self.go_on_in_column(start, value, margin.spaces);
            return Ok(false);
        }
        let end = self.actions.get(next).map_or(at, |action| action.start as usize);
        self.keep_branch(start, value, at, end)
    }

    /// The open map or list takes its next entries from another column.
    fn go_on_in_column(&mut self, start: Start, value: NodeId, spaces: i64) {
        while self.frames.len() > start.depth + 1 {
            self.close_block();
        }
        if self.frames.len() == start.depth {
            // a branch with another shape has closed it
            let is_map = self.nodes[value].kind == Kind::Map;
            let around = if is_map { Around::BlockMap } else { Around::BlockList };
            self.frames.push(Frame {
                around,
                node: Some(value),
                line: self.line,
                ..Frame::DOCUMENT
            });
        }
        if self.frame().next == Next::Value {
            self.attach_empty();
        }
        self.change_frame(|frame| frame.column = spaces);
    }

    fn keep_branch(&mut self, start: Start, value: NodeId, at: usize, end: usize) -> Parsed<bool> {
        let end = at + self.slice(at, end).trim_end_matches([' ', '\t', '\r', '\n']).len();
        if self.is_branch || end <= at {
            return Ok(false);
        }
        let mut branch = Parser::new(self.slice(self.line_start, end), self.options, self.reading);
        branch.is_branch = true;
        branch.run();
        if let Some(finding) = branch.problems.into_iter().min_by_key(|finding| finding.at) {
            return fault(
                self.line_start + finding.at,
                finding.code,
                finding.message,
                finding.hint,
            );
        }
        if branch.documents.len() != 1 {
            return Ok(false);
        }
        while self.frames.len() > start.depth {
            self.close_block();
        }
        self.take(TokenKind::Template, end);
        self.solid_end = end;
        let node = &mut self.nodes[value];
        node.has_action = true;
        if node.is_collection() {
            node.span.end = offset(end);
        }
        self.state = State::AfterNode;
        Ok(true)
    }

    /// The place after the closing quote, if it is on the same line.
    fn quote_end(&self, mut at: usize, end: usize, quote: u8) -> Option<usize> {
        while at < end {
            at = match self.byte(at) {
                Some(byte) if byte == quote => return Some(at + 1),
                Some(b'\\') if quote == b'"' => at + 2,
                _ => self.action_end(at).unwrap_or(at + 1),
            };
        }
        None
    }

    /// True if the line starts with a key and its colon.
    pub(super) fn starts_with_key(&self, at: usize) -> bool {
        let is_colon = |at: usize| self.byte(at) == Some(b':') && is_space(self.byte(at + 1));
        let end = self.line_end(at);
        match self.byte(at) {
            Some(b'?') if is_space(self.byte(at + 1)) => return true,
            Some(quote @ (b'"' | b'\'')) => {
                let after = self.quote_end(at + 1, end, quote);
                return after.is_some_and(|after| is_colon(self.skip_blanks(after)));
            }
            Some(b'[' | b'{') if self.action_end(at).is_none() => return false,
            _ => {}
        }
        let mut at = at;
        while at < end {
            if let Some(action_end) = self.action_end(at) {
                at = action_end;
                continue;
            }
            if is_colon(at) || self.byte(at) == Some(b':') && self.action_line_end(at + 1).is_some() {
                return true;
            }
            if self.byte(at) == Some(b' ') && self.byte(at + 1) == Some(b'#') {
                return false;
            }
            at += 1;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use crate::{Kind, TokenKind, Tree, parse};

    fn read(text: &str) -> Tree<'_> {
        let tree = parse(text)
            .valid()
            .unwrap_or_else(|problem| panic!("{problem} in\n{text}"));
        assert!(tree.is_template() && tree.is_covered());
        tree
    }

    /// The paths of all single values with the value, and `!` if only the template knows it.
    fn leaves(text: &str) -> Vec<String> {
        let tree = read(text);
        let mut found = Vec::new();
        let mut open = vec![(tree.documents()[0].root.unwrap(), String::new())];
        while let Some((id, path)) = open.pop() {
            let node = tree.node(id);
            let mark = if node.has_action { "!" } else { "" };
            match node.kind {
                Kind::Map => open.extend(
                    tree.entries(id)
                        .map(|(key, value)| (value, format!("{path}.{}", tree.value(key)))),
                ),
                Kind::List => open.extend(
                    tree.children(id)
                        .enumerate()
                        .map(|(number, item)| (item, format!("{path}[{number}]"))),
                ),
                _ => found.push(format!("{path}={}{mark}", tree.value(id))),
            }
            if node.is_collection() && node.has_action {
                found.push(format!("{path}{mark}"));
            }
        }
        found.sort();
        found
    }

    #[test]
    fn branches_may_have_their_own_indentation() {
        let map =
            "web:\n  {{- if .x }}\n  port: 80\n  {{- else }}\n      port: 81\n      host: a\n  {{- end }}\nlast: 1\n";
        assert_eq!(leaves(map), [".last=1", ".web.host=a", ".web.port=80", ".web.port=81"]);
        let list =
            "ports:\n{{- if .x }}\n- 80\n{{- else if .y }}\n  - 81\n{{- else }}\n    - 82\n{{- end }}\nlast: 1\n";
        assert_eq!(
            leaves(list),
            [".last=1", ".ports[0]=80", ".ports[1]=81", ".ports[2]=82"]
        );
        let nested = "web:\n{{- if .x }}\n  port: 80\n{{- else }}\n{{- if .y }}\n    port: 81\n{{- else }}\n   port:\n{{- end }}\n{{- end }}\n";
        assert_eq!(leaves(nested), [".web.port=", ".web.port=80", ".web.port=81"]);
        let whole = "{{- if .x }}\na: 1\n{{- else }}\n  b: 2\n{{- end }}\n";
        assert_eq!(leaves(whole), [".a=1", ".b=2"]);
        let jinja = "a:\n{% if x %}\n  b: 1\n{% elif y %}\n    b: 2\n{% else %}\n   b: 3\n{% endif %}\nc: 4\n";
        assert_eq!(leaves(jinja), [".a.b=1", ".a.b=2", ".a.b=3", ".c=4"]);
    }

    #[test]
    fn branches_may_have_another_shape() {
        let empty = "labels:\n  {{- if .x }}\n  a: 1\n  {{- else }}\n  {}\n  {{- end }}\nlast: 1\n";
        assert_eq!(leaves(empty), [".labels!", ".labels.a=1", ".last=1"]);
        let tree = read(empty);
        let (_, labels) = tree.entries(tree.documents()[0].root.unwrap()).next().unwrap();
        assert_eq!(
            tree.raw(tree.node(labels).span),
            "a: 1\n  {{- else }}\n  {}",
            "the value ends with its last branch"
        );
        let include = "ports:\n{{- if .x }}\n{{ include \"a\" . | nindent 2 }}\n{{- else if .y }}\n  - 80\n{{- else }}\n  []\n{{- end }}\n";
        assert_eq!(leaves(include), [".ports!", ".ports[0]=80"]);
        let text = "a:\n{{- if .x }}\n  one\n{{- else }}\n  b:\n    c: 2 # why\n{{- end }}\nd: 1\n";
        assert_eq!(leaves(text), [".a=one!", ".d=1"]);
        let three =
            "a:\n{{ if .x }}\n  b: 1\n{{ else if .y }}\n  []\n{{ else }}\n    c: 2\n    d: 3\n{{ end }}\ne: 4\n";
        assert_eq!(leaves(three), [".a!", ".a.b=1", ".a.c=2", ".a.d=3", ".e=4"]);
        let root = "{{ if .x }}\n- 1\n{{ else if .y }}\n{}\n{{ else }}\n- 2\n{{ end }}\n";
        assert_eq!(leaves(root), ["!", "[0]=1", "[1]=2"]);
        let item = "- {{ if .x }}\n  a: 1\n  {{ else }}\n  [b]\n  {{ end }}\n- c\n";
        assert_eq!(leaves(item), ["[0]!", "[0].a=1", "[1]=c"]);
    }

    #[test]
    fn keys_in_quotes_may_have_actions_and_escapes() {
        for key in [
            r#""{{ include "a" . }}-x""#,
            r#""a\"b""#,
            "'{{ 'a' }}'",
            "{{ .x }}",
            "a{{ .x }}",
        ] {
            let text = format!("a:\n{{{{- if .x }}}}\n  b: 1\n{{{{- else }}}}\n    {key}: 2\n{{{{- end }}}}\n");
            let tree = read(&text);
            let (_, value) = tree.entries(tree.documents()[0].root.unwrap()).next().unwrap();
            assert_eq!(tree.entries(value).count(), 2, "{text}");
        }
    }

    #[test]
    fn text_after_the_branches_has_to_fit_all_of_them() {
        for (text, line) in [
            (
                "a:\n{{- if .x }}\n  b: 1\n{{- else }}\n    b: 2\n{{- end }}\n  c: 3\n",
                7,
            ),
            ("a: 1\n{{- if .x }}\nb: 2\n{{- else }}\n  b: 3\n{{- end }}\n", 5),
            ("a:\n{{- if .x }}\n  b: 1\n{{- else }}\n  [c\n{{- end }}\nd: 1\n", 5),
            ("a:\n{{- if .x }}\n  b: 1\n{{- else }}\n  c\n  d: 1\n", 5),
            ("a:\n  b: 1\n{{- else }}\n    b: 2\n{{- end }}\n", 4),
        ] {
            let tree = parse(text);
            assert!(tree.is_template() && tree.is_covered());
            assert_eq!(
                tree.problems()
                    .first()
                    .and_then(|problem| problem.place)
                    .map(|place| place.line),
                Some(line),
                "{text}"
            );
        }
    }

    #[test]
    fn definitions_are_left_out_if_they_are_no_yaml() {
        let text = "{{- define \"json\" }}\n{ a {\n  b = [\n{{- if .x }}{{ end }}\n{{- end }}\nkind: Secret\n{{ define \"b\" -}} ] {{- end }}\nname: web\n";
        assert_eq!(leaves(text), [".kind=Secret", ".name=web"]);
        let tokens = read(text)
            .tokens()
            .iter()
            .filter(|token| token.kind == TokenKind::Template)
            .count();
        assert_eq!(tokens, 2);
        let readable = "{{- define \"a\" }}\na: 1\n{{- end }}\nb: 2\n";
        assert_eq!(
            leaves(readable),
            [".a=1", ".b=2"],
            "a definition with YAML can be read and changed"
        );
    }

    #[test]
    fn many_branches_take_no_longer_than_their_text() {
        let deep = "a:\n".to_string()
            + &"{{ if .x }}\n  b: 1\n{{ else }}\n  []\n".repeat(4_000)
            + &"{{ end }}\n".repeat(4_000);
        let wide = "a:\n{{ if .x }}\n  b: 1\n{{ else }}\n  []\n{{ end }}\n".repeat(4_000);
        for text in [deep, wide] {
            assert!(parse(&text).is_covered());
        }
    }
}
