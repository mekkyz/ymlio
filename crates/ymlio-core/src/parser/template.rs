//! Finds template actions: `{{ }}` of Go and Jinja, `{% %}` and `{# #}` of Jinja.

use super::{Parser, is_break};
use crate::text::{Span, offset};
use std::collections::HashSet;

/// Quotes are ignored in longer actions, to keep the search fast.
const LONGEST: usize = 1 << 16;

/// How an action relates to others.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    /// No relation, such as `{{ .name }}`.
    Alone,
    /// A comment or a variable, which prints nothing.
    Nothing,
    /// `if`, `range` and the like.
    Opens,
    /// `define` and `macro`, whose content is rendered elsewhere.
    Defines,
    Else,
    Ends,
}

/// The position of an action in its block from `if` to `end`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Link {
    role: Role,
    /// The action that opens the block.
    pub(super) first: Option<usize>,
    /// The next `else` of the block, or its `end`.
    pub(super) next: Option<usize>,
}

impl Link {
    pub(super) fn opens(&self) -> bool {
        matches!(self.role, Role::Opens | Role::Defines)
    }

    pub(super) fn is_else(&self) -> bool {
        self.role == Role::Else
    }

    pub(super) fn ends(&self) -> bool {
        self.role == Role::Ends
    }
}

/// The `${{ }}` of GitHub is plain YAML and does not count.
pub(crate) fn has_marks(text: &str) -> bool {
    let is_own = |(place, _): (usize, &str)| !text.get(..place).is_some_and(|before| before.ends_with('$'));
    text.contains("{%") || text.match_indices("{{").any(is_own)
}

pub(super) fn has_definition(text: &str) -> bool {
    text.contains("define") || text.contains("macro")
}

/// True for an `if`, `else`, `end` and the like.
pub(crate) fn has_block(text: &str) -> bool {
    read(text)
        .1
        .iter()
        .any(|link| link.opens() || link.is_else() || link.ends())
}

/// Each `define` and `macro` up to its end, in source order.
pub(crate) fn definitions(text: &str) -> Vec<Span> {
    let (actions, links) = read_without_definitions(text);
    let blocks = actions.into_iter().zip(links);
    blocks
        .filter(|(_, link)| link.role == Role::Defines)
        .map(|(action, _)| action)
        .collect()
}

/// All actions of a text and how they relate.
pub(super) fn read(text: &str) -> (Vec<Span>, Vec<Link>) {
    let actions = find_actions(text.as_bytes());
    let links = link(text, &actions);
    (actions, links)
}

/// Like [`read`], but everything from a `define` to its `end` is one action.
pub(super) fn read_without_definitions(text: &str) -> (Vec<Span>, Vec<Link>) {
    let (actions, links) = read(text);
    let mut joined: Vec<Span> = Vec::with_capacity(actions.len());
    for (action, link) in actions.iter().zip(&links) {
        let covered = joined.last().map_or(0, |last| last.end);
        if action.start < covered {
            continue;
        }
        let end = match link.next.filter(|_| link.role == Role::Defines) {
            Some(next) => actions.get(next).map_or(action.end, |end| end.end),
            None => action.end,
        };
        joined.push(Span { end, ..*action });
    }
    let links = link(text, &joined);
    (joined, links)
}

/// The branch around each place: where it starts to count, and its range. `None` outside of all blocks.
pub(crate) fn branches(text: &str) -> Vec<(usize, Option<Span>)> {
    let (actions, links) = read(text);
    let mut found = vec![(0, None)];
    let mut open = Vec::new();
    for (action, link) in actions.iter().zip(&links) {
        if link.is_else() || link.ends() {
            open.pop();
        }
        if link.opens() || link.is_else() {
            let next = link.next.and_then(|next| actions.get(next));
            let end = next.map_or(offset(text.len()), |next| next.start);
            open.push(Span { end, ..*action });
        }
        if link.opens() || link.is_else() || link.ends() {
            found.push((action.start as usize, open.last().copied()));
        }
    }
    found
}

/// What stays of the blocks that are not around a place.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Others {
    First,
    /// Nothing is left of a block without `else`.
    Else,
    /// The branch with the condition of a block around the place, otherwise like `Else`.
    Same,
}

/// The text as it is on one way through the template that leads to `at`, with all line breaks. `None` in a definition,
/// because its text is only a part of something.
pub(crate) fn one_way_to(text: &str, at: usize, others: Others) -> Option<String> {
    let (actions, links) = read(text);
    let start_of = |index: usize| actions.get(index).map_or(text.len(), |action| action.start as usize);
    let end_of = |index: usize| links.get(index).and_then(|link| link.next).map(start_of);
    let has_place = |index: &usize| end_of(*index).is_some_and(|end| (start_of(*index)..end).contains(&at));
    let branches_of = |first: usize| {
        let all = std::iter::successors(Some(first), |index| links.get(*index)?.next);
        let branches = all.filter(|index| links.get(*index).is_some_and(|link| !link.ends()));
        branches.collect::<Vec<usize>>()
    };
    let condition_of = |first: usize, branch: usize| condition(text, &actions, first, branch);
    let first_of = |index: usize| links.get(index).and_then(|link| link.first).unwrap_or(index);
    let opens = |index: &usize| links.get(*index).is_some_and(Link::opens);
    let around = (0..links.len()).filter(has_place);
    let known: HashSet<_> = around.map(|index| condition_of(first_of(index), index)).collect();
    let mut stays = vec![false; links.len()];
    for first in (0..links.len()).filter(opens) {
        let branches = branches_of(first);
        let last = branches.last().copied().filter(|last| *last != first);
        let chosen = match branches.iter().copied().find(|branch| has_place(branch)) {
            Some(_) if links.get(first).is_some_and(|link| link.role == Role::Defines) => return None,
            Some(branch) => Some(branch),
            None if others == Others::First => Some(first),
            None if others == Others::Else => last,
            None => {
                let mut same = branches.iter().copied();
                same.find(|branch| known.contains(&condition_of(first, *branch)))
                    .or(last)
            }
        };
        if let Some(stays) = chosen.and_then(|chosen| stays.get_mut(chosen)) {
            *stays = true;
        }
    }
    let mut kept = String::with_capacity(text.len());
    let mut done = 0;
    for (index, link) in links.iter().enumerate() {
        let is_branch = link.opens() || link.is_else();
        let (start, Some(end)) = (start_of(index), end_of(index).filter(|_| is_branch)) else {
            continue;
        };
        if start < done || stays.get(index).is_some_and(|stays| *stays) {
            continue;
        }
        kept.push_str(text.get(done..start).unwrap_or_default());
        let breaks = text.get(start..end).unwrap_or_default().chars();
        kept.extend(breaks.filter(|letter| matches!(letter, '\n' | '\r')));
        done = end;
    }
    kept.push_str(text.get(done..).unwrap_or_default());
    Some(kept)
}

/// The words of `if x` and `else if x`. An `else` has the ones of its `if`, and is marked.
fn condition(text: &str, actions: &[Span], first: usize, branch: usize) -> (bool, String) {
    let words = |index: usize| {
        let action = actions.get(index).and_then(|action| text.get(action.range()));
        let action = action.unwrap_or_default();
        let inside = action.trim_matches(['{', '}', '%', '-', '+', ' ', '\t', '\r', '\n']);
        inside
            .split_whitespace()
            .map(|word| if word == "elif" { "if" } else { word })
            .collect::<Vec<_>>()
    };
    match words(branch).as_slice() {
        ["else"] => (true, words(first).join(" ")),
        ["else", rest @ ..] | rest => (false, rest.join(" ")),
    }
}

fn link(text: &str, actions: &[Span]) -> Vec<Link> {
    let mut links = Vec::with_capacity(actions.len());
    // the first and the last action of each open block
    let mut open: Vec<(usize, usize)> = Vec::new();
    for (index, action) in actions.iter().enumerate() {
        let role = role(text.get(action.range()).unwrap_or_default());
        let mut first = None;
        match role {
            Role::Opens | Role::Defines => open.push((index, index)),
            Role::Else | Role::Ends => {
                if let Some((opens, last)) = open.last_mut() {
                    first = Some(*opens);
                    let before = std::mem::replace(last, index);
                    if let Some(Link { next, .. }) = links.get_mut(before) {
                        *next = Some(index);
                    }
                }
                if role == Role::Ends {
                    open.pop();
                }
            }
            Role::Alone | Role::Nothing => {}
        }
        links.push(Link {
            role,
            first,
            next: None,
        });
    }
    links
}

fn role(action: &str) -> Role {
    if action.starts_with("{#") {
        return Role::Nothing;
    }
    let is_jinja = action.starts_with("{%");
    let inside = action
        .get(2..)
        .unwrap_or_default()
        .trim_start_matches(['-', '+', ' ', '\t', '\r', '\n']);
    if inside.starts_with("/*") || inside.starts_with('$') && is_assignment(inside) {
        return Role::Nothing;
    }
    // {{ block_size }} and {{ end2 }} are names
    let word = inside
        .split(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_')
        .next()
        .unwrap_or_default();
    match word {
        "else" | "elif" => Role::Else,
        "if" | "with" | "block" => Role::Opens,
        "break" | "continue" if !is_jinja => Role::Nothing,
        "range" if !is_jinja => Role::Opens,
        "define" if !is_jinja => Role::Defines,
        "end" if !is_jinja => Role::Ends,
        "for" | "filter" | "call" if is_jinja => Role::Opens,
        "macro" if is_jinja => Role::Defines,
        "endif" | "endwith" | "endblock" | "endfor" | "endfilter" | "endcall" | "endmacro" if is_jinja => Role::Ends,
        _ => Role::Alone,
    }
}

/// `$name := value` and `$name = value`, but not `$name == value`.
fn is_assignment(action: &str) -> bool {
    let name = |letter: char| letter.is_alphanumeric() || matches!(letter, '$' | '_' | ',' | ' ');
    let rest = action.trim_start_matches(name);
    rest.starts_with(":=") || rest.starts_with('=') && !rest.starts_with("==")
}

pub(crate) fn find_actions(bytes: &[u8]) -> Vec<Span> {
    let mut found = Vec::new();
    // the next closing mark of each kind, so that the text is searched only once
    let mut next_closes = [Some(0), Some(0), Some(0)];
    let mut next_comment_end = Some(0);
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
        match next_close.and_then(|place| action_end(bytes, start, close, place, &mut next_comment_end)) {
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

/// The end of the action, or `None` if another one starts inside it.
fn action_end(
    bytes: &[u8],
    start: usize,
    close: [u8; 2],
    first_close: usize,
    next_comment_end: &mut Option<usize>,
) -> Option<usize> {
    if close == *b"#}" {
        return Some(first_close + 2);
    }
    let limit = (start + LONGEST).min(bytes.len());
    let mut at = start;
    while matches!(bytes.get(at), Some(b'-' | b'+' | b' ' | b'\t' | b'\r' | b'\n')) {
        at += 1;
    }
    if bytes.get(at..).is_some_and(|rest| rest.starts_with(b"/*")) {
        if next_comment_end.is_some_and(|place| place < at) {
            *next_comment_end = find(bytes, at, bytes.len(), *b"*/");
        }
        let comment_end = next_comment_end.filter(|place| place + 2 <= limit)?;
        return find(bytes, comment_end, limit, close).map(|place| place + 2);
    }
    let open = if close == *b"}}" { *b"{{" } else { *b"{%" };
    while at + 1 < limit {
        let pair = [*bytes.get(at)?, *bytes.get(at + 1)?];
        let text_end = |quote| {
            let end = quote_end(bytes, at, limit, quote);
            end.or_else(|| long_text_end(bytes, at, limit, quote, [open, close]))
        };
        match pair {
            [quote @ (b'"' | b'`' | b'\''), _] => match text_end(quote) {
                Some(end) => at = end,
                // a lone quote is an apostrophe, as in {{ it's }}
                None => {
                    let next_close = if first_close < at {
                        find(bytes, at, limit, close)?
                    } else {
                        first_close
                    };
                    let is_whole = next_close - start < LONGEST && find(bytes, at, next_close, open).is_none();
                    return is_whole.then_some(next_close + 2);
                }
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

/// The end of a Jinja text over several lines. `None` with a mark in it, because the quotes can be two apostrophes then.
fn long_text_end(bytes: &[u8], start: usize, limit: usize, quote: u8, marks: [[u8; 2]; 2]) -> Option<usize> {
    let mut at = start + 1;
    while at < limit {
        match *bytes.get(at)? {
            byte if byte == quote => return Some(at + 1),
            b'\\' => at += 2,
            byte if marks.contains(&[byte, *bytes.get(at + 1)?]) => return None,
            _ => at += 1,
        }
    }
    None
}

impl Parser<'_> {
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

    /// The end of the actions here if nothing else follows on the line.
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

    /// True if the actions in between only control what is printed, such as `{{ if x }}`.
    pub(super) fn is_silent(&self, start: usize, end: usize) -> bool {
        let first = self.actions.partition_point(|action| (action.start as usize) < start);
        let actions = self.actions.iter().zip(&self.links).skip(first);
        actions
            .take_while(|(action, _)| (action.start as usize) < end)
            .all(|(_, link)| link.role != Role::Alone)
    }

    pub(super) fn has_action_between(&self, start: usize, end: usize) -> bool {
        let index = self.actions.partition_point(|action| (action.start as usize) < start);
        self.actions
            .get(index)
            .is_some_and(|action| (action.start as usize) < end)
    }
}

#[cfg(test)]
mod tests {
    use super::{Others, Role, branches, find_actions, one_way_to, read, read_without_definitions, role};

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
        assert_eq!(
            actions("{{-\n/* }} or it's {{ x */\n-}} {{-\t/* it's */ -}}"),
            ["{{-\n/* }} or it's {{ x */\n-}}", "{{-\t/* it's */ -}}"]
        );
        assert_eq!(actions("{{ it's }}"), ["{{ it's }}"]);
        for text in ["{{ '{{' ~ 'a\nb' }}", "{{ '}}' ~ 'a\nb' }}"] {
            assert_eq!(actions(text), [text]);
        }
    }

    #[test]
    fn a_text_over_several_lines_can_stand_before_a_mark_in_quotes() {
        for text in [
            "{{ \"a\nb\" ~ \"}}\" }}",
            "{{ 'a\n\\'b' ~ '{{' ~ \"\n\" ~ '}}' }}",
            "{% set a = \"a\n\nb\" ~ \"%}\" %}",
            "{{ \"it's\nb\" ~ '}}' }}",
        ] {
            assert_eq!(actions(text), [text]);
        }
        assert_eq!(
            actions("a: {{ it's }}\nb: {{ that's }}"),
            ["{{ it's }}", "{{ that's }}"]
        );
        assert_eq!(actions("{{ it's\nthat's }} \"}}\""), ["{{ it's\nthat's }}"]);
    }

    #[test]
    fn blocks_know_their_branches() {
        let text = "{{ if a }}{{ b }}{{- else if c }}{{ range d }}{{ end }}{{ else }}{{/* end */}}{{ end }}{{ end }}{{ else }}";
        let links: Vec<_> = read(text)
            .1
            .iter()
            .map(|link| (link.role, link.first, link.next))
            .collect();
        assert_eq!(
            links,
            [
                (Role::Opens, None, Some(2)),
                (Role::Alone, None, None),
                (Role::Else, Some(0), Some(5)),
                (Role::Opens, None, Some(4)),
                (Role::Ends, Some(3), None),
                (Role::Else, Some(0), Some(7)),
                (Role::Nothing, None, None),
                (Role::Ends, Some(0), None),
                (Role::Ends, None, None),
                (Role::Else, None, None),
            ]
        );
        for (action, expected) in [
            ("{{-if x}}", Role::Opens),
            ("{{ iffy }}", Role::Alone),
            ("{{ block_size }}", Role::Alone),
            ("{{ end2 }}", Role::Alone),
            ("{% if_x %}", Role::Alone),
            ("{{ $end }}", Role::Alone),
            ("{{ .end }}", Role::Alone),
            ("{%- endif -%}", Role::Ends),
            ("{% end %}", Role::Alone),
            ("{{ for x }}", Role::Alone),
            ("{# if #}", Role::Nothing),
            ("{{- /* if */ -}}", Role::Nothing),
            ("{{ $a := 1 }}", Role::Nothing),
            ("{{- $a = 1 -}}", Role::Nothing),
            ("{{ $a }}", Role::Alone),
            ("{{ $a == 1 }}", Role::Alone),
            ("{{ $.a }}", Role::Alone),
            ("{{", Role::Alone),
        ] {
            assert_eq!(role(action), expected, "{action}");
        }
    }

    #[test]
    fn one_way_has_only_its_own_branches() {
        let text = "a\n{{ if b }}\nc\n{{ else if d }}\ne\n{{ if f }}g{{ end }}\nh\n{{ else }}\ni\n{{ end }}\n{{ range j }}\nk\n{{ end }}\nl\n";
        let way = |to: &str| one_way_to(text, text.find(to).unwrap(), Others::Else).unwrap();
        assert_eq!(
            way("h"),
            "a\n\n\n{{ else if d }}\ne\n{{ end }}\nh\n\n\n{{ end }}\n\n\n{{ end }}\nl\n"
        );
        assert_eq!(
            way("l\n"),
            "a\n\n\n\n\n\n\n{{ else }}\ni\n{{ end }}\n\n\n{{ end }}\nl\n"
        );
        let text = "{{ if a }}\nb\n{{ else }}\nc\n{{ end }}\n{{ if d }}\ne\n{{ end }}\nf";
        for (others, way) in [
            (
                Others::First,
                "{{ if a }}\nb\n\n\n{{ end }}\n{{ if d }}\ne\n{{ end }}\nf",
            ),
            (Others::Else, "\n\n{{ else }}\nc\n{{ end }}\n\n\n{{ end }}\nf"),
        ] {
            assert_eq!(one_way_to(text, text.len() - 1, others).unwrap(), way);
        }
        let text = "{{if a}}\nb\n{{ else if c }}\nd\n{{ else }}\ne\n{{ end }}\n{{ if f }}g{{ end }}\n{{- if c }}\nh{{ else }}i{{ end }}";
        for (to, way) in [
            (
                "h{{",
                "\n\n{{ else if c }}\nd\n\n\n{{ end }}\n{{ end }}\n{{- if c }}\nh{{ end }}",
            ),
            (
                "i{{",
                "\n\n\n\n{{ else }}\ne\n{{ end }}\n{{ end }}\n\n{{ else }}i{{ end }}",
            ),
        ] {
            assert_eq!(one_way_to(text, text.find(to).unwrap(), Others::Same).unwrap(), way);
        }
        let jinja = "{% if a %}b{% elif c %}d{% endif %}{%- if c -%}f{% endif %}";
        let way = one_way_to(jinja, jinja.rfind("f{%").unwrap(), Others::Same).unwrap();
        assert_eq!(way, "{% elif c %}d{% endif %}{%- if c -%}f{% endif %}");
        for text in ["{{ define \"a\" }}b{{ end }}", "{% macro a() %}b{% endmacro %}"] {
            assert_eq!(one_way_to(text, text.find('b').unwrap(), Others::Else), None);
        }
        assert_eq!(one_way_to("{{ if a }}b", 10, Others::Else).unwrap(), "{{ if a }}b");
    }

    #[test]
    fn each_place_knows_its_branch() {
        let text = "a{{ if b }}c{{ if d }}e{{ end }}f{{ else }}g{{ end }}h{{ end }}i{{ if j }}k";
        let branches = branches(text);
        let around = |letter: char| {
            let at = text.find(&format!("}}}}{letter}")).map_or(0, |at| at + 2);
            let next = branches.partition_point(|(start, _)| *start <= at);
            branches[next - 1].1.map(|branch| text.get(branch.range()).unwrap())
        };
        assert_eq!(around('a'), None);
        assert_eq!(around('c'), Some("{{ if b }}c{{ if d }}e{{ end }}f"));
        assert_eq!(around('e'), Some("{{ if d }}e"));
        assert_eq!(around('f'), around('c'));
        assert_eq!(around('g'), Some("{{ else }}g"));
        assert_eq!((around('h'), around('i')), (None, None));
        assert_eq!(around('k'), Some("{{ if j }}k"));
    }

    #[test]
    fn a_definition_becomes_one_action() {
        let text = "a{{ define \"x\" }}b{{ if c }}d{{ end }}e{{ end }}f{{ define \"never ends\" }}{{ g }}";
        let actions = read_without_definitions(text).0;
        let found: Vec<_> = actions.iter().map(|action| text.get(action.range()).unwrap()).collect();
        assert_eq!(
            found,
            [
                "{{ define \"x\" }}b{{ if c }}d{{ end }}e{{ end }}",
                "{{ define \"never ends\" }}",
                "{{ g }}"
            ]
        );
    }

    #[test]
    fn many_comments_that_never_end_take_no_longer_than_one() {
        let start = std::time::Instant::now();
        let text = "{{/*".repeat(100_000) + "}}";
        assert_eq!(actions(&text), [""; 0]);
        assert!(start.elapsed().as_secs() < 20);
    }

    #[test]
    fn broken_actions_are_no_actions() {
        assert_eq!(actions("{{ a {{ b }}"), ["{{ b }}"]);
        assert_eq!(actions("{{ a {b} {"), [""; 0]);
        assert_eq!(actions("{{"), [""; 0]);
        assert_eq!(actions(""), [""; 0]);
    }
}
