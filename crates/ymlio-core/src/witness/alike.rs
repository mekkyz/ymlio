//! Which of several items without a name is the changed one.

use super::data::Data;
use std::collections::{BTreeSet, HashMap};

/// A key, with the one around it if the item has only this entry.
type Field<'data> = [&'data str; 2];

/// Each word with the keys that lead to it, and how often it is there.
type Words<'data> = HashMap<(Vec<&'data str>, &'data str), usize>;

/// What makes an item look like another one.
#[derive(Debug)]
pub(super) struct Look<'data> {
    data: Option<&'data Data>,
    fields: HashMap<Field<'data>, &'data str>,
    /// Its values of the keys that tell all items of the list apart, and which lists have an item with it.
    marks: Vec<Option<(&'data str, [bool; 3])>>,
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
    pub(super) fn prepare(&mut self, marks: &[Mark<'data>], is_changed: bool) {
        let value = |mark: &Mark<'data>| {
            let value = self.fields.get(&mark.field)?;
            Some((*value, mark.there.get(value).copied().unwrap_or_default()))
        };
        self.marks = marks.iter().map(value).collect();
        if let Some(data) = self.data.filter(|_| is_changed) {
            add_words(data, &mut Vec::new(), &mut self.words);
        }
    }

    pub(super) fn has_same_mark(&self, other: &Look) -> bool {
        let mut marks = self.marks.iter().zip(&other.marks);
        marks.any(|(one, two)| one.is_some() && one == two)
    }

    /// True if an item in this list has a mark of this one, and `new` has it not.
    pub(super) fn is_known_as_other(&self, new: &Look, list: usize) -> bool {
        let mut marks = self.marks.iter().zip(&new.marks);
        marks.any(|(one, two)| one != two && one.is_some_and(|(_, there)| there.get(list) == Some(&true)))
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

/// A key that tells all items of a list apart in the base and in both sides, such as `alert` or `job_name`.
#[derive(Debug)]
pub(super) struct Mark<'data> {
    field: Field<'data>,
    /// Which of the three lists have an item with this value.
    there: HashMap<&'data str, [bool; 3]>,
}

pub(super) fn marks<'data>(items: &[(&Look<'data>, [usize; 4])]) -> Vec<Mark<'data>> {
    let fields: BTreeSet<Field> = items.iter().flat_map(|(look, _)| look.fields.keys().copied()).collect();
    let mark = |field: Field<'data>| {
        let [around, _] = field;
        let mut there: HashMap<_, [bool; 3]> = HashMap::new();
        for (look, counts) in items {
            let Some(value) = look.fields.get(&field) else {
                // the ones without the key around it are of another kind
                let is_other = !around.is_empty() && look.fields.keys().all(|[other, _]| *other != around);
                if is_other || counts.iter().take(3).all(|count| *count == 0) {
                    continue;
                }
                return None;
            };
            for (is_there, count) in there.entry(*value).or_default().iter_mut().zip(counts) {
                if *count > 1 || *count == 1 && *is_there {
                    return None;
                }
                *is_there |= *count == 1;
            }
        }
        Some(Mark { field, there })
    };
    fields.into_iter().filter_map(mark).collect()
}
