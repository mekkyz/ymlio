//! What is allowed in a template. Only the template knows what its actions write, so in doubt the answer is no.

use crate::entries::{Places, is_gap};
use crate::find::Found;
use crate::lines::line_end;
use crate::parser::template::find_actions;
use crate::path::Path;
use crate::problem::{Problem, Result};
use crate::text::Span;
use crate::tree::{Kind, NodeId, Style, TokenKind};

/// Finds a value that can be changed at its own place, not through an alias and not in an action.
pub(crate) fn target(places: &Places, document: usize, path: &Path) -> Result<Found> {
    let found = find(places, document, path)?;
    if let Some(alias) = found.alias {
        return Err(comes_from_alias(places, alias, path));
    }
    check(places, found.value, path)?;
    Ok(found)
}

/// Finds a value, with messages that fit to a template.
pub(crate) fn find(places: &Places, document: usize, path: &Path) -> Result<Found> {
    places.tree.find(document, path).map_err(|problem| {
        if !places.tree.is_template() || problem.code != "double-key" {
            return problem;
        }
        let twice = problem.message.rsplit_once("there twice").map_or("", |(_, rest)| rest);
        let message = format!("the key {path} is there twice{twice}, and only the template decides which one counts");
        Problem {
            message,
            hint: "change the template itself".into(),
            ..problem
        }
    })
}

pub(crate) fn comes_from_alias(places: &Places, alias: NodeId, path: &Path) -> Problem {
    let tree = places.tree;
    let line = |id: NodeId| tree.place(tree.node(id).span.start).line;
    let name = if tree.node(alias).kind == Kind::Alias {
        tree.alias(alias)
    } else {
        ""
    };
    let message = match tree.anchors().target(alias) {
        Some(anchor) => format!(
            "{path} comes from the alias on line {}, change it at the anchor &{name} on line {}",
            line(alias),
            tree.place(tree.node(anchor).outer_start).line
        ),
        None => format!(
            "{path} comes from the merge key on line {}, change it there",
            line(alias)
        ),
    };
    let hint = "a change there counts for every place with this alias";
    Problem::new("through-alias", message, hint).at(tree.place(tree.node(alias).span.start))
}

/// Refuses a value that has an action in it, or an action behind it that can add something to it.
pub(crate) fn check(places: &Places, value: NodeId, path: &Path) -> Result<()> {
    let is_open = is_open(places, Some(value).filter(|value| !places.is_absent(*value)));
    check_actions(places, value, path, is_open)
}

/// Refuses a new value that would take in what an action behind the old one writes.
pub(crate) fn check_new_value(places: &Places, old: NodeId, path: &Path, new: &str) -> Result<()> {
    let tree = crate::write::parse_plain(new);
    let value = Places::new(&tree);
    let root = value.root(0).filter(|root| !value.is_absent(*root));
    check_actions(places, old, path, is_open(&value, root))
}

/// True if the next lines could add something to a value.
fn is_open(places: &Places, value: Option<NodeId>) -> bool {
    value.is_none_or(|value| matches!(places.node(value).style, Style::Block | Style::Literal | Style::Folded))
}

fn check_actions(places: &Places, value: NodeId, path: &Path, is_open: bool) -> Result<()> {
    if !places.tree.is_template() {
        return Ok(());
    }
    let actions = find_actions(places.text.as_bytes());
    let wrong = |action: &Span, effect: &str| {
        let name = if path.is_empty() {
            "the document".to_string()
        } else {
            path.to_string()
        };
        let place = places.tree.place(action.start);
        let shown = shortened_action(places.tree.raw(*action));
        let line = place.line;
        let message = format!(
            "{name}: the template action {shown} on line {line} {effect}, so only the template decides what it is"
        );
        Err(Problem::new("template-action", message, "change the template itself").at(place))
    };
    let (start, end) = own_range(places, value);
    let overlaps = |action: &&Span| (action.start as usize) < end && action.end as usize > start;
    if let Some(action) = actions.iter().find(overlaps) {
        return wrong(action, "belongs to this value");
    }
    let next = next_content(places, end);
    let behind = |action: &&Span| action.start as usize >= end && (action.start as usize) < next;
    let can_add = |action: &&Span| !is_silent(places.tree.raw(**action)) && !is_in_comment(places, **action);
    match actions.iter().filter(behind).find(can_add).filter(|_| is_open) {
        Some(action) => wrong(action, "can add something to this value"),
        None => Ok(()),
    }
}

/// From the colon or the dash in front of a value to the end of its last line, without a comment there.
fn own_range(places: &Places, value: NodeId) -> (usize, usize) {
    let Some(entry) = places.entry_of(value) else {
        let region = places.region(places.node(value).document as usize).span;
        return (region.start as usize, region.end as usize);
    };
    let (start, end) = (entry.mark.unwrap_or(places.start(value)), places.end(value));
    if places.is_flow(entry.owner) {
        return (start, end);
    }
    let last = if crate::lines::is_line_start(places.text, end) {
        end
    } else {
        line_end(places.text, end)
    };
    let comment = places.comments_between(end, last).first();
    (start, comment.map_or(last, |comment| comment.span.start as usize))
}

/// The place of the next token that is more than a blank, a comment or an action.
fn next_content(places: &Places, at: usize) -> usize {
    let tokens = places.tree.tokens();
    let first = tokens.partition_point(|token| (token.span.start as usize) < at);
    let mut rest = tokens.get(first..).unwrap_or_default().iter();
    rest.find(|token| !is_gap(token.kind))
        .map_or(places.text.len(), |token| token.span.start as usize)
}

fn is_in_comment(places: &Places, action: Span) -> bool {
    let tokens = places.tree.tokens();
    let token = tokens.get(tokens.partition_point(|token| token.span.end <= action.start));
    token.is_some_and(|token| token.kind == TokenKind::Comment)
}

/// Conditions, loops, variables and comments write nothing themselves.
fn is_silent(action: &str) -> bool {
    const GO: [&str; 8] = ["if", "else", "end", "range", "with", "define", "break", "continue"];
    const JINJA: [&str; 16] = [
        "if", "elif", "else", "endif", "for", "endfor", "set", "endset", "macro", "endmacro", "with", "endwith",
        "import", "from", "raw", "endraw",
    ];
    let first_word = |text: &str, words: &[&str]| {
        let end = text
            .find(|letter: char| !letter.is_alphanumeric() && letter != '_')
            .unwrap_or(text.len());
        words.contains(&text.get(..end).unwrap_or_default())
    };
    if let Some(rest) = action.strip_prefix("{%") {
        return first_word(rest.trim_start_matches(['-', '+']).trim_start(), &JINJA);
    }
    let Some(rest) = action.strip_prefix("{{") else {
        return action.starts_with("{#");
    };
    let rest = rest.trim_start_matches('-').trim_start();
    let sets_variable = || {
        let (before, after) = rest.split_once('=').unwrap_or_default();
        let names = before.trim_end_matches(':').trim_end();
        let is_name = |name: &str| {
            let name = name.trim().strip_prefix('$');
            name.is_some_and(|name| name.chars().all(|letter| letter.is_alphanumeric() || letter == '_'))
        };
        !names.is_empty() && names.split(',').all(is_name) && !after.starts_with('=')
    };
    rest.starts_with("/*") || first_word(rest, &GO) || sets_variable()
}

fn shortened_action(action: &str) -> String {
    let words = action.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() > 60 {
        words.chars().take(60).chain("...".chars()).collect()
    } else {
        words
    }
}

/// Refuses new actions in a template, they could change what the ones around them do.
pub(crate) fn check_new_text(places: &Places, text: &str) -> Result<()> {
    if !places.tree.is_template() {
        return Ok(());
    }
    let is_jinja = places.text.contains("{%");
    let Some(mark) = ["{{", "{%", "{#"]
        .into_iter()
        .find(|mark| text.contains(mark) && (*mark != "{#" || is_jinja))
    else {
        return Ok(());
    };
    let message = format!("the new value has {mark} in it, which would start a new template action");
    Err(Problem::new(
        "template-action",
        message,
        "write it into the template yourself",
    ))
}

/// A template cannot be taken apart.
pub(crate) fn check_whole(places: &Places) -> Result<()> {
    if !places.tree.is_template() {
        return Ok(());
    }
    let message =
        "this is a template and stays in one piece, because a cut could leave an if or a range without its end";
    Err(Problem::new("template", message, "split what the template produces"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_some_actions_write_something() {
        for silent in [
            "{{ if .x }}",
            "{{- else -}}",
            "{{end}}",
            "{{/* x */}}",
            "{{- /* x */ -}}",
            "{{ $x := 1 }}",
            "{{ $a, $b = f }}",
            "{{ range .x }}",
            "{% if x %}",
            "{%- endfor %}",
            "{# x #}",
            "{%+ set x = 1 %}",
        ] {
            assert!(is_silent(silent), "{silent}");
        }
        for loud in [
            "{{ .x }}",
            "{{ include \"x\" . }}",
            "{{ iffy }}",
            "{{ $x }}",
            "{{ $x == 1 }}",
            "{{ eq $x 1 }}",
            "{% include x %}",
            "{{ end_x }}",
        ] {
            assert!(!is_silent(loud), "{loud}");
        }
    }
}
