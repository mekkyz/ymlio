//! Syntax colours, the same as in the interactive view.

use crate::units::Units;
use std::collections::HashSet;
use ymlio_core::{Kind, NodeId, TokenKind, Tree};

/// The page knows these numbers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Key = 0,
    Text = 1,
    Number = 2,
    Word = 3,
    Alias = 4,
    Comment = 5,
    Template = 6,
}

struct Piece {
    start: usize,
    end: usize,
    class: Class,
}

/// Start, end and class of every piece in source order.
pub(crate) fn numbers(tree: &Tree, units: &Units) -> String {
    let mut numbers = String::from("[");
    for piece in pieces(tree) {
        if numbers.len() > 1 {
            numbers.push(',');
        }
        let (start, end) = (units.at(piece.start), units.at(piece.end));
        numbers.push_str(&format!("{start},{end},{}", piece.class as u8));
    }
    numbers.push(']');
    numbers
}

fn pieces(tree: &Tree) -> Vec<Piece> {
    let mut values = values(tree).into_iter().peekable();
    let mut pieces = Vec::new();
    for token in tree.tokens() {
        let (start, end) = (token.span.start as usize, token.span.end as usize);
        let class = match token.kind {
            TokenKind::Comment => Class::Comment,
            TokenKind::Template => Class::Template,
            TokenKind::Anchor | TokenKind::Tag | TokenKind::Alias => Class::Alias,
            TokenKind::Plain
            | TokenKind::Single
            | TokenKind::Double
            | TokenKind::BlockHeader
            | TokenKind::BlockText => {
                while values.next_if(|value| value.end <= start).is_some() {}
                let value = values.peek().filter(|value| value.start <= start);
                value.map_or(Class::Text, |value| value.class)
            }
            _ => continue,
        };
        let raw = tree.raw(token.span);
        if tree.is_template() && class != Class::Template && raw.contains("{{") {
            add_with_actions(&mut pieces, raw, start, class);
        } else {
            pieces.push(Piece { start, end, class });
        }
    }
    pieces
}

fn values(tree: &Tree) -> Vec<Piece> {
    let roots = tree.documents().iter().filter_map(|document| document.root);
    let nodes: Vec<NodeId> = roots.flat_map(|root| tree.below(root)).collect();
    let keys = nodes.iter().flat_map(|id| tree.entries(*id)).map(|(key, _)| key);
    let keys: HashSet<NodeId> = keys.collect();
    let scalars = nodes.iter().filter(|id| tree.node(**id).kind == Kind::Scalar);
    scalars
        .map(|id| Piece {
            start: tree.node(*id).span.start as usize,
            end: tree.node(*id).span.end as usize,
            class: if keys.contains(id) {
                Class::Key
            } else {
                class_of(tree, *id)
            },
        })
        .collect()
}

fn class_of(tree: &Tree, id: NodeId) -> Class {
    if tree.node(id).has_action {
        return Class::Text;
    }
    match tree.tag(id).strip_prefix("tag:yaml.org,2002:").unwrap_or_default() {
        "int" | "float" => Class::Number,
        "bool" | "null" => Class::Word,
        _ => Class::Text,
    }
}

/// Splits a template value into its text and its actions.
fn add_with_actions(pieces: &mut Vec<Piece>, raw: &str, start: usize, class: Class) {
    let mut add = |from: usize, to: usize, class| {
        if from < to {
            pieces.push(Piece {
                start: start + from,
                end: start + to,
                class,
            });
        }
    };
    let mut at = 0;
    while let Some(open) = raw.get(at..).and_then(|rest| rest.find("{{")).map(|found| at + found) {
        let close = raw.get(open..).and_then(|rest| rest.find("}}"));
        let end = close.map_or(raw.len(), |found| open + found + 2);
        add(at, open, class);
        add(open, end, Class::Template);
        at = end;
    }
    add(at, raw.len(), class);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ymlio_core::parse;

    fn coloured(text: &str) -> Vec<(String, Class)> {
        let pieces = pieces(&parse(text));
        let shown = |piece: &Piece| (text.get(piece.start..piece.end).unwrap().to_string(), piece.class);
        pieces.iter().map(shown).collect()
    }

    fn expect(text: &str, expected: &[(&str, Class)]) {
        let expected: Vec<_> = expected
            .iter()
            .map(|(text, class)| (text.to_string(), *class))
            .collect();
        assert_eq!(coloured(text), expected);
    }

    #[test]
    fn every_kind_of_piece_has_its_class() {
        expect(
            "a: &x 1   # note\n\"b\": |\n  text # no comment\nc: {d: yes, e: ~}\nf: *x\n",
            &[
                ("a", Class::Key),
                ("&x", Class::Alias),
                ("1", Class::Number),
                ("# note", Class::Comment),
                ("\"b\"", Class::Key),
                ("|", Class::Text),
                ("  text # no comment\n", Class::Text),
                ("c", Class::Key),
                ("d", Class::Key),
                ("yes", Class::Text),
                ("e", Class::Key),
                ("~", Class::Word),
                ("f", Class::Key),
                ("*x", Class::Alias),
            ],
        );
        expect("- !!int \"3\"\n", &[("!!int", Class::Alias), ("\"3\"", Class::Number)]);
        expect("- !my:int 3\n", &[("!my:int", Class::Alias), ("3", Class::Text)]);
        expect(
            "- !<tag:my.org,2002:bool> no\n",
            &[("!<tag:my.org,2002:bool>", Class::Alias), ("no", Class::Text)],
        );
    }

    #[test]
    fn actions_of_a_template_are_no_text() {
        expect(
            "{{- if .x }}\na: v{{ .y }}-c\n{{- end }}\n",
            &[
                ("{{- if .x }}", Class::Template),
                ("a", Class::Key),
                ("v", Class::Text),
                ("{{ .y }}", Class::Template),
                ("-c", Class::Text),
                ("{{- end }}", Class::Template),
            ],
        );
    }

    #[test]
    fn places_fit_to_javascript() {
        let text = "ü🎉: 1\n";
        assert_eq!(numbers(&parse(text), &Units::new(text)), "[0,3,0,5,6,2]");
    }
}
