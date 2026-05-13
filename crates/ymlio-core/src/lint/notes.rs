//! What is allowed, but probably a mistake or a problem for other programs.

use crate::lines::{is_first_on_line, lines, skip_blanks, slice, without_break};
use crate::problem::Note;
use crate::text::shown_line;
use crate::tree::{NodeId, Style, Tree};

/// The first place of each kind.
pub(super) fn notes(tree: &Tree) -> Vec<Note> {
    if !tree.problems().is_empty() {
        return Vec::new();
    }
    let mut nodes = tree.roots().flat_map(|root| tree.below(root));
    let list = nodes.find(|id| is_list_without_spaces(tree, *id)).map(|id| {
        let first = lines(tree.raw(tree.node(id).span)).next().unwrap_or_default();
        let shown = shown_line(without_break(first));
        let message = format!("a space is missing after the dash of {shown}, so this is a text and not a list");
        Note::new(message).at(tree.place_of(id))
    });
    let mut remarks = tree.remarks().iter();
    let colon = remarks.find(|remark| remark.code == "no-space-after-colon");
    let colon = colon.and_then(|remark| {
        let message = format!("{}, {}", remark.message, remark.hint);
        remark.place.map(|place| Note::new(message).at(place))
    });
    list.into_iter().chain(colon).collect()
}

/// Every line looks like `-"80:80"`.
fn is_list_without_spaces(tree: &Tree, id: NodeId) -> bool {
    let (node, text) = (tree.node(id), tree.text());
    let written = tree.raw(node.span);
    let is_in_brackets = || {
        tree.parent(id)
            .is_some_and(|around| tree.node(around).style == Style::Flow)
    };
    let is_key = || slice(text, skip_blanks(text, node.span.end as usize), text.len()).starts_with(':');
    node.is_plain()
        && ["-\"", "-'"].iter().any(|start| written.starts_with(start))
        && lines(written).all(|line| line.trim().is_empty() || line.trim_start().starts_with('-'))
        && is_first_on_line(text, node.span.start as usize)
        && !is_key()
        && !is_in_brackets()
}
