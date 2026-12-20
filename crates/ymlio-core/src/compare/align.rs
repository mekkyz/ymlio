//! Which items of two lists belong together.

use super::Comparison;
use super::data::{COMMON_TAG, Data, ValueId};
use crate::sequence::{common, longest_increasing};
use crate::tree::Kind;
use std::collections::{HashMap, HashSet};

/// Two items that belong together, or one without a partner.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Pair {
    pub(super) old: Option<usize>,
    pub(super) new: Option<usize>,
    /// It is at another place among the others.
    pub(super) is_moved: bool,
}

/// The names of an item: its kind, its namespace and its name, or only its name.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) struct Identity(Vec<String>);

impl Identity {
    /// The name for a person.
    pub(super) fn show(&self) -> String {
        let is_shown = |part: &&String| !part.is_empty();
        self.0.iter().filter(is_shown).cloned().collect::<Vec<_>>().join(" ")
    }
}

impl Data<'_> {
    /// What people call this item. `None` if it has no name.
    pub(super) fn identity(&self, id: ValueId) -> Option<Identity> {
        let text = |map: ValueId, key: &str| {
            let child = self.child(map, key).map(|child| self.value(child));
            child.map(|child| child.text.to_string()).unwrap_or_default()
        };
        if self.value(id).kind != Kind::Map {
            return None;
        }
        if let Some(metadata) = self.child(id, "metadata") {
            let name = text(metadata, "name");
            if !name.is_empty() {
                return Some(Identity(vec![text(id, "kind"), text(metadata, "namespace"), name]));
            }
        }
        ["name", "id", "key"].into_iter().find_map(|key| {
            let name = text(id, key);
            (!name.is_empty()).then(|| Identity(vec![key.to_string(), name]))
        })
    }

    fn child(&self, map: ValueId, wanted: &str) -> Option<ValueId> {
        let is_wanted = |key: ValueId| {
            let key = self.value(key);
            let is_text = key
                .tag
                .as_ref()
                .is_none_or(|tag| tag.strip_prefix(COMMON_TAG) == Some("str"));
            key.kind == Kind::Scalar && is_text && key.text == wanted
        };
        let mut entries = self.value(map).entries.iter();
        entries.find(|(key, _)| is_wanted(*key)).map(|(_, value)| *value)
    }
}

/// The items that have no partner yet.
struct Alignment<'a, 'data> {
    comparison: &'a Comparison<'data>,
    old: &'a [ValueId],
    new: &'a [ValueId],
    partners: Vec<Option<usize>>,
    is_taken: Vec<bool>,
}

impl Alignment<'_, '_> {
    fn join(&mut self, old: usize, new: usize) {
        if let (Some(partner), Some(is_taken)) = (self.partners.get_mut(old), self.is_taken.get_mut(new)) {
            *partner = Some(new);
            *is_taken = true;
        }
    }

    fn is_free(&self, new: usize) -> bool {
        self.is_taken.get(new) == Some(&false)
    }

    fn has_no_partner(&self, old: usize) -> bool {
        self.partners.get(old) == Some(&None)
    }

    fn identities(
        &self,
        data: &Data,
        items: &[ValueId],
        places: impl Iterator<Item = usize>,
    ) -> Vec<(usize, Identity)> {
        let identity = |place| Some((place, data.identity(*items.get(place)?)?));
        places.filter_map(identity).collect()
    }

    /// Joins items with the same name, each with the first free one.
    fn join_names(&mut self, old: std::ops::Range<usize>, new: std::ops::Range<usize>) {
        let free: Vec<_> = new.filter(|place| self.is_free(*place)).collect();
        if free.is_empty() {
            return;
        }
        let names = self.identities(self.comparison.new, self.new, free.into_iter());
        let mut first: HashMap<Identity, usize> = HashMap::new();
        for (place, name) in names {
            first.entry(name).or_insert(place);
        }
        let open: Vec<_> = old.filter(|place| self.has_no_partner(*place)).collect();
        for (place, name) in self.identities(self.comparison.old, self.old, open.into_iter()) {
            if let Some(partner) = first.remove(&name) {
                self.join(place, partner);
            }
        }
    }

    /// Joins items that mean the same, wherever they are now.
    fn join_moved(&mut self) {
        let mut places: HashMap<usize, Vec<usize>> = HashMap::new();
        for (place, item) in self.new.iter().enumerate().rev() {
            if self.is_free(place) {
                places
                    .entry(self.comparison.new_meaning(*item))
                    .or_default()
                    .push(place);
            }
        }
        for (place, item) in self.old.iter().enumerate() {
            if self.has_no_partner(place) {
                let meaning = self.comparison.old.meaning(*item);
                if let Some(partner) = places.get_mut(&meaning).and_then(Vec::pop) {
                    self.join(place, partner);
                }
            }
        }
    }

    /// Joins what is left in its order, if it is alike.
    fn join_in_order(&mut self, old: std::ops::Range<usize>, new: std::ops::Range<usize>) {
        let mut next = new.start;
        for place in old {
            if !self.has_no_partner(place) {
                continue;
            }
            while next < new.end && !self.is_free(next) {
                next += 1;
            }
            if let (Some(one), Some(two), true) = (self.old.get(place), self.new.get(next), next < new.end)
                && self.comparison.is_alike(*one, *two)
            {
                self.join(place, next);
            }
        }
    }
}

impl Comparison<'_> {
    /// False for two named items that have little in common.
    fn is_alike(&self, old: ValueId, new: ValueId) -> bool {
        if self.old.identity(old).is_none() || self.new.identity(new).is_none() {
            return true;
        }
        let (old, new) = (&self.old.value(old).entries, &self.new.value(new).entries);
        let pair = |(key, value): &(ValueId, ValueId)| (self.old.meaning(*key), self.old.meaning(*value));
        let known: HashSet<_> = old.iter().map(pair).collect();
        let same = new
            .iter()
            .filter(|(key, value)| known.contains(&(self.new_meaning(*key), self.new_meaning(*value))));
        same.count() * 2 >= old.len().max(new.len())
    }

    /// Finds which items belong together, in the order of the old list. New items stand where they came in.
    pub(super) fn align(&self, old: &[ValueId], new: &[ValueId]) -> Vec<Pair> {
        let old_meanings: Vec<_> = old.iter().map(|item| self.old.meaning(*item)).collect();
        let new_meanings: Vec<_> = new.iter().map(|item| self.new_meaning(*item)).collect();
        let mut alignment = Alignment {
            comparison: self,
            old,
            new,
            partners: vec![None; old.len()],
            is_taken: vec![false; new.len()],
        };
        let same = common(&old_meanings, &new_meanings);
        for (one, two) in &same {
            alignment.join(*one, *two);
        }
        let (mut gaps, mut start) = (Vec::new(), (0, 0));
        for (one, two) in same.into_iter().chain([(old.len(), new.len())]) {
            gaps.push((start.0..one, start.1..two));
            start = (one + 1, two + 1);
        }
        for (old, new) in gaps.clone() {
            alignment.join_names(old, new);
        }
        alignment.join_names(0..old.len(), 0..new.len());
        alignment.join_moved();
        for (old, new) in gaps.clone() {
            alignment.join_in_order(old, new);
        }
        let partners: Vec<_> = alignment.partners.iter().copied().flatten().collect();
        let mut is_in_order = longest_increasing(&partners).into_iter();
        let mut pairs = Vec::with_capacity(old.len());
        for (old, new) in gaps {
            let behind = old.end;
            let mut add_old = |place: usize| {
                if let Some(partner) = alignment.partners.get(place) {
                    let is_moved = partner.is_some() && is_in_order.next() == Some(false);
                    pairs.push(Pair {
                        old: Some(place),
                        new: *partner,
                        is_moved,
                    });
                }
            };
            old.for_each(&mut add_old);
            let added = new.filter(|place| alignment.is_free(*place));
            let added: Vec<_> = added.collect();
            pairs.extend(added.into_iter().map(|place| Pair {
                old: None,
                new: Some(place),
                is_moved: false,
            }));
            if let Some(partner) = alignment.partners.get(behind) {
                let is_moved = partner.is_some() && is_in_order.next() == Some(false);
                pairs.push(Pair {
                    old: Some(behind),
                    new: *partner,
                    is_moved,
                });
            }
        }
        pairs
    }
}
