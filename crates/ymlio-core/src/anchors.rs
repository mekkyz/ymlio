//! Which alias leads to which anchor.

use crate::problem::Problem;
use crate::text::Span;
use crate::tree::{Kind, NodeId, Tree, Visit};
use std::collections::HashMap;

/// The aliases of a text with their targets.
#[derive(Clone, Debug, Default)]
pub struct Anchors {
    targets: HashMap<NodeId, NodeId>,
    unknown: Vec<NodeId>,
    expanded: u64,
}

impl Anchors {
    /// The node behind an alias, `None` if there is no such anchor before it.
    pub fn target(&self, alias: NodeId) -> Option<NodeId> {
        self.targets.get(&alias).copied()
    }

    /// All aliases without an anchor before them.
    pub fn unknown(&self) -> &[NodeId] {
        &self.unknown
    }

    /// The number of nodes in the largest document if every alias were written out. Texts that explode are found here
    /// at once, without writing anything out.
    pub fn expanded(&self) -> u64 {
        self.expanded
    }

    /// True if the text has no alias that leads somewhere.
    pub(crate) fn are_unused(&self) -> bool {
        self.targets.is_empty()
    }

    pub(crate) fn find(tree: &Tree) -> Anchors {
        let mut found = Anchors::default();
        for root in tree.documents().iter().filter_map(|document| document.root) {
            let mut names: HashMap<&str, (NodeId, u64)> = HashMap::new();
            // the sizes of the maps and lists that are open, below them the size of the document
            let mut open = vec![0];
            for visit in tree.walk(root) {
                let (Visit::Enter(id) | Visit::Leave(id)) = visit;
                let node = tree.node(id);
                let mut size = 1;
                if node.is_collection() {
                    if let Visit::Enter(_) = visit {
                        if let Some(name) = tree.anchor(id) {
                            names.insert(name, (id, 1));
                        }
                        open.push(1);
                        continue;
                    }
                    size = open.pop().unwrap_or(0);
                } else if node.kind == Kind::Alias {
                    match names.get(tree.alias(id)) {
                        Some((target, target_size)) => {
                            found.targets.insert(id, *target);
                            size = *target_size;
                        }
                        None => found.unknown.push(id),
                    }
                }
                if let Some(name) = tree.anchor(id) {
                    // the same name inside a map or a list counts from there on
                    let is_taken = node.is_collection() && names.get(name).is_some_and(|(last, _)| *last != id);
                    if !is_taken {
                        names.insert(name, (id, size));
                    }
                }
                if let Some(around) = open.last_mut() {
                    *around = size.saturating_add(*around);
                }
            }
            found.expanded = found.expanded.max(open.first().copied().unwrap_or(0));
        }
        found
    }
}

impl<'text> Tree<'text> {
    /// The name of the anchor of a node, without the `&`.
    pub fn anchor(&self, id: NodeId) -> Option<&'text str> {
        self.node(id).anchor.map(|span| {
            self.raw(Span {
                start: span.start + 1,
                ..span
            })
        })
    }

    /// The name of an alias without the `*`, empty for other nodes.
    pub fn alias(&self, id: NodeId) -> &'text str {
        let node = self.node(id);
        if node.kind == Kind::Alias {
            self.raw(Span {
                start: node.span.start + 1,
                ..node.span
            })
        } else {
            ""
        }
    }

    /// The problems of all aliases without an anchor. They are not in [`problems`](Tree::problems), because a part of a
    /// text may have an alias whose anchor is in another part.
    pub fn unknown_aliases(&self) -> Vec<Problem> {
        let problem = |id: &NodeId| {
            let hint = "check the name, or put the text in quotes if the * belongs to it";
            Problem::new("unknown-alias", "this alias has no anchor before it", hint)
                .at(self.place(self.node(*id).span.start))
        };
        self.anchors().unknown().iter().map(problem).collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::{Kind, NodeId, Tree, parse};

    fn aliases(tree: &Tree) -> Vec<NodeId> {
        let roots = tree.documents().iter().filter_map(|document| document.root);
        roots
            .flat_map(|root| tree.below(root))
            .filter(|id| tree.node(*id).kind == Kind::Alias)
            .collect()
    }

    #[test]
    fn an_alias_leads_to_the_last_anchor_before_it() {
        let tree = parse("a: &x 1\nb: *x\nc: &x 2\nd: *x\ne: *y\nf: &y 3\n---\n*x\n")
            .valid()
            .unwrap();
        let value = |alias: &NodeId| {
            tree.anchors()
                .target(*alias)
                .map(|target| tree.value(target).into_owned())
        };
        let found: Vec<_> = aliases(&tree).iter().map(value).collect();
        assert_eq!(found, [Some("1".into()), Some("2".into()), None, None]);
        let places: Vec<_> = tree
            .unknown_aliases()
            .iter()
            .map(|problem| problem.place.unwrap().line)
            .collect();
        assert_eq!(places, [5, 8]);
    }

    #[test]
    fn an_anchor_inside_another_one_counts_after_it() {
        let tree = parse("a: &x\n  b: &x 1\nc: *x\n").valid().unwrap();
        let target = tree.anchors().target(aliases(&tree)[0]).unwrap();
        assert_eq!(tree.value(target), "1");
    }

    #[test]
    fn exploding_aliases_are_counted_and_not_written_out() {
        assert_eq!(parse("a: &x [1, 2]\nb: *x\n").anchors().expanded(), 9);
        let mut text = String::from("a0: &a0 [1, 1]\n");
        for level in 1..200 {
            text.push_str(&format!("a{level}: &a{level} [*a{0}, *a{0}]\n", level - 1));
        }
        assert_eq!(parse(&text).anchors().expanded(), u64::MAX);
    }

    #[test]
    fn an_anchor_may_contain_itself() {
        let tree = parse("&a [*a]").valid().unwrap();
        assert_eq!(tree.anchors().target(aliases(&tree)[0]), tree.documents()[0].root);
    }
}
