//! Which of several items without a name is the changed one.

use super::data::Data;
use std::collections::{BTreeSet, HashMap, HashSet};

/// A key, with the one around it if the item has only this entry.
type Field<'data> = [&'data str; 2];

/// Each word with the keys that lead to it, and how often it is there.
type Words<'data> = HashMap<(Vec<&'data str>, &'data str), usize>;

/// What makes an item look like another one.
#[derive(Debug)]
pub(super) struct Look<'data> {
    data: Option<&'data Data>,
    fields: HashMap<Field<'data>, &'data str>,
    /// Its values of the keys that tell all items of the list apart.
    marks: Vec<Option<&'data str>>,
    words: Words<'data>,
}

impl<'data> Look<'data> {
    pub(super) fn of(data: Option<&'data Data>) -> Look<'data> {
        let below = |around: &'data str, data: &'data Data| {
            let keys = data.keys().map(|key| key.text.as_str());
            keys.filter_map(move |key| Some(([around, key], data.field(key)?)))
        };
        let mut fields: HashMap<_, _> = data.into_iter().flat_map(|data| below("", data)).collect();
        if let Some((key, data)) = data.and_then(|data| data.keys().next().zip(data.only_value())) {
            fields.extend(below(&key.text, data));
        }
        Look {
            data,
            fields,
            marks: Vec::new(),
            words: Words::new(),
        }
    }

    /// Gets it ready for the questions below. Items that nobody changed need no words.
    pub(super) fn prepare(&mut self, marks: &[Field], is_changed: bool) {
        self.marks = marks.iter().map(|field| self.fields.get(field).copied()).collect();
        if let Some(data) = self.data.filter(|_| is_changed) {
            add_words(data, &mut Vec::new(), &mut self.words);
        }
    }

    pub(super) fn has_same_mark(&self, other: &Look) -> bool {
        let mut marks = self.marks.iter().zip(&other.marks);
        marks.any(|(one, two)| one.is_some() && one == two)
    }

    /// True if one of `others` has a mark of this item, and `new` has it not.
    pub(super) fn is_known_as_other<'a>(&self, new: &Look, mut others: impl Iterator<Item = &'a Look<'a>>) -> bool {
        others.any(|other| {
            let mut marks = self.marks.iter().zip(&other.marks).zip(&new.marks);
            marks.any(|((one, two), new)| one.is_some() && one == two && one != new)
        })
    }

    /// How many words both share.
    pub(super) fn likeness(&self, other: &Look) -> usize {
        let shared = self
            .words
            .iter()
            .map(|(word, count)| other.words.get(word).map_or(0, |found| *found.min(count)));
        shared.sum()
    }
}

fn add_words<'data>(data: &'data Data, path: &mut Vec<&'data str>, found: &mut Words<'data>) {
    if let Data::Text { value, .. } = data {
        let words = value.split_whitespace();
        words.for_each(|word| *found.entry((path.clone(), word)).or_default() += 1);
    }
    data.items().iter().for_each(|item| add_words(item, path, found));
    for key in data.keys() {
        path.push(&key.text);
        *found.entry((path.clone(), "")).or_default() += 1;
        data.entry(key)
            .into_iter()
            .for_each(|value| add_words(value, path, found));
        path.pop();
    }
}

/// The keys that tell all items of a list apart in the base and in both sides, such as `alert` or `job_name`.
pub(super) fn marks<'data>(items: &[(&Look<'data>, [usize; 4])]) -> Vec<Field<'data>> {
    let fields: BTreeSet<Field> = items.iter().flat_map(|(look, _)| look.fields.keys().copied()).collect();
    let is_mark = |field: &Field| {
        let [around, _] = field;
        (0..3).all(|list| {
            let mut seen = HashSet::new();
            let count = |counts: &[usize; 4]| counts.get(list).copied().unwrap_or_default();
            let mut there = items.iter().filter(|(_, counts)| count(counts) > 0);
            there.all(|(look, counts)| match look.fields.get(field) {
                Some(value) => count(counts) == 1 && seen.insert(*value),
                None => !around.is_empty() && look.fields.keys().all(|[other, _]| other != around),
            })
        })
    };
    fields.into_iter().filter(is_mark).collect()
}
