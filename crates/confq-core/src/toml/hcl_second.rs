//! Reads HCL again with a parser from other people. Every value has to be at the same place with the same path and kind.

use super::{Origin, hcl::kind_of};
use crate::problem::{Problem, Result};
use crate::second_opinion::SecondOpinion;
use crate::text::{Span, offset};
use crate::tree::{Kind, NodeId, Style, Tree};
use hcl_edit::Span as _;
use hcl_edit::expr::{Expression, ObjectKey};
use hcl_edit::structure::{Body, Structure};
use hcl_edit::template::Element;
use std::collections::HashMap;

/// Its path, its kind, where it is, and its text if it has no `${ }`.
type Place = (Vec<String>, &'static str, Span, String);

/// The text for the other parser. It reads an empty `<<END` up to the next `END` further down, so there it gets quotes
/// of the same length.
fn text_of(tree: &Tree) -> String {
    let mut text = tree.text().to_string();
    for token in tree
        .tokens()
        .iter()
        .filter(|token| is_empty_heredoc(tree.raw(token.span)))
    {
        text.replace_range(token.span.range(), &format!("\"{}\"", stand_in(tree.raw(token.span))));
    }
    text
}

fn is_empty_heredoc(raw: &str) -> bool {
    raw.starts_with("<<") && raw.lines().count() == 2
}

/// What is between these quotes.
fn stand_in(raw: &str) -> String {
    let bytes = raw.bytes().skip(1).take(raw.len().saturating_sub(2));
    bytes.map(|byte| if byte == b'\n' { '\n' } else { ' ' }).collect()
}

/// A mistake that only the other parser finds.
pub(crate) fn mistake(tree: &Tree) -> Option<Problem> {
    let text = text_of(tree);
    let body = text.trim_start_matches(crate::text::BYTE_ORDER_MARK);
    let error = hcl_edit::parser::parse_body(body).err()?;
    let place = tree.place(offset(text.len() - body.len() + error.location().offset()));
    // such as merge({ a = 1, a = 2 }), which HashiCorp's own parser takes
    let problem = if error.message().contains("redefined object key") {
        let message = "the same key is twice in one map here, so one of the two values is lost";
        Problem::new("double-key", message, "remove one of them or rename it")
    } else {
        let message = format!("a second parser cannot read this ({})", error.message());
        Problem::new("syntax", message, "check this line and the one above it")
    };
    Some(problem.at(place))
}

pub(crate) fn compare(tree: &Tree) -> Result<SecondOpinion> {
    let whole = text_of(tree);
    let text = whole.trim_start_matches(crate::text::BYTE_ORDER_MARK);
    let moved = whole.len() - text.len();
    let body = match hcl_edit::parser::parse_body(text) {
        Ok(body) => body,
        Err(error) => {
            let place = error.location();
            return Ok(SecondOpinion::Refused(format!(
                "line {}: {}",
                place.line(),
                error.message()
            )));
        }
    };
    let mut theirs = Vec::new();
    of_body(&body, &[], (text, moved), &mut theirs);
    let mut ours = Vec::new();
    if let Some(root) = tree.first_root() {
        of_tree(tree, root, &[], &mut ours);
    }
    ours.sort_unstable();
    theirs.sort_unstable();
    if ours == theirs {
        return Ok(SecondOpinion::Agrees);
    }
    let hint = "nothing was written, write this place in a simpler way or report it";
    let problem = Problem::new("second-opinion", "a second parser reads this value differently", hint);
    let other = ours.iter().zip(&theirs).find(|(one, two)| one != two);
    Err(match other {
        Some(((_, _, span, _), _)) => problem.at(tree.place(span.start)),
        None => problem,
    })
}

fn below(path: &[String], step: impl Into<String>) -> Vec<String> {
    path.iter().cloned().chain([step.into()]).collect()
}

fn of_tree(tree: &Tree, id: NodeId, path: &[String], places: &mut Vec<Place>) {
    let node = tree.node(id);
    let origin = tree.origin(id);
    match node.kind {
        Kind::Map => {
            if tree.parent(id).is_some() && matches!(origin, Some(Origin::Header | Origin::Inline)) {
                let end = node.span.end;
                let (kind, span) = match origin {
                    // the other parser does not say where the { is
                    Some(Origin::Header) => ("a block", Span { start: end, end }),
                    _ => ("a map", node.span),
                };
                places.push((path.to_vec(), kind, span, String::new()));
            }
            for (key, value) in tree.entries(id) {
                let name = tree.value(key);
                let name = if has_template(&name) {
                    name.into_owned()
                } else {
                    without_marks(&name)
                };
                of_tree(tree, value, &below(path, name), places);
            }
        }
        Kind::List => {
            if origin == Some(Origin::Inline) {
                places.push((path.to_vec(), "a list", node.span, String::new()));
            }
            for (number, item) in tree.children(id).enumerate() {
                of_tree(tree, item, &below(path, format!("[{number}]")), places);
            }
        }
        Kind::Scalar | Kind::Alias => {
            let kind = kind_of(tree.raw(node.span));
            let value = tree.value(id);
            let is_plain = kind == "a text" && !has_template(&value);
            let raw = tree.raw(node.span);
            let value = match node.style {
                Style::Literal if is_empty_heredoc(raw) => stand_in(raw).into(),
                Style::Literal => without_margin(&value).into(),
                _ => value,
            };
            let value = if is_plain { without_marks(&value) } else { String::new() };
            places.push((path.to_vec(), kind, node.span, value));
        }
    }
}

/// `$${` is a `${` that starts nothing.
fn without_marks(text: &str) -> String {
    text.replace("$${", "${").replace("%%{", "%{")
}

/// The two count the margin of `<<-` in other ways if a line has only blanks.
fn without_margin(text: &str) -> String {
    text.trim_end().lines().map(str::trim).collect::<Vec<_>>().join("\n")
}

fn has_template(text: &str) -> bool {
    let text = text.replace("$${", "").replace("%%{", "");
    text.contains("${") || text.contains("%{")
}

fn of_body(body: &Body, path: &[String], source: (&str, usize), places: &mut Vec<Place>) {
    let names = |structure: &Structure| -> Option<Vec<String>> {
        let block = structure.as_block()?;
        let labels = block.labels.iter().map(|label| label.as_str().to_string());
        Some([block.ident.as_str().to_string()].into_iter().chain(labels).collect())
    };
    let mut counts: HashMap<Vec<String>, usize> = HashMap::new();
    for names in body.iter().filter_map(names) {
        *counts.entry(names).or_default() += 1;
    }
    let mut seen: HashMap<Vec<String>, usize> = HashMap::new();
    for structure in body {
        match structure {
            Structure::Attribute(attribute) => {
                of_expression(&attribute.value, &below(path, attribute.key.as_str()), source, places);
            }
            Structure::Block(block) => {
                let names = names(structure).unwrap_or_default();
                let mut path: Vec<String> = path.iter().chain(&names).cloned().collect();
                if counts.get(&names).is_some_and(|count| *count > 1) {
                    let number = seen.entry(names).or_default();
                    path.push(format!("[{number}]"));
                    *number += 1;
                }
                let end = block.span().map_or(0, |span| span.end + source.1);
                places.push((path.clone(), "a block", Span::new(end, end), String::new()));
                of_body(&block.body, &path, source, places);
            }
        }
    }
}

fn of_expression(value: &Expression, path: &[String], (source, moved): (&str, usize), places: &mut Vec<Place>) {
    let span = value.span().unwrap_or_default();
    let span = Span::new(span.start + moved, span.end + moved);
    let (kind, text) = match value {
        Expression::Null(_) => ("null", String::new()),
        Expression::Bool(_) => ("true or false", String::new()),
        Expression::Number(_) => ("a number", String::new()),
        Expression::String(text) => ("a text", text.value().clone()),
        Expression::StringTemplate(_) => ("a text", String::new()),
        Expression::HeredocTemplate(lines) => {
            let piece = |element: &Element| element.as_literal().map(|text| text.as_str().to_string());
            let pieces: Option<String> = lines.template.iter().map(piece).collect();
            ("a text", pieces.map(|text| without_margin(&text)).unwrap_or_default())
        }
        Expression::Array(_) => ("a list", String::new()),
        Expression::Object(_) => ("a map", String::new()),
        _ => ("an expression", String::new()),
    };
    places.push((path.to_vec(), kind, span, text));
    if let Expression::Array(items) = value {
        for (number, item) in items.iter().enumerate() {
            of_expression(item, &below(path, format!("[{number}]")), (source, moved), places);
        }
    }
    if let Expression::Object(entries) = value {
        for (key, value) in entries {
            let key = match key {
                ObjectKey::Ident(name) => name.as_str().to_string(),
                ObjectKey::Expression(Expression::String(text)) => text.value().clone(),
                ObjectKey::Expression(other) => {
                    let raw = other.span().and_then(|span| source.get(span)).unwrap_or_default();
                    raw.trim_matches('"').to_string()
                }
            };
            of_expression(value.expr(), &below(path, key), (source, moved), places);
        }
    }
}
