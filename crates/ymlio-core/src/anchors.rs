//! Resolves aliases and works out how large a text gets if they are expanded.

use crate::parser::MOST_REMARKS;
use crate::path::Path;
use crate::problem::{Problem, Result};
use crate::text::{Span, shown_alias};
use crate::tree::{Kind, NodeId, Tree, Visit};
use std::collections::HashMap;

/// The size of a value with all aliases expanded.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Size {
    /// Maps, lists and scalars, including keys.
    pub nodes: u64,
    /// Text length, without the extra indentation of nested values.
    pub bytes: u64,
}

impl Size {
    /// A value that contains itself.
    pub const ENDLESS: Size = Size {
        nodes: u64::MAX,
        bytes: u64::MAX,
    };
}

/// The aliases of a text and the anchors they refer to.
#[derive(Clone, Debug, Default)]
pub struct Anchors {
    targets: HashMap<NodeId, NodeId>,
    unknown: Vec<NodeId>,
    /// Only nodes with an anchor.
    sizes: HashMap<NodeId, Size>,
    largest: Size,
}

impl Anchors {
    /// The node an alias refers to, `None` if no such anchor comes before it.
    pub fn target(&self, alias: NodeId) -> Option<NodeId> {
        self.targets.get(&alias).copied()
    }

    /// Aliases without an anchor before them.
    pub fn unknown(&self) -> &[NodeId] {
        &self.unknown
    }

    /// The size of the largest document with all aliases expanded.
    pub fn largest(&self) -> Size {
        self.largest
    }

    pub(crate) fn size(&self, anchor: NodeId) -> Size {
        self.sizes.get(&anchor).copied().unwrap_or(Size::ENDLESS)
    }

    pub(crate) fn are_unused(&self) -> bool {
        self.targets.is_empty()
    }

    pub(crate) fn find(tree: &Tree) -> Anchors {
        let mut found = Anchors::default();
        for root in tree.roots() {
            let mut names = HashMap::new();
            let mut sum = Sum::default();
            for visit in tree.walk(root) {
                if let Visit::Enter(id) = visit {
                    if let Some(target) = names.get(tree.alias(id)).copied() {
                        found.targets.insert(id, target);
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

#[derive(Clone, Copy, Debug, Default)]
struct Open {
    size: Size,
    /// The length in the source, aliases not expanded.
    written: u64,
}

#[derive(Debug, Default)]
struct Sum {
    open: Vec<Open>,
    total: Open,
}

impl Sum {
    /// Returns a node with its size once it is complete.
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

/// Remarks about a text that no other program reads.
const REFUSED_ELSEWHERE: [&str; 2] = ["letter-in-tag", "long-key"];

/// What other programs refused already before a change, and how often it was there.
#[derive(Clone, Debug, Default)]
pub(crate) struct Unreadable<'t> {
    aliases: HashMap<&'t str, usize>,
    remarks: HashMap<&'static str, usize>,
    merge_keys: usize,
    /// How often each value stands behind a merge key that has no map.
    without_map: HashMap<&'t str, usize>,
    texts: Vec<&'t Tree<'t>>,
}

/// A `<<` with its value.
pub(crate) struct MergeKey {
    pub(crate) key: NodeId,
    pub(crate) value: NodeId,
    /// Also true for a list of maps, and for an alias without an anchor, which is another problem.
    pub(crate) has_map: bool,
}

impl<'t> Unreadable<'t> {
    pub(crate) fn of(texts: &[&'t Tree<'t>]) -> Unreadable<'t> {
        let mut found = Unreadable {
            texts: texts.to_vec(),
            ..Unreadable::default()
        };
        for tree in texts {
            for alias in tree.anchors().unknown() {
                *found.aliases.entry(tree.alias(*alias)).or_default() += 1;
            }
            for remark in tree.remarks() {
                *found.remarks.entry(remark.code).or_default() += 1;
            }
            for one in tree.merge_keys() {
                found.merge_keys += 1;
                if !one.has_map {
                    *found.without_map.entry(tree.written(one.value)).or_default() += 1;
                }
            }
        }
        found
    }

    /// True if a merge key at this place had its map.
    fn had_map(&self, (document, path): &(usize, Path)) -> bool {
        let has_map = |tree: &&Tree| tree.find(*document, path).is_ok_and(|found| tree.has_map(found.value));
        self.texts.iter().any(has_map)
    }
}

impl<'text> Tree<'text> {
    pub(crate) fn anchor_names(&self) -> impl Iterator<Item = &'text str> + '_ {
        let nodes = self.roots().flat_map(|root| self.below(root));
        nodes.filter_map(|id| self.anchor(id))
    }

    /// The anchor name of a node, without the `&`.
    pub fn anchor(&self, id: NodeId) -> Option<&'text str> {
        self.node(id).anchor.map(|span| {
            self.raw(Span {
                start: span.start + 1,
                ..span
            })
        })
    }

    /// True if this new value needs the anchor of the node that it replaces. With that anchor it would contain itself.
    pub(crate) fn wants_anchor_of(&self, tree: &Tree, old: NodeId) -> bool {
        let unknown = self.anchors().unknown().iter();
        tree.anchor(old)
            .is_some_and(|name| unknown.clone().any(|alias| self.alias(*alias) == name))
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

    /// A problem for each alias without an anchor. Not part of [`Tree::problems`], a part may refer to another part.
    pub fn unknown_aliases(&self) -> Vec<Problem> {
        let on_line = |anchor: NodeId| format!("on line {}", self.place(self.node(anchor).outer_start).line);
        self.explain_unknown(self.anchors().unknown(), on_line)
    }

    /// Refuses this text if a program can read the one before, but not this one.
    pub fn check_after(&self, before: &Tree) -> Result<()> {
        if before.check().is_err() {
            return Ok(());
        }
        self.check()?;
        let before = Unreadable::of(&[before]);
        let problem = self.new_unreadable(&before).or_else(|| self.lost_map(&before));
        problem.map_or(Ok(()), Err)
    }

    /// The first new thing that other programs refuse.
    pub(crate) fn new_unreadable(&self, before: &Unreadable) -> Option<Problem> {
        let known = |code: &str| before.remarks.get(code).copied().unwrap_or(0);
        let new_remark = REFUSED_ELSEWHERE.iter().find_map(|code| {
            // a full list says nothing about what is new
            let is_full = before.remarks.values().sum::<usize>() >= MOST_REMARKS;
            let mut remarks = self.remarks().iter().filter(|remark| remark.code == *code);
            remarks.nth(known(code)).filter(|_| !is_full).cloned()
        });
        self.new_unknown_alias(before).or(new_remark)
    }

    /// The first merge key that has no map any more. A later step of a call can give it one again.
    pub(crate) fn lost_map(&self, before: &Unreadable) -> Option<Problem> {
        let all = self.merge_keys();
        let mut known = before.without_map.clone();
        let is_more = |one: &&MergeKey| match known.get_mut(self.written(one.value)) {
            Some(count) if *count > 0 => {
                *count -= 1;
                false
            }
            _ => true,
        };
        let more: Vec<_> = all.iter().filter(|one| !one.has_map).filter(is_more).collect();
        // each of these can stand for one that had no map before
        let gone = known.values().sum::<usize>();
        // a new one never had a map that it could lose
        let new = all.len().saturating_sub(before.merge_keys);
        let had_map = |one: &&&MergeKey| before.had_map(&self.locate_value(one.value));
        let lost = || more.iter().find(had_map).filter(|_| more.len() > gone);
        let one = more.get(gone + new).or_else(lost)?;
        let message = "the merge key << needs a map, and it would have none any more";
        let hint = "change or delete the merge key first";
        Some(Problem::new("merge-without-map", message, hint).at(self.place_of(one.key)))
    }

    /// Those of one map stand together.
    pub(crate) fn merge_keys(&self) -> Vec<MergeKey> {
        if !self.text().contains("<<") {
            return Vec::new();
        }
        let maps = self.roots().flat_map(|root| self.below(root));
        let entries = maps.flat_map(|map| self.entries(map));
        let merge_key = |(key, value)| MergeKey {
            key,
            value,
            has_map: self.has_map(value),
        };
        entries
            .filter(|(key, _)| self.is_merge_key(*key))
            .map(merge_key)
            .collect()
    }

    fn has_map(&self, value: NodeId) -> bool {
        let is_map = |id: NodeId| {
            let id = self.resolve(id);
            id.map_or(true, |id| self.node(id).kind == Kind::Map || self.has_own_tag(id))
        };
        match self.resolve(value) {
            Ok(list) if self.node(list).kind == Kind::List && !self.has_own_tag(list) => {
                self.children(list).all(is_map)
            }
            _ => is_map(value),
        }
    }

    fn written(&self, value: NodeId) -> &'text str {
        self.raw(self.node(value).span)
    }

    fn new_unknown_alias(&self, before: &Unreadable) -> Option<Problem> {
        let mut seen: HashMap<&str, usize> = HashMap::new();
        let new = self.anchors().unknown().iter().find(|alias| {
            let name = self.alias(**alias);
            let count = seen.entry(name).or_default();
            *count += 1;
            *count > before.aliases.get(name).copied().unwrap_or(0)
        })?;
        self.explain_unknown(&[*new], |_| "further down".into()).pop()
    }

    fn explain_unknown(&self, unknown: &[NodeId], where_it_is: impl Fn(NodeId) -> String) -> Vec<Problem> {
        let mut later = HashMap::new();
        for root in self.roots() {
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
            let name = shown_alias(self.raw(alias.span));
            let (message, hint) = match later.get(self.alias(*id)) {
                Some(anchor) if self.node(*anchor).document == alias.document => (
                    format!(
                        "the alias {name} has no anchor before it, the anchor comes only {}",
                        where_it_is(*anchor)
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
}

#[cfg(test)]
mod tests {
    use super::Size;
    use crate::{Kind, NodeId, Tree, parse};

    fn aliases(tree: &Tree) -> Vec<NodeId> {
        let roots = tree.roots();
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
    fn many_merge_keys_are_checked_quickly() {
        let text = |base: &str| {
            let services = (0..30_000).map(|number| format!("  s{number}: {{<<: *base, image: a}}\n"));
            format!("base: &base {base}\nservices:\n{}", services.collect::<String>())
        };
        let (good, wrong) = (text("{a: 1}"), text("1"));
        let start = std::time::Instant::now();
        for (before, after, expected) in [
            (
                &good,
                good.replace("s7: {<<: *base, image: a}", "s7: {<<: *base, image: b}"),
                None,
            ),
            (&good, wrong.clone(), Some("merge-without-map")),
            (&wrong, wrong.replace("services:", "new: {<<: 1}\nservices:"), None),
        ] {
            let found = parse(&after).check_after(&parse(before)).err();
            assert_eq!(found.map(|problem| problem.code), expected);
        }
        let seconds = start.elapsed().as_secs_f32();
        assert!(seconds < 15.0, "{seconds} seconds");
    }

    #[test]
    fn a_text_that_can_be_read_stays_one() {
        for (before, after, expected) in [
            ("", "a: 1\n", None),
            ("", "a: [1\n", Some("unclosed-bracket")),
            ("", "a: *x\n", Some("unknown-alias")),
            ("a: *x\n", "b: 1\na: *x\n", None),
            ("a: *x\n", "a: [*x, *x]\n", Some("unknown-alias")),
            ("a: [1\n", "a: [2\n", None),
            ("a: [1\n", "a: *x\n", None),
            (
                "a: &a {}\nb: {<<: *a}\n",
                "a: &a 1\nb: {<<: *a}\n",
                Some("merge-without-map"),
            ),
            (
                "a: &a {}\nb: {<<: [*a]}\n",
                "a: &a 1\nb: {<<: [*a]}\n",
                Some("merge-without-map"),
            ),
            ("a: &a 1\nb: {<<: *a}\n", "a: &a 2\nb: {<<: *a}\n", None),
            ("a: &a {}\nb: {<<: *a}\n", "a: &a {c: 1}\nb: {<<: *a}\n", None),
            ("a: &a {}\nb: {'<<': *a}\n", "a: &a 1\nb: {'<<': *a}\n", None),
            // only the program behind such a tag knows what it becomes
            ("a: &a {}\nb: {<<: *a}\n", "a: &a !include a.yml\nb: {<<: *a}\n", None),
            ("b: {<<: {}}\n", "b: {<<: [!include a.yml, !ref [x]]}\n", None),
            ("b: {<<: {}}\n", "b: {<<: !!str x}\n", Some("merge-without-map")),
            ("b: {<<: {}}\n", "b: {<<: ! x}\n", Some("merge-without-map")),
            // a new key with a map does not stand for one that loses its map
            (
                "a: &a {x: 1}\nb: {<<: *a}\n",
                "a: &a [1, {<<: {x: 1}}]\nb: {<<: *a}\n",
                Some("merge-without-map"),
            ),
            ("- {<<: {}}\n- {<<: 1}\n", "- {<<: 1}\n", None),
            // it had none before either
            ("b: {<<: 1}\n", "b: {<<: 2}\n", None),
            ("- {<<: {}}\n- {<<: 1}\n", "- {<<: 2}\n", None),
            ("b: {<<: {}, <<: 1}\n", "b: {<<: {}, <<: 1}\nc: {<<: 2}\n", None),
            // a new key loses no map
            ("a: 1\n", "a: 1\nb: {<<: x}\n", None),
            ("b: {<<: {}}\n", "b: {<<: {}}\nc: {<<: }\n", None),
            ("b: {<<: {}}\n", "b: {<<: }\n", Some("merge-without-map")),
        ] {
            let found = parse(after).check_after(&parse(before)).err();
            assert_eq!(found.map(|problem| problem.code), expected, "{before:?} to {after:?}");
        }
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
    }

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
        let tree = parse("a: &a\n  b: &b [*a]\n  c: *b\nd: *b\n").valid().unwrap();
        for alias in aliases(&tree) {
            let target = tree.anchors().target(alias).unwrap();
            assert_eq!(tree.anchors().size(target), Size::ENDLESS);
        }
        assert_eq!(tree.anchors().largest(), Size::ENDLESS);
        let again = parse("a: &e 1\nb: {c: &e 2, d: *e}\n").valid().unwrap();
        assert_ne!(again.anchors().largest(), Size::ENDLESS);
    }
}
