//! Which items of two lists belong together, and which keys of two maps.

use super::side::{Key, Side, Source, Three};
use super::steps::Pairs;
use crate::sequence::{common, longest_increasing};
use crate::text::excerpt;
use crate::tree::{Kind, NodeId};
use std::collections::{HashMap, HashSet};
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
        self.name(item) == other.name(new) && self.has_half_of(item, other, new)
    }

    /// True for two values that can be the same one under different names: they have at least half of their values in
    /// common, and of the entries or items directly in them too.
    fn can_be(&self, item: NodeId, other: &Source, new: NodeId) -> bool {
        let inside = |source: &Source, id: NodeId| -> Vec<usize> {
            if source.tree.node(id).kind == Kind::Map {
                source.tree.entries(id).map(|(key, _)| source.meaning(key)).collect()
            } else {
                source.tree.children(id).map(|item| source.meaning(item)).collect()
            }
        };
        if !self.has_half_of(item, other, new) {
            return false;
        }
        let (old, new_inside) = (inside(self, item), inside(other, new));
        if let ([one], [two], Kind::List) = (
            self.tree.children(item).collect::<Vec<_>>().as_slice(),
            other.tree.children(new).collect::<Vec<_>>().as_slice(),
            self.tree.node(item).kind,
        ) {
            return self.can_be(*one, other, *two);
        }
        let known: HashSet<usize> = old.iter().copied().collect();
        let same = new_inside.iter().filter(|inside| known.contains(inside)).count();
        same * 2 >= old.len().max(new_inside.len())
    }

    /// True for two values that have at least half of what is in them in common.
    fn has_half_of(&self, item: NodeId, other: &Source, new: NodeId) -> bool {
        if self.tree.node(item).kind != other.tree.node(new).kind {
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
pub(super) fn pair_two(old: &Source, old_items: &[NodeId], new: &Source, new_items: &[NodeId]) -> Pairs {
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

/// The only item that is left on each side between two pairs.
fn only_ones(one: &Range<usize>, two: &Range<usize>) -> Option<(usize, usize)> {
    (one.len() == 1 && two.len() == 1).then_some((one.start, two.start))
}

/// Finds the items of both sides that belong to those of the base. An item with a new name is still the same one if
/// nothing else is left at its place and it has at least half of its values.
pub(super) fn pair_items(sources: Three<&Source>, items: Three<&[NodeId]>) -> (Pairs, Pairs) {
    let pairs = |side: Side| pair_two(sources.base, items.base, sources.of(side), items.of(side));
    complete(sources, items, (pairs(Side::Ours), pairs(Side::Theirs)))
}

/// Adds the pairs of items with a new name.
fn complete(
    sources: Three<&Source>,
    items: Three<&[NodeId]>,
    (mut ours, mut theirs): (Pairs, Pairs),
) -> (Pairs, Pairs) {
    for (pairs, side) in [(&mut ours, Side::Ours), (&mut theirs, Side::Theirs)] {
        let (source, new_items) = (sources.of(side), items.of(side));
        fill(pairs, (items.base.len(), new_items.len()), |one, two| {
            let found = only_ones(&one, &two).filter(|(one, two)| {
                let both = items.base.get(*one).zip(new_items.get(*two));
                both.is_some_and(|(old, new)| sources.base.can_be(*old, source, *new))
            });
            found.into_iter().collect()
        });
    }
    // both sides put an item with the same new name there
    let open = |pairs: &Pairs, length: usize| -> HashMap<usize, usize> {
        let gaps = gaps(pairs, items.base.len(), length);
        gaps.iter().filter_map(|(one, two)| only_ones(one, two)).collect()
    };
    let (our_open, their_open) = (open(&ours, items.ours.len()), open(&theirs, items.theirs.len()));
    for (old, one) in our_open {
        let Some(two) = their_open.get(&old) else { continue };
        let name = |source: &Source, items: &[NodeId], place: usize| source.name(*items.get(place)?);
        let names = Three::new(
            name(sources.base, items.base, old),
            name(sources.ours, items.ours, one),
            name(sources.theirs, items.theirs, *two),
        );
        if names.base.is_some() && names.ours.is_some() && names.ours == names.theirs {
            ours.push((old, one));
            theirs.push((old, *two));
        }
    }
    ours.sort_unstable();
    theirs.sort_unstable();
    // if one side leaves no doubt, the same new item on the other side is the same one
    let follow = |known: &Pairs, pairs: &mut Pairs, side: Side| {
        let (source, new_items) = (sources.of(side), items.of(side));
        let (other, other_items) = (sources.of(side.other()), items.of(side.other()));
        fill(pairs, (items.base.len(), new_items.len()), |one, two| {
            let found = only_ones(&one, &two).filter(|(one, two)| {
                let partner = known.binary_search_by_key(one, |(old, _)| *old).ok();
                let partner = partner.and_then(|found| other_items.get(known.get(found)?.1));
                let both = partner.zip(new_items.get(*two));
                both.is_some_and(|(partner, new)| {
                    let name = other.name(*partner);
                    let is_new = items.base.get(*one).is_some_and(|old| sources.base.name(*old) != name);
                    is_new && name.is_some() && name == source.name(*new) || other.can_be(*partner, source, *new)
                })
            });
            found.into_iter().collect()
        });
    };
    let before = ours.clone();
    follow(&theirs, &mut ours, Side::Ours);
    follow(&before, &mut theirs, Side::Theirs);
    (ours, theirs)
}

/// Finds the documents that belong together. Those without a name are paired by their number too.
pub(super) fn pair_documents(sources: Three<&Source>) -> (Pairs, Pairs) {
    let roots = sources.map(Source::roots);
    let pairs = |side: Side| {
        let (old, new) = (sources.base, sources.of(side));
        let (old_roots, new_roots) = (&roots.base, roots.as_ref().of(side));
        let lengths = (old_roots.len(), new_roots.len());
        if lengths == (1, 1) {
            return vec![(0, 0)];
        }
        let mut pairs = pair_two(old, old_roots, new, new_roots);
        fill(&mut pairs, lengths, |one, two| {
            let name =
                |source: &Source, roots: &[NodeId], place: usize| roots.get(place).map(|root| source.name(*root));
            let is_pair = |(one, two): &(usize, usize)| name(old, old_roots, *one) == name(new, new_roots, *two);
            if one.len() == two.len() {
                one.zip(two).filter(is_pair).collect()
            } else {
                Pairs::new()
            }
        });
        pairs
    };
    let pairs = (pairs(Side::Ours), pairs(Side::Theirs));
    complete(sources, roots.as_ref().map(Vec::as_slice), pairs)
}

/// Where one side has the entries of a map of the base, and where its new ones stand.
#[derive(Debug)]
pub(super) struct Slots {
    /// The places of all entries of the side.
    places: HashMap<Key, usize>,
    /// The place of each entry of the base.
    pub(super) kept: Vec<Option<usize>>,
    /// For each entry of the base the place behind the last one before it that is still there.
    behind: Vec<usize>,
    /// For each entry of the base the place of the next one behind it that is still there.
    next: Vec<usize>,
    /// The end of the new entries that start at a place, and the start of those that end there.
    runs: (Vec<usize>, Vec<usize>),
}

impl Slots {
    pub(super) fn new(base: &[Key], side: &[Key]) -> Slots {
        let places: HashMap<Key, usize> = side.iter().enumerate().map(|(place, key)| (*key, place)).collect();
        let kept: Vec<_> = base.iter().map(|key| places.get(key).copied()).collect();
        let old: HashSet<Key> = base.iter().copied().collect();
        let (mut behind, mut next) = (Vec::with_capacity(base.len()), Vec::with_capacity(base.len()));
        let mut last = 0;
        for place in &kept {
            behind.push(last);
            last = place.map_or(last, |place| place + 1);
        }
        let mut last = side.len();
        for place in kept.iter().rev() {
            next.push(last);
            last = place.unwrap_or(last);
        }
        next.reverse();
        let (mut ends, mut starts) = (vec![side.len(); side.len() + 1], vec![0; side.len() + 1]);
        let is_new = |place: usize| side.get(place).is_some_and(|key| !old.contains(key));
        for place in (0..side.len()).rev() {
            let end = if is_new(place) {
                ends.get(place + 1).copied()
            } else {
                None
            };
            ends.get_mut(place)
                .into_iter()
                .for_each(|found| *found = end.unwrap_or(place));
        }
        for place in 1..=side.len() {
            let start = if is_new(place - 1) {
                starts.get(place - 1).copied()
            } else {
                None
            };
            starts
                .get_mut(place)
                .into_iter()
                .for_each(|found| *found = start.unwrap_or(place));
        }
        Slots {
            places,
            kept,
            behind,
            next,
            runs: (ends, starts),
        }
    }

    /// The new entries where an entry of the base was: those behind the last one before it, and those before the next
    /// one. Both are the same if the side did not sort its entries.
    pub(super) fn new_at(&self, old: usize) -> [Range<usize>; 2] {
        let at = |places: &Vec<usize>, place: usize| places.get(place).copied().unwrap_or(0);
        let (behind, next) = (at(&self.behind, old), at(&self.next, old));
        [behind..at(&self.runs.0, behind), at(&self.runs.1, next)..next]
    }

    /// True if no other entry of the base is gone at the same place.
    fn is_alone(&self, old: usize) -> bool {
        let is_kept = |place: Option<usize>| match place {
            Some(place) => self.kept.get(place).is_none_or(Option::is_some),
            None => true,
        };
        is_kept(old.checked_sub(1)) && is_kept(Some(old + 1))
    }

    /// The only new entry where the only one that is gone was.
    fn replaced(&self, old: usize) -> Option<usize> {
        let [one, two] = self.new_at(old);
        (self.is_alone(old) && one == two && one.len() == 1).then_some(one.start)
    }
}

/// Finds the keys that got a new name, with their old one. Nothing is found if there is a doubt: the other side has to
/// have the entry still, or gave it the same name.
pub(super) fn renames(sources: Three<&Source>, entries: Three<&[(Key, NodeId)]>) -> Three<HashMap<Key, Key>> {
    let keys = entries.map(|entries| entries.iter().map(|(key, _)| *key).collect::<Vec<_>>());
    let mut found: Three<HashMap<Key, Key>> = Three::default();
    if keys.are_same() {
        return found;
    }
    let slots = Three::new(&keys.base, &keys.ours, &keys.theirs).map(|side| Slots::new(&keys.base, side));
    for (place, (old, old_value)) in entries.base.iter().enumerate() {
        let new = |side: Side| {
            let slots = slots.as_ref().of(side);
            match slots.kept.get(place) {
                Some(None) => entries.of(side).get(slots.replaced(place)?),
                _ => None,
            }
        };
        // a single value says too little about an entry to change it there
        let is_kept = |side: Side| {
            let here = slots.as_ref().of(side).kept.get(place).copied().flatten();
            here.and_then(|here| entries.of(side).get(here))
                .is_some_and(|(_, value)| {
                    let is_single = !sources.base.tree.node(*old_value).is_collection();
                    !is_single || sources.base.meaning(*old_value) == sources.of(side).meaning(*value)
                })
        };
        let is_alike = |side: Side, value: NodeId| sources.base.can_be(*old_value, sources.of(side), value);
        match (new(Side::Ours), new(Side::Theirs)) {
            (Some((ours, our_value)), Some((theirs, their_value))) if ours == theirs => {
                if is_alike(Side::Ours, *our_value) || is_alike(Side::Theirs, *their_value) {
                    found.ours.insert(*ours, *old);
                    found.theirs.insert(*theirs, *old);
                }
            }
            (Some((key, value)), None)
                if is_kept(Side::Theirs) && !slots.theirs.places.contains_key(key) && is_alike(Side::Ours, *value) =>
            {
                found.ours.insert(*key, *old);
            }
            (None, Some((key, value)))
                if is_kept(Side::Ours) && !slots.ours.places.contains_key(key) && is_alike(Side::Theirs, *value) =>
            {
                found.theirs.insert(*key, *old);
            }
            _ => {}
        }
    }
    found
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
        let (old_items, new_items) = (items(&old), items(&new));
        let sources = Three::new(&old, &new, &old);
        pair_items(sources, Three::new(&old_items, &new_items, &old_items)).0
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
            ("[{name: a, v: 1, w: 2}]", "[{name: b, v: 1, w: 2}]", vec![(0, 0)]),
            ("[{name: a, v: 1, w: 2}]", "[{v: 1, w: 2}]", vec![(0, 0)]),
            ("[{name: a, v: 1, w: 2}]", "[{name: b, v: 1, w: 3}]", vec![]),
            (
                "[{name: a, v: 1}, {name: b, v: 1}]",
                "[{name: c, v: 1}, {name: d, v: 1}]",
                vec![],
            ),
            (
                "[{name: a, v: 1}, {name: b, v: 2}]",
                "[{name: b, v: 1}, {name: a, v: 2}]",
                vec![(1, 0)],
            ),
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
