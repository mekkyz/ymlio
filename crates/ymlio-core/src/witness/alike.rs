//! Which of several items without a name is the changed one, and which new name belongs to which old one.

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

    /// Words of the name count too, because a new name is mostly like the old one.
    pub(super) fn with_name(data: Option<&'data Data>, name: &'data str) -> Look<'data> {
        let mut look = Look::of(data);
        look.prepare(&[], true);
        for word in name.split(|letter: char| !letter.is_alphanumeric()) {
            *look.words.entry((Vec::new(), word)).or_default() += 1;
        }
        look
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

/// An entry whose name is only in the base, or only on one side.
#[derive(Debug)]
pub(super) struct Lone<'data> {
    pub(super) place: usize,
    /// Its number in the list. A map has no order.
    pub(super) number: Option<usize>,
    pub(super) look: Look<'data>,
}

/// More comparisons than this are not made for one block.
const MOST_PAIRS: usize = 100_000;

/// The old and the new names that can only belong together: no other one is as much alike, or all have the same order.
pub(super) fn pairs(olds: &[Lone], news: &[Lone]) -> Vec<[usize; 2]> {
    if olds.len() * news.len() > MOST_PAIRS {
        return Vec::new();
    }
    let rows = olds
        .iter()
        .map(|old| news.iter().map(|new| old.look.likeness(&new.look)).collect());
    let rows: Vec<Vec<usize>> = rows.collect();
    let is_alone = |own: usize, all: &mut dyn Iterator<Item = usize>| all.filter(|other| *other >= own).count() == 1;
    let numbers = |all: &[Lone]| {
        let mut numbers: Vec<_> = all.iter().map(|one| one.number).collect();
        numbers.sort_unstable();
        numbers
    };
    let (old_numbers, new_numbers) = (numbers(olds), numbers(news));
    let mut found = Vec::new();
    for (old, row) in olds.iter().zip(&rows) {
        for (column, (new, own)) in news.iter().zip(row).enumerate() {
            let mut in_column = rows.iter().filter_map(|row| row.get(column).copied());
            let is_like = is_alone(*own, &mut row.iter().copied()) && is_alone(*own, &mut in_column);
            let rank = |numbers: &[Option<usize>], one: &Lone| numbers.binary_search(&one.number).ok();
            let has_same_rank =
                old.number.is_some() && olds.len() == news.len() && rank(&old_numbers, old) == rank(&new_numbers, new);
            if is_like || has_same_rank {
                found.push([old.place, new.place]);
            }
        }
    }
    found
}
