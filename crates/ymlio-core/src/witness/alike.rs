//! Which of several items without a name is the changed one, and which new name belongs to which old one.

use super::data::Data;
use std::collections::HashMap;

/// Each word with the keys that lead to it, and how often it is there.
type Words<'data> = HashMap<(Vec<&'data str>, &'data str), usize>;

/// What makes an item look like another one.
#[derive(Debug)]
pub(super) struct Look<'data> {
    data: Option<&'data Data>,
    known_by: Option<(&'data str, String)>,
    /// How many items of the base and of both sides are known by the same.
    counts: [usize; 3],
    words: Words<'data>,
}

impl<'data> Look<'data> {
    pub(super) fn of(data: Option<&'data Data>) -> Look<'data> {
        Look {
            data,
            known_by: data.and_then(Data::known_by),
            counts: [0; 3],
            words: Words::new(),
        }
    }

    /// Needed for [`Look::likeness`]. Items that nobody changed do without.
    pub(super) fn count_words(&mut self) {
        if let Some(data) = self.data {
            add_words(data, &mut Vec::new(), &mut self.words);
        }
    }

    /// Words of the name count too, because a new name is mostly like the old one.
    pub(super) fn with_name(data: Option<&'data Data>, name: &'data str) -> Look<'data> {
        let mut look = Look::of(data);
        look.count_words();
        for word in name.split(|letter: char| !letter.is_alphanumeric()) {
            *look.words.entry((Vec::new(), word)).or_default() += 1;
        }
        look
    }

    /// True if this is the changed item on this side, false if it is another one. `None` if nobody can say.
    pub(super) fn is_same(&self, new: &Look, side: usize) -> Option<bool> {
        let is_single = |counts: [usize; 3], list: usize| counts.get(list) == Some(&1);
        if self.known_by == new.known_by {
            return (is_single(self.counts, 0) && is_single(self.counts, side)).then_some(true);
        }
        let is_there = |look: &Look, from: usize, to: usize| {
            is_single(look.counts, from) && look.counts.get(to).is_some_and(|count| *count > 0)
        };
        (is_there(self, 0, side) || is_there(new, side, 0)).then_some(false)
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
    if let Some(text) = data.text() {
        let words = text.split_whitespace();
        words.for_each(|word| *found.entry((path.clone(), word)).or_default() += 1);
    }
    data.items().iter().for_each(|item| add_words(item, path, found));
    for (key, value) in data.keys().zip(data.values()) {
        path.push(&key.text);
        *found.entry((path.clone(), "")).or_default() += 1;
        add_words(value, path, found);
        path.pop();
    }
}

/// Counts what the items are known by. They come with their numbers in the base and in both sides.
pub(super) fn count_names(items: &mut [(&mut Look, [usize; 3])]) {
    let mut counts: HashMap<(&str, String), [usize; 3]> = HashMap::new();
    for (look, numbers) in &*items {
        if let Some((key, value)) = &look.known_by {
            let counts = counts.entry((key, value.clone())).or_default();
            counts
                .iter_mut()
                .zip(numbers)
                .for_each(|(count, number)| *count += number);
        }
    }
    let found = |look: &Look| {
        look.known_by
            .as_ref()
            .and_then(|name| counts.get(name))
            .copied()
            .unwrap_or_default()
    };
    let found: Vec<_> = items.iter().map(|(look, _)| found(look)).collect();
    items
        .iter_mut()
        .zip(found)
        .for_each(|((look, _), counts)| look.counts = counts);
}

/// An entry whose name is only in the base, or only on one side.
#[derive(Debug)]
pub(super) struct Lone<'data> {
    pub(super) place: usize,
    /// Its number in the list.
    pub(super) number: Option<usize>,
    pub(super) look: Look<'data>,
}

/// More comparisons than this are not made for one block.
const MOST_PAIRS: usize = 100_000;

/// An old and a new name that can only belong together.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pair {
    pub(super) places: [usize; 2],
    /// There are more new names than old ones.
    pub(super) has_more: bool,
}

/// The names of which no other one is as much alike, or that all have the same order.
pub(super) fn pairs(olds: &[Lone], news: &[Lone]) -> Vec<Pair> {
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
                found.push(Pair {
                    places: [old.place, new.place],
                    has_more: news.len() > olds.len(),
                });
            }
        }
    }
    found
}
