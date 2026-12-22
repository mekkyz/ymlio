//! Tabs that libyaml refuses: after an unquoted word in brackets it takes a tab at the start of a line as indentation.

use crate::entries::Places;
use crate::lines::{lines, slice};
use crate::tree::{Kind, NodeId, Style, Tree};
use std::borrow::Cow;

const BLANKS: [char; 2] = [' ', '\t'];
const GAPS: [char; 4] = [' ', '\t', '\n', '\r'];

/// The unquoted words in brackets with such a tab in them or after them.
pub(crate) fn words_before_tabs(tree: &Tree) -> Vec<NodeId> {
    if !tree.text().contains('\t') {
        return Vec::new();
    }
    let is_before_tab = |id: &NodeId| {
        let node = tree.node(*id);
        let brackets = tree
            .parent(*id)
            .filter(|_| node.kind == Kind::Scalar && node.style == Style::Plain);
        brackets
            .is_some_and(|brackets| has_refused_tab(tree, brackets, node.span.start as usize, node.span.end as usize))
    };
    let all = tree.roots().flat_map(|root| tree.below(root));
    all.filter(is_before_tab).collect()
}

/// Looks at the lines that start between the two places or in the gap behind them.
fn has_refused_tab(tree: &Tree, brackets: NodeId, start: usize, end: usize) -> bool {
    let behind = slice(tree.text(), end, tree.text().len());
    let gap = behind.len() - behind.trim_start_matches(GAPS).len();
    let mut below = lines(slice(tree.text(), start, end + gap)).skip(1).peekable();
    if tree.node(brackets).style != Style::Flow || below.peek().is_none() {
        return false;
    }
    let Some(column) = block_column(tree, brackets) else {
        return false;
    };
    below.any(|line| {
        let blanks = line.len() - line.trim_start_matches(BLANKS).len();
        slice(line, 0, blanks).find('\t').is_some_and(|tab| tab <= column)
    })
}

/// The column of the innermost block map or list around a node.
fn block_column(tree: &Tree, id: NodeId) -> Option<usize> {
    let mut around = std::iter::successors(tree.parent(id), |id| tree.parent(*id));
    let block = around.find(|id| tree.node(*id).style == Style::Block)?;
    Some(tree.node(block).indent as usize)
}

impl Places<'_> {
    /// Writes spaces for the tabs in front of the lines of a new value. They have no meaning in brackets.
    pub(crate) fn without_tabs<'v>(&self, brackets: NodeId, value: &'v str) -> Cow<'v, str> {
        if !value.contains('\t') || block_column(self.tree, brackets).is_none() {
            return Cow::Borrowed(value);
        }
        let mut written = String::with_capacity(value.len());
        for (number, line) in lines(value).enumerate() {
            let content = line.trim_start_matches(BLANKS);
            let blanks = slice(line, 0, line.len() - content.len());
            if number == 0 {
                written.push_str(blanks);
            } else {
                written.push_str(&blanks.replace('\t', "  "));
            }
            written.push_str(content);
        }
        Cow::Owned(written)
    }

    /// The comma that keeps a last word apart from a tab before the closing bracket.
    pub(crate) fn comma_before_tab(&self, brackets: NodeId, last: &str, end: usize) -> &'static str {
        let behind = slice(self.text, end, self.text.len());
        let is_last = behind.trim_start_matches(GAPS).starts_with([']', '}']);
        let is_word = !last.ends_with(['"', '\'', ']', '}', ':', ' ']);
        if is_last && is_word && has_refused_tab(self.tree, brackets, end, end) {
            ","
        } else {
            ""
        }
    }
}
