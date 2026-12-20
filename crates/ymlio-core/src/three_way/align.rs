//! Which items of two lists belong together, and which keys of two maps.

use super::side::Source;
use super::steps::Pairs;
use crate::sequence::{common, longest_increasing};
use crate::text::excerpt;
use crate::tree::{Kind, NodeId};
use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;
use std::ops::Range;

/// What people call an item, such as its `name`. Two items of one list should not have the same.
pub(super) type Name = Vec<String>;

/// What makes an item the same one: its name, or everything in it.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum Identity {
    Name(Name),
    Meaning(usize),
}

impl fmt::Display for Identity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Identity::Name(name) => {
                let name = name.last().map(String::as_str).unwrap_or_default();
                write!(formatter, "the item {}", excerpt(name))
            }
            Identity::Meaning(_) => formatter.write_str("an item of a list"),
        }
    }
}

/// An item is compared with so many others at most.
const MOST_TRIES: usize = 50;

impl Source<'_> {
    pub(super) fn identity(&self, item: NodeId) -> Identity {
        match self.name(item) {
            Some(name) => Identity::Name(name),
            None => Identity::Meaning(self.meaning(item)),
        }
    }

    /// The name of an item, `None` if it has none.
    pub(super) fn name(&self, item: NodeId) -> Option<Name> {
        let text = |map: NodeId, key: &str| self.text_of(map, key).unwrap_or_default();
        if let Some(metadata) = self.child(item, "metadata")
            && let Some(name) = self.text_of(metadata, "name")
        {
            return Some(vec![
                text(item, "apiVersion"),
                text(item, "kind"),
                text(metadata, "namespace"),
                name,
            ]);
        }
        ["name", "id", "key"]
            .into_iter()
            .find_map(|key| Some(vec![key.to_string(), self.text_of(item, key)?]))
    }

    fn child(&self, map: NodeId, wanted: &str) -> Option<NodeId> {
        let is_wanted = |key: NodeId| self.tree.node(key).kind == Kind::Scalar && self.tree.value(key) == wanted;
        let mut entries = self.tree.entries(map);
        entries.find(|(key, _)| is_wanted(*key)).map(|(_, value)| value)
    }

    fn text_of(&self, map: NodeId, key: &str) -> Option<String> {
        let value = self.child(map, key)?;
        let text = self.tree.value(value);
        (self.tree.node(value).kind == Kind::Scalar && !text.is_empty()).then(|| text.into_owned())
    }

    /// True for two items without other names that have at least half of their values in common.
    fn is_alike(&self, item: NodeId, other: &Source, new: NodeId) -> bool {
        if self.tree.node(item).kind != other.tree.node(new).kind || self.name(item) != other.name(new) {
            return false;
        }
        let (old, new) = (self.parts(item), other.parts(new));
        let (mut first, mut second) = (old.iter().peekable(), new.iter().peekable());
        let mut same = 0;
        while let (Some(one), Some(two)) = (first.peek(), second.peek()) {
            let order = one.cmp(two);
            same += usize::from(order.is_eq());
            if order.is_le() {
                first.next();
            }
            if order.is_ge() {
                second.next();
            }
        }
        same > 0 && same * 2 >= old.len().max(new.len())
    }
}

/// The places of everything that is in a list exactly once.
fn once<Item: Eq + Hash>(items: impl Iterator<Item = Option<Item>>) -> HashMap<Item, usize> {
    let mut places: HashMap<Item, Option<usize>> = HashMap::new();
    for (place, item) in items.enumerate() {
        if let Some(item) = item {
            places
                .entry(item)
                .and_modify(|found| *found = None)
                .or_insert(Some(place));
        }
    }
    places
        .into_iter()
        .filter_map(|(item, place)| Some((item, place?)))
        .collect()
}

/// Pairs of everything that both lists have exactly once, in the order of the first one.
pub(super) fn pair_once<Item: Eq + Hash>(
    old: impl Iterator<Item = Option<Item>>,
    new: impl Iterator<Item = Option<Item>>,
) -> Pairs {
    let new = once(new);
    let old = once(old).into_iter();
    let mut pairs: Pairs = old
        .filter_map(|(item, place)| Some((place, *new.get(&item)?)))
        .collect();
    pairs.sort_unstable();
    pairs
}

/// The pairs that are in the same order in both, as many as possible.
pub(super) fn in_order(pairs: &[(usize, usize)]) -> Pairs {
    let places: Vec<_> = pairs.iter().map(|(_, new)| *new).collect();
    let is_kept = longest_increasing(&places);
    pairs
        .iter()
        .zip(is_kept)
        .filter_map(|(pair, is_kept)| is_kept.then_some(*pair))
        .collect()
}

/// The gaps between pairs.
pub(super) fn gaps(pairs: &[(usize, usize)], old: usize, new: usize) -> Vec<(Range<usize>, Range<usize>)> {
    let mut start = (0, 0);
    let mut gaps = Vec::with_capacity(pairs.len() + 1);
    for (one, two) in pairs.iter().copied().chain([(old, new)]) {
        gaps.push((start.0..one, start.1..two));
        start = (one + 1, two + 1);
    }
    gaps
}

/// Adds pairs that were found in the gaps of others.
pub(super) fn fill(
    pairs: &mut Pairs,
    (old, new): (usize, usize),
    mut find: impl FnMut(Range<usize>, Range<usize>) -> Pairs,
) {
    let found = gaps(pairs, old, new)
        .into_iter()
        .filter(|(one, two)| !one.is_empty() && !two.is_empty());
    let more: Pairs = found.flat_map(|(one, two)| find(one, two)).collect();
    pairs.extend(more);
    pairs.sort_unstable();
}

/// Finds the items that belong together: first by their names, then by what they are, then by what they have in common.
/// An item that moved has no partner.
pub(super) fn pair_items(old: &Source, old_items: &[NodeId], new: &Source, new_items: &[NodeId]) -> Pairs {
    let names = |source: &Source, items: &[NodeId]| items.iter().map(|item| source.name(*item)).collect::<Vec<_>>();
    let (old_names, new_names) = (names(old, old_items), names(new, new_items));
    let lengths = (old_items.len(), new_items.len());
    let mut pairs = in_order(&pair_once(old_names.iter().cloned(), new_names.iter().cloned()));
    let meanings = |source: &Source, items: Option<&[NodeId]>| -> Vec<usize> {
        let items = items.unwrap_or_default().iter();
        items.map(|item| source.meaning(*item)).collect()
    };
    fill(&mut pairs, lengths, |one, two| {
        let same = common(
            &meanings(old, old_items.get(one.clone())),
            &meanings(new, new_items.get(two.clone())),
        );
        same.into_iter()
            .map(|(first, second)| (first + one.start, second + two.start))
            .collect()
    });
    fill(&mut pairs, lengths, |one, mut two| {
        let mut found = Pairs::new();
        for place in one {
            let Some(item) = old_items.get(place) else { continue };
            let mut others = two.clone().take(MOST_TRIES);
            let is_partner = |other: &usize| {
                new_items
                    .get(*other)
                    .is_some_and(|other| old.is_alike(*item, new, *other))
            };
            if let Some(partner) = others.find(is_partner) {
                found.push((place, partner));
                two.start = partner + 1;
            }
        }
        found
    });
    pairs
}

/// Finds the documents that belong together. Those without a name are paired by their number too.
pub(super) fn pair_documents(old: &Source, new: &Source) -> Pairs {
    let (old_roots, new_roots) = (old.roots(), new.roots());
    let lengths = (old_roots.len(), new_roots.len());
    if lengths == (1, 1) {
        return vec![(0, 0)];
    }
    let mut pairs = pair_items(old, &old_roots, new, &new_roots);
    fill(&mut pairs, lengths, |one, two| {
        let name = |source: &Source, roots: &[NodeId], place: usize| roots.get(place).map(|root| source.name(*root));
        let is_pair = |(one, two): &(usize, usize)| name(old, &old_roots, *one) == name(new, &new_roots, *two);
        if one.len() == two.len() {
            one.zip(two).filter(is_pair).collect()
        } else {
            Pairs::new()
        }
    });
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;
    use crate::three_way::side::Meanings;

    fn pairs(old: &str, new: &str) -> Pairs {
        let (old, new) = (parse(old).valid().unwrap(), parse(new).valid().unwrap());
        let mut meanings = Meanings::default();
        let (old, new) = (Source::new(&old, &mut meanings), Source::new(&new, &mut meanings));
        let items = |source: &Source| source.tree.children(source.roots()[0]).collect::<Vec<_>>();
        pair_items(&old, &items(&old), &new, &items(&new))
    }

    #[test]
    fn items_are_paired_by_name_then_by_content() {
        for (old, new, expected) in [
            ("[a, b, c]", "[a, X, c]", vec![(0, 0), (2, 2)]),
            ("[a, b]", "[b, a]", vec![(1, 0)]),
            (
                "[{name: a, v: 1}, {name: b, v: 1}]",
                "[{name: n}, {name: a, v: 9}, {name: b}]",
                vec![(0, 1), (1, 2)],
            ),
            ("[{name: a, v: 1, w: 2}]", "[{name: b, v: 1, w: 2}]", vec![]),
            ("[{name: a, v: 1, w: 2}]", "[{v: 1, w: 2}]", vec![]),
            (
                "[{name: a, v: 1}, {name: a, v: 2}]",
                "[{name: a, v: 2}, {name: a, v: 3}]",
                vec![(1, 0)],
            ),
            ("[{uses: x, with: 1}]", "[{run: y}, {uses: z, with: 1}]", vec![(0, 1)]),
            ("[{uses: x}]", "[{uses: y}]", vec![]),
            ("[[1, 2]]", "[[1, 3]]", vec![(0, 0)]),
            ("[{a: {b: 1, c: 2}}]", "[{a: {b: 1, c: 3}}]", vec![(0, 0)]),
            ("[{a: {b: 1}}]", "[{c: {b: 2}}]", vec![]),
            ("- |\n  x\n  y\n", "- z\n- |\n  x\n  z\n", vec![(0, 1)]),
            (
                "[{kind: A, metadata: {name: x}}, {kind: B, metadata: {name: x}}]",
                "[{kind: B, metadata: {name: x}, spec: 1}]",
                vec![(1, 0)],
            ),
        ] {
            assert_eq!(pairs(old, new), expected, "{old} {new}");
        }
    }
}
