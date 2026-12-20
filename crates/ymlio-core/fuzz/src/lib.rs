//! What must hold for every text, and libyaml as a judge.
//!
//! `cargo fuzz run set -- -dict=yaml.dict -max_len=700` tries random texts for one promise. An input that breaks it goes into
//! `tests/found`, where the usual tests try it again every time.

#[path = "../../tests/held/mod.rs"]
pub mod held;
pub mod libyaml;

/// Both parsers have to say that a promise holds.
pub const JUDGES: &[held::Judge] = &[held::OURSELVES, libyaml::JUDGE];

use ymlio_core::{Kind, NodeId, Options, Style, TokenKind, Tree, Visit, parse_with};

/// Reads a text and checks the promises of a tree.
pub fn check(text: &str, options: Options) {
    let tree = parse_with(text, options);
    assert!(tree.is_covered(), "the tokens do not cover the text");
    let mut at = 0;
    for token in tree.tokens() {
        assert!(text.get(token.span.range()).is_some(), "{token:?} cuts a character");
        assert_eq!(token.span.start, at);
        at = token.span.end;
    }
    for problem in tree.problems().iter().chain(tree.remarks()) {
        let place = problem.place.expect("a problem needs its place");
        assert!(text.is_char_boundary(place.offset), "{problem} cuts a character");
        assert!(!problem.message.is_empty() && !problem.message.ends_with('.'));
    }
    if tree.problems().is_empty() {
        let unread = tree.tokens().iter().find(|token| token.kind == TokenKind::Unread);
        assert_eq!(unread, None, "text was skipped without a problem");
    }
    for document in tree.documents() {
        match document.root {
            Some(root) => check_nodes(&tree, root),
            None => assert!(!tree.problems().is_empty(), "a document without a value"),
        }
    }
    let _ = (tree.unknown_aliases(), tree.anchors().expanded());
}

fn check_nodes(tree: &Tree, root: NodeId) {
    let mut depth = 0_usize;
    let mut before = 0;
    for visit in tree.walk(root) {
        let id = match visit {
            Visit::Enter(id) => id,
            Visit::Leave(_) => {
                depth -= 1;
                continue;
            }
        };
        let node = tree.node(id);
        depth += usize::from(node.is_collection());
        assert!(node.outer_start <= node.span.start && node.span.start <= node.span.end, "{node:?}");
        assert!(tree.text().get(node.outer().range()).is_some(), "{node:?} cuts a character");
        assert_eq!(node.style == Style::Empty, node.kind == Kind::Scalar && node.span.is_empty(), "{node:?}");
        if tree.problems().is_empty() {
            assert!(node.outer_start >= before, "{node:?} starts before the node before it");
            before = node.outer_start;
            if let Some(parent) = tree.parent(id) {
                assert!(tree.node(parent).span.contains(node.outer()), "{node:?} is outside of its parent");
            }
        }
        if node.kind == Kind::Map {
            assert!(tree.children(id).count().is_multiple_of(2), "a key without a value");
        }
        let _ = (tree.value(id), tree.tag(id), tree.reading(id), tree.anchor(id));
    }
    assert_eq!(depth, 0);
}
