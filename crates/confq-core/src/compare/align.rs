//! Matches the items of two lists.

use super::Comparison;
use super::data::{COMMON_TAG, Data, ValueId};
use crate::sequence::{common, longest_increasing};
use crate::text::on_one_line;
use crate::toml::only_expression;
use crate::tree::Kind;
use std::collections::{HashMap, HashSet};

/// Two matching items, or one without a match.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Pair {
    pub(super) old: Option<usize>,
    pub(super) new: Option<usize>,
    /// It has another position among the matched items.
    pub(super) is_moved: bool,
}

/// What identifies an item: kind, namespace and name, or just a name.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) struct Identity(Vec<String>);

impl Identity {
    pub(super) fn show(&self) -> String {
        let shown = self.0.iter().filter(|part| !part.is_empty());
        shown.map(|part| on_one_line(part)).collect::<Vec<_>>().join(" ")
    }
}

impl Data<'_> {
    /// `None` if the item has no name.
    pub(super) fn identity(&self, id: ValueId) -> Option<Identity> {
        let text = |map: ValueId, key: &str| {
            let child = self.child(map, key).map(|child| self.value(child));
            let text = child.map(|child| child.text.as_ref()).unwrap_or_default();
            let expression = only_expression(text).filter(|_| self.is_beside_hcl);
            expression.unwrap_or(text).to_string()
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

    /// Matches equal names in order.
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

    /// Matches items with equal data at any position.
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

    /// Matches what is left in order if it is similar enough.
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

    /// Returns the pairs in the order of the old list, with new items where they were added.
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
        let mut pair = |place: usize| {
            let new = *alignment.partners.get(place)?;
            Some(Pair {
                old: Some(place),
                new,
                is_moved: new.is_some() && is_in_order.next() == Some(false),
            })
        };
        for (old, new) in gaps {
            let behind = old.end;
            pairs.extend(old.filter_map(&mut pair));
            pairs.extend(new.filter(|place| alignment.is_free(*place)).map(|place| Pair {
                old: None,
                new: Some(place),
                is_moved: false,
            }));
            pairs.extend(pair(behind));
        }
        pairs
    }
}
