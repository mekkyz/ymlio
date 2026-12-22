//! Prints a tree in the notation of the official test suite.

use ymlio_core::{Kind, Style, Tree, Visit};

/// One line per event, followed by the mistakes.
pub(crate) fn events(tree: &Tree) -> String {
    let mut lines = vec!["+STR".to_string()];
    for document in tree.documents() {
        lines.push(if document.has_start_mark { "+DOC ---" } else { "+DOC" }.into());
        for visit in document.root.iter().flat_map(|root| tree.walk(*root)) {
            lines.push(event(tree, visit));
        }
        lines.push(if document.has_end_mark { "-DOC ..." } else { "-DOC" }.into());
    }
    lines.push("-STR".into());
    for problem in tree.problems() {
        let (line, column) = problem.place.map_or((0, 0), |place| (place.line, place.column));
        lines.push(format!("ERROR {line}:{column} {}: {}", problem.code, problem.message));
    }
    lines.join("\n") + "\n"
}

fn event(tree: &Tree, visit: Visit) -> String {
    let (Visit::Enter(id) | Visit::Leave(id)) = visit;
    let node = tree.node(id);
    let mut line = match (visit, node.kind, node.style) {
        (Visit::Leave(_), Kind::Map, _) => return "-MAP".into(),
        (Visit::Leave(_), ..) => return "-SEQ".into(),
        (_, Kind::Alias, _) => return format!("=ALI *{}", tree.alias(id)),
        (_, Kind::Map, Style::Flow) => "+MAP {}".to_string(),
        (_, Kind::List, Style::Flow) => "+SEQ []".to_string(),
        (_, Kind::Map, _) => "+MAP".to_string(),
        (_, Kind::List, _) => "+SEQ".to_string(),
        (_, Kind::Scalar, _) => "=VAL".to_string(),
    };
    if let Some(anchor) = tree.anchor(id) {
        line.push_str(&format!(" &{anchor}"));
    }
    if let Some(tag) = tree.explicit_tag(id) {
        line.push_str(&format!(" <{tag}>"));
    }
    if node.kind == Kind::Scalar {
        let mark = match node.style {
            Style::Single => '\'',
            Style::Double => '"',
            Style::Literal => '|',
            Style::Folded => '>',
            _ => ':',
        };
        let value = tree
            .value(id)
            .replace('\\', "\\\\")
            .replace('\n', "\\n")
            .replace('\t', "\\t");
        line.push_str(&format!(" {mark}{}", value.replace('\r', "\\r").replace('\x08', "\\b")));
    }
    line
}
