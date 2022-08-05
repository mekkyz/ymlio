//! Finds template actions: `{{ }}` of Go and Jinja, `{% %}` and `{# #}` of Jinja.

use super::{Parser, is_break};
use crate::text::{Span, offset};

/// The longest action in which quotes are respected when the end is searched.
const LONGEST: usize = 1 << 16;

pub(crate) fn find_actions(bytes: &[u8]) -> Vec<Span> {
    let mut found = Vec::new();
    // the next closing marks of each kind, so that the text is searched only once
    let mut next_closes = [Some(0), Some(0), Some(0)];
    let mut at = 0;
    while let Some(mark) = bytes.get(at + 1) {
        let (next_close, close) = match (bytes.get(at), mark, &mut next_closes) {
            (Some(b'{'), b'{', [first, _, _]) => (first, *b"}}"),
            (Some(b'{'), b'%', [_, second, _]) => (second, *b"%}"),
            (Some(b'{'), b'#', [_, _, third]) => (third, *b"#}"),
            _ => {
                at += 1;
                continue;
            }
        };
        let start = at + 2;
        if next_close.is_some_and(|place| place < start) {
            *next_close = find(bytes, start, bytes.len(), close);
        }
        match next_close.and_then(|place| action_end(bytes, start, close, place)) {
            Some(end) => {
                found.push(Span::new(at, end));
                at = end;
            }
            None => at += 1,
        }
    }
    found
}

fn find(bytes: &[u8], start: usize, end: usize, wanted: [u8; 2]) -> Option<usize> {
    let area = bytes.get(start..end.min(bytes.len()))?;
    area.windows(2)
        .position(|pair| pair == wanted)
        .map(|place| start + place)
}

/// The end of the action whose text starts here. `None` if another action starts in it, because then it is broken.
fn action_end(bytes: &[u8], start: usize, close: [u8; 2], first_close: usize) -> Option<usize> {
    if close == *b"#}" {
        return Some(first_close + 2);
    }
    let limit = (start + LONGEST).min(bytes.len());
    let mut at = start;
    while matches!(bytes.get(at), Some(b'-' | b' ' | b'+')) {
        at += 1;
    }
    if bytes.get(at..).is_some_and(|rest| rest.starts_with(b"/*")) {
        let comment_end = find(bytes, at, limit, *b"*/")?;
        return find(bytes, comment_end, limit, close).map(|place| place + 2);
    }
    let open = if close == *b"}}" { *b"{{" } else { *b"{%" };
    while at + 1 < limit {
        let pair = [*bytes.get(at)?, *bytes.get(at + 1)?];
        match pair {
            [quote @ (b'"' | b'`' | b'\''), _] => match quote_end(bytes, at, limit, quote) {
                Some(end) => at = end,
                // a quote without an end is not a quote, such as in {{ it's }}
                None if first_close - start < LONGEST && find(bytes, start, first_close, open).is_none() => {
                    return Some(first_close + 2);
                }
                None => return None,
            },
            _ if pair == close => return Some(at + 2),
            _ if pair == open => return None,
            _ => at += 1,
        }
    }
    None
}

fn quote_end(bytes: &[u8], start: usize, limit: usize, quote: u8) -> Option<usize> {
    let mut at = start + 1;
    while at < limit {
        match bytes.get(at)? {
            byte if *byte == quote => return Some(at + 1),
            b'\n' if quote != b'`' => return None,
            b'\\' if quote != b'`' => at += 2,
            _ => at += 1,
        }
    }
    None
}

impl Parser<'_> {
    /// The end of the action that starts here.
    pub(super) fn action_end(&self, at: usize) -> Option<usize> {
        if self.actions.is_empty() || self.byte(at) != Some(b'{') {
            return None;
        }
        let index = self
            .actions
            .binary_search_by_key(&offset(at), |action| action.start)
            .ok()?;
        self.actions.get(index).map(|action| action.end as usize)
    }

    /// The end of the actions that start here, if nothing else is on the rest of the line.
    pub(super) fn action_line_end(&self, at: usize) -> Option<usize> {
        let mut end = self.action_end(at)?;
        loop {
            let after = self.skip_blanks(end);
            match self.byte(after) {
                None => return Some(end),
                after if is_break(after) => return Some(end),
                Some(b'#') if after > end => return Some(end),
                Some(b'{') => end = self.action_end(after)?,
                _ => return None,
            }
        }
    }

    /// True if an action starts between two places.
    pub(super) fn has_action_between(&self, start: usize, end: usize) -> bool {
        let index = self.actions.partition_point(|action| (action.start as usize) < start);
        self.actions
            .get(index)
            .is_some_and(|action| (action.start as usize) < end)
    }
}

#[cfg(test)]
mod tests {
    use super::find_actions;

    fn actions(text: &str) -> Vec<&str> {
        find_actions(text.as_bytes())
            .into_iter()
            .map(|action| text.get(action.range()).unwrap())
            .collect()
    }

    #[test]
    fn actions_end_where_the_template_language_ends_them() {
        assert_eq!(
            actions("a {{ x }} b {% if y %} {# no }} #} {{- z -}}"),
            ["{{ x }}", "{% if y %}", "{# no }} #}", "{{- z -}}"]
        );
        assert_eq!(
            actions(r#"{{ "}}" }} {{ `}}\` }} {{ '\'}}' }}"#),
            [r#"{{ "}}" }}"#, r"{{ `}}\` }}", r"{{ '\'}}' }}"]
        );
        assert_eq!(
            actions("{{/* }} */}} {{- /* it's */ -}}"),
            ["{{/* }} */}}", "{{- /* it's */ -}}"]
        );
        assert_eq!(actions("{{ it's }}"), ["{{ it's }}"]);
    }

    #[test]
    fn broken_actions_are_no_actions() {
        assert_eq!(actions("{{ a {{ b }}"), ["{{ b }}"]);
        assert_eq!(actions("{{ a {b} {"), [""; 0]);
        assert_eq!(actions("{{"), [""; 0]);
        assert_eq!(actions(""), [""; 0]);
    }
}
