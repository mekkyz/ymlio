//! Which alias leads to which anchor, and how large a text is if every alias is written out.

use crate::problem::Problem;
use crate::text::{Span, excerpt};
use crate::tree::{Kind, NodeId, Tree, Visit};
use std::collections::HashMap;

/// How large a value is if every alias in it is written out.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Size {
    /// The number of maps, lists and single values, keys too.
    pub nodes: u64,
    /// The length of the text, without the spaces that a deeper indentation needs.
    pub bytes: u64,
}

impl Size {
    /// The size of a value that contains itself.
    pub const ENDLESS: Size = Size {
        nodes: u64::MAX,
        bytes: u64::MAX,
    };

    /// True if the value contains itself, or is larger than anybody can count.
    pub fn is_endless(self) -> bool {
        self.nodes == u64::MAX || self.bytes == u64::MAX
    }
}

/// The aliases of a text with their targets.
#[derive(Clone, Debug, Default)]
pub struct Anchors {
    targets: HashMap<NodeId, NodeId>,
    unknown: Vec<NodeId>,
    endless: Vec<NodeId>,
    /// The sizes of all nodes with an anchor.
    sizes: HashMap<NodeId, Size>,
    largest: Size,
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

    /// All aliases inside the value of their own anchor. They can never be written out.
    pub fn endless(&self) -> &[NodeId] {
        &self.endless
    }

    /// The number of nodes in the largest document if every alias were written out. Texts that explode are found here
    /// at once, without writing anything out.
    pub fn expanded(&self) -> u64 {
        self.largest.nodes
    }

    /// The size of the largest document if every alias were written out.
    pub fn largest(&self) -> Size {
        self.largest
    }

    /// The size of a node with an anchor if every alias in it were written out.
    pub(crate) fn size(&self, anchor: NodeId) -> Size {
        self.sizes.get(&anchor).copied().unwrap_or(Size::ENDLESS)
    }

    /// True if the text has no alias that leads somewhere.
    pub(crate) fn are_unused(&self) -> bool {
        self.targets.is_empty()
    }

    pub(crate) fn find(tree: &Tree) -> Anchors {
        let mut found = Anchors::default();
        for root in tree.documents().iter().filter_map(|document| document.root) {
            let mut names = HashMap::new();
            let mut sum = Sum::default();
            for visit in tree.walk(root) {
                if let Visit::Enter(id) = visit {
                    if let Some(target) = names.get(tree.alias(id)).copied() {
                        found.targets.insert(id, target);
                        if !found.sizes.contains_key(&target) {
                            found.endless.push(id);
                        }
                    } else if tree.node(id).kind == Kind::Alias {
                        found.unknown.push(id);
                    }
                    if let Some(name) = tree.anchor(id) {
                        names.insert(name, id);
                    }
                }
                if let Some((id, size)) = sum.add(tree, visit, &found)
                    && tree.node(id).anchor.is_some()
                {
                    found.sizes.insert(id, size);
                }
            }
            let Size { nodes, bytes } = sum.total.size;
            found.largest.nodes = found.largest.nodes.max(nodes);
            found.largest.bytes = found.largest.bytes.max(bytes);
        }
        found
    }

    /// The size of what an alias stands for.
    fn size_of_alias(&self, tree: &Tree, alias: NodeId) -> Size {
        match self.target(alias) {
            Some(target) => self.size(target),
            None => Size {
                nodes: 1,
                bytes: tree.node(alias).span.len() as u64,
            },
        }
    }
}

/// The size of the entries of one open map or list.
#[derive(Clone, Copy, Debug, Default)]
struct Open {
    size: Size,
    /// The length of the entries as they are written now.
    written: u64,
}

/// Adds the sizes of nodes together during a walk.
#[derive(Debug, Default)]
struct Sum {
    open: Vec<Open>,
    total: Open,
}

impl Sum {
    /// Returns each node with its size as soon as it is complete.
    fn add(&mut self, tree: &Tree, visit: Visit, anchors: &Anchors) -> Option<(NodeId, Size)> {
        let (Visit::Enter(id) | Visit::Leave(id)) = visit;
        let node = tree.node(id);
        let written = node.outer().len() as u64;
        let size = match visit {
            Visit::Enter(_) if node.is_collection() => {
                self.open.push(Open::default());
                return None;
            }
            Visit::Enter(_) if node.kind == Kind::Alias => anchors.size_of_alias(tree, id),
            Visit::Enter(_) => Size {
                nodes: 1,
                bytes: written,
            },
            Visit::Leave(_) => {
                let inside = self.open.pop().unwrap_or_default();
                Size {
                    nodes: inside.size.nodes.saturating_add(1),
                    bytes: inside.size.bytes.saturating_add(written.saturating_sub(inside.written)),
                }
            }
        };
        let around = self.open.last_mut().unwrap_or(&mut self.total);
        around.size.nodes = around.size.nodes.saturating_add(size.nodes);
        around.size.bytes = around.size.bytes.saturating_add(size.bytes);
        around.written = around.written.saturating_add(written);
        Some((id, size))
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

    /// The size of a value if every alias in it, or the alias itself, were written out. Nothing is written out for it.
    pub fn written_out(&self, id: NodeId) -> Size {
        let mut sum = Sum::default();
        for visit in self.walk(id) {
            sum.add(self, visit, self.anchors());
        }
        sum.total.size
    }

    /// The problems of all aliases without an anchor. They are not in [`problems`](Tree::problems), because a part of a
    /// text may have an alias whose anchor is in another part.
    pub fn unknown_aliases(&self) -> Vec<Problem> {
        let unknown = self.anchors().unknown();
        let mut later = HashMap::new();
        for root in self.documents().iter().filter_map(|document| document.root) {
            if unknown.is_empty() {
                break;
            }
            for id in self.below(root) {
                if let Some(name) = self.anchor(id) {
                    later.entry(name).or_insert(id);
                }
            }
        }
        let problem = |id: &NodeId| {
            let alias = self.node(*id);
            let name = excerpt(self.raw(alias.span));
            let (message, hint) = match later.get(self.alias(*id)) {
                Some(anchor) if self.node(*anchor).document == alias.document => (
                    format!(
                        "the alias {name} has no anchor before it, the anchor comes only on line {}",
                        { self.place(self.node(*anchor).outer_start).line }
                    ),
                    "put the value with the anchor before its first alias",
                ),
                Some(_) => (
                    format!("the alias {name} has no anchor before it in this document"),
                    "repeat the anchor, because each document has its own",
                ),
                None => (
                    format!("the alias {name} has no anchor before it"),
                    "check the name, or put the text in quotes if the * belongs to it",
                ),
            };
            Problem::new("unknown-alias", message, hint).at(self.place(alias.span.start))
        };
        unknown.iter().map(problem).collect()
    }

    /// The problems of all aliases inside the value of their own anchor. They are not in [`problems`](Tree::problems),
    /// because YAML allows them, but many programs do not read them.
    pub fn endless_aliases(&self) -> Vec<Problem> {
        let problem = |id: &NodeId| {
            let target = self.anchors().target(*id).unwrap_or(*id);
            let message = format!(
                "the alias {} is inside the value of its own anchor on line {}, so the value never ends",
                excerpt(self.raw(self.node(*id).span)),
                self.place(self.node(target).outer_start).line
            );
            let hint = "write the value out, or put the anchor on a smaller part";
            Problem::new("endless-alias", message, hint).at(self.place(self.node(*id).span.start))
        };
        self.anchors().endless().iter().map(problem).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Size;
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
    }

    #[test]
    fn an_alias_without_an_anchor_says_where_the_anchor_is() {
        let tree = parse("a: *x\nb: &x 1\nc: *z\n---\n- *x\n").valid().unwrap();
        let problems: Vec<_> = tree.unknown_aliases().iter().map(ToString::to_string).collect();
        assert_eq!(
            problems,
            [
                "line 1, column 4: the alias \"*x\" has no anchor before it, the anchor comes only on line 2",
                "line 3, column 4: the alias \"*z\" has no anchor before it",
                "line 5, column 3: the alias \"*x\" has no anchor before it in this document",
            ]
        );
        assert!(tree.endless_aliases().is_empty());
    }

    /// The size has to be the one of the text that somebody would write by hand.
    #[test]
    fn the_size_of_written_out_aliases_is_exact() {
        for (short, long) in [
            ("a: &x [1, 2]\nb: *x\n", "a: &x [1, 2]\nb: &x [1, 2]\n"),
            (
                "a: &x {b: &y one, c: *y}\nd: [*x, *y]\n",
                "a: &x {b: &y one, c: &y one}\nd: [&x {b: &y one, c: &y one}, &y one]\n",
            ),
            (
                "a: &long_name 1\nb: *long_name\n&k key: *long_name\n*k : 2\n",
                "a: &long_name 1\nb: &long_name 1\n&k key: &long_name 1\n&k key : 2\n",
            ),
            ("a: 1\n", "a: 1\n"),
        ] {
            let (short, long) = (parse(short).valid().unwrap(), parse(long).valid().unwrap());
            let root = long.documents()[0].root.unwrap();
            let expected = Size {
                nodes: long.below(root).count() as u64,
                bytes: long.node(root).span.len() as u64,
            };
            assert_eq!(short.anchors().largest(), expected);
            assert_eq!(short.anchors().expanded(), expected.nodes);
            let values = |tree: &Tree| {
                let root = tree.documents()[0].root.unwrap();
                tree.entries(root)
                    .map(|(_, value)| tree.written_out(value))
                    .collect::<Vec<_>>()
            };
            assert_eq!(values(&short), values(&long));
        }
    }

    #[test]
    fn an_anchor_inside_another_one_counts_after_it() {
        let tree = parse("a: &x\n  b: &x 1\nc: *x\n").valid().unwrap();
        let target = tree.anchors().target(aliases(&tree)[0]).unwrap();
        assert_eq!(tree.value(target), "1");
    }

    #[test]
    fn exploding_aliases_are_counted_and_not_written_out() {
        let mut text = String::from("a0: &a0 [1, 1]\n");
        for level in 1..200 {
            text.push_str(&format!("a{level}: &a{level} [*a{0}, *a{0}]\n", level - 1));
        }
        assert_eq!(parse(&text).anchors().largest(), Size::ENDLESS);
        let large = format!("a: &a '{}'\nb: [{}]\n", "x".repeat(1000), "*a, ".repeat(1000));
        let size = parse(&large).anchors().largest();
        assert!(
            size.nodes < 1100 && size.bytes > 1_000_000,
            "a few nodes can be large too"
        );
    }

    #[test]
    fn a_value_that_contains_itself_never_ends() {
        let tree = parse("a: &a\n  b: &b [*a]\n  c: *b\nd: *b\ne: &e 1\nf: &e [*e]\n")
            .valid()
            .unwrap();
        let aliases = aliases(&tree);
        assert_eq!(tree.anchors().endless(), [aliases[0], aliases[3]]);
        assert!(aliases[..3].iter().all(|alias| tree.written_out(*alias).is_endless()));
        assert!(tree.anchors().largest().is_endless());
        let problems: Vec<_> = tree.endless_aliases().iter().map(ToString::to_string).collect();
        assert_eq!(
            problems[0],
            "line 2, column 10: the alias \"*a\" is inside the value of its own anchor on line 1, so the value never ends"
        );
        let again = parse("a: &e 1\nb: {c: &e 2, d: *e}\n").valid().unwrap();
        assert!(again.anchors().endless().is_empty() && !again.anchors().largest().is_endless());
    }
}
