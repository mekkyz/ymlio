//! An alias stays if it has the new value already, because its anchor got the same one.

use super::{Editor, read_again};
use crate::change::{Action, Change};
use crate::entries::Places;
use crate::expected::{Expected, Item, Source};
use crate::path::Path;
use crate::proof::difference;
use crate::tree::{Kind, NodeId, Syntax, Tree};
use crate::write::parse_plain;
use std::collections::{HashMap, HashSet};

/// A new value in place of an alias that would have it anyway.
struct Needless {
    place: (usize, Path),
    value: NodeId,
    /// The new value of the anchor.
    anchored: NodeId,
}

impl<'t> Editor<'t> {
    /// Leaves an alias as it was if its anchor got the same new value, and names these places. In a template and after
    /// another step than [`Editor::set`], nothing changes.
    pub fn keep_aliases(&mut self) -> Vec<(usize, Path)> {
        // both the anchor and its alias need a new value
        let is_replaced = |change: &&Change| matches!(change.action, Action::Replace(_));
        if self.changes.iter().filter(is_replaced).nth(1).is_none() {
            return Vec::new();
        }
        let before = read_again(self.original, self.syntax);
        // the anchor could be in an {{- if }}
        if self.syntax == Syntax::Template || before.anchors().are_unused() {
            return Vec::new();
        }
        let after = read_again(&self.text, self.syntax);
        let needless = self.needless_values(&before, &after);
        if needless.is_empty() {
            return Vec::new();
        }
        let Some(editor) = self.without(&needless, &after) else {
            return Vec::new();
        };
        *self = editor;
        needless.into_iter().map(|one| one.place).collect()
    }

    fn needless_values(&self, before: &Tree, after: &Tree) -> Vec<Needless> {
        let mut replaced: HashMap<NodeId, Vec<&Change>> = HashMap::new();
        for change in &self.changes {
            if let Action::Replace(_) = change.action
                && let Ok(found) = after.find(change.document, &change.path)
            {
                replaced.entry(found.value).or_default().push(change);
            }
        }
        // `anchors` are the ones that an alias in place of this value could lead to
        let needless = |change: &Change, value: NodeId, anchors: &HashMap<&str, NodeId>| {
            let alias = before.find(change.document, &change.path).ok()?.value;
            let (document, path) = before.locate_value(before.anchors().target(alias)?);
            let anchored = after.find(document, &path).ok()?.value;
            let leads_there = anchors.get(before.alias(alias)) == Some(&anchored);
            let is_same = after.node(value).kind == Kind::Scalar
                && difference(after, anchored, after, value, true).is_none()
                && !has_comment(change);
            (leads_there && is_same && replaced.contains_key(&anchored)).then(|| Needless {
                place: (change.document, change.path.clone()),
                value,
                anchored,
            })
        };
        let mut found = Vec::new();
        for root in after.roots() {
            let mut anchors = HashMap::new();
            for value in after.below(root) {
                let changes = replaced.get(&value).into_iter().flatten();
                found.extend(changes.filter_map(|change| needless(change, value, &anchors)));
                anchors.extend(after.anchor(value).map(|name| (name, value)));
            }
        }
        found
    }

    /// The same steps again without these values. `None` if anything else than the aliases would be different.
    fn without(&self, needless: &[Needless], after: &Tree) -> Option<Editor<'t>> {
        let left_out: HashSet<_> = needless.iter().map(|one| &one.place).collect();
        let mut editor = Editor::of(self.original, self.syntax, self.json);
        for step in self.sets.as_ref()? {
            editor.set_step(step.without(&left_out)).ok()?;
        }
        let tree = read_again(&editor.text, self.syntax);
        let mut expected = Expected::like(&Places::new(after));
        for one in needless {
            let (document, path) = &one.place;
            let node = tree.find(*document, path).ok()?.value;
            if tree.node(node).kind != Kind::Alias {
                return None;
            }
            expected.replace(one.value, Item::Value(Source { tree: &tree, node }));
            expected.lead(&tree, node, one.anchored);
        }
        expected.check(&tree).ok()?;
        Some(editor)
    }
}

fn has_comment(change: &Change) -> bool {
    matches!(&change.action, Action::Replace(value) if parse_plain(value).comments().next().is_some())
}
