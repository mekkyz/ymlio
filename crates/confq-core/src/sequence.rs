//! Longest common subsequences, for lines, words and list items.

use std::collections::HashMap;
use std::hash::Hash;
use std::ops::Range;

/// Time and memory grow with the square of this.
const MOST_STEPS: i64 = 1000;

/// Pairs of equal items, increasing on both sides.
pub(crate) fn common<Item: Eq + Hash>(old: &[Item], new: &[Item]) -> Vec<(usize, usize)> {
    let before = old.iter().zip(new).take_while(|(one, two)| one == two).count();
    let (old_rest, new_rest) = (
        old.get(before..).unwrap_or_default(),
        new.get(before..).unwrap_or_default(),
    );
    let behind = old_rest
        .iter()
        .rev()
        .zip(new_rest.iter().rev())
        .take_while(|(one, two)| one == two)
        .count();
    let old_middle = old_rest.get(..old_rest.len() - behind).unwrap_or_default();
    let new_middle = new_rest.get(..new_rest.len() - behind).unwrap_or_default();
    let mut pairs: Vec<_> = (0..before).map(|place| (place, place)).collect();
    let middle = shortest_way(old_middle, new_middle).unwrap_or_else(|| {
        let anchored = between_anchors(old_middle, new_middle);
        // such as one key that changed at thousands of places
        let in_place = same_places(old_middle, new_middle);
        if in_place.len() > anchored.len() {
            in_place
        } else {
            anchored
        }
    });
    pairs.extend(middle.into_iter().map(|(one, two)| (one + before, two + before)));
    pairs.extend((0..behind).map(|place| (old.len() - behind + place, new.len() - behind + place)));
    pairs
}

/// Items that were replaced by other items. One side can be empty.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Change {
    pub(crate) old: Range<usize>,
    pub(crate) new: Range<usize>,
}

pub(crate) fn changes<Item: Eq + Hash>(old: &[Item], new: &[Item]) -> Vec<Change> {
    let mut changes = Vec::new();
    let (mut old_start, mut new_start) = (0, 0);
    for (old_end, new_end) in common(old, new).into_iter().chain([(old.len(), new.len())]) {
        if old_start < old_end || new_start < new_end {
            changes.push(Change {
                old: old_start..old_end,
                new: new_start..new_end,
            });
        }
        (old_start, new_start) = (old_end + 1, new_end + 1);
    }
    changes
}

/// Equal items at the same position, if both sides have as many.
fn same_places<Item: Eq>(old: &[Item], new: &[Item]) -> Vec<(usize, usize)> {
    let pairs = old.iter().zip(new).enumerate().filter(|_| old.len() == new.len());
    let same = pairs.filter(|(_, (one, two))| one == two);
    same.map(|(place, _)| (place, place)).collect()
}

/// Splits long inputs at items that are unique on both sides.
fn between_anchors<Item: Eq + Hash>(old: &[Item], new: &[Item]) -> Vec<(usize, usize)> {
    let mut places: HashMap<&Item, (Vec<usize>, Vec<usize>)> = HashMap::new();
    for (place, item) in old.iter().enumerate() {
        places.entry(item).or_default().0.push(place);
    }
    for (place, item) in new.iter().enumerate() {
        places.entry(item).or_default().1.push(place);
    }
    let mut unique: Vec<_> = places
        .into_values()
        .filter_map(|(old, new)| match (old.as_slice(), new.as_slice()) {
            ([old], [new]) => Some((*old, *new)),
            _ => None,
        })
        .collect();
    unique.sort_unstable();
    let positions: Vec<_> = unique.iter().map(|(_, new)| *new).collect();
    let is_anchor = longest_increasing(&positions);
    let anchors = unique
        .into_iter()
        .zip(is_anchor)
        .filter_map(|(pair, is_anchor)| is_anchor.then_some(pair));
    let mut pairs = Vec::new();
    let (mut old_start, mut new_start) = (0, 0);
    for (old_end, new_end) in anchors.chain([(old.len(), new.len())]) {
        let old_gap = old.get(old_start..old_end).unwrap_or_default();
        let new_gap = new.get(new_start..new_end).unwrap_or_default();
        let found = shortest_way(old_gap, new_gap).unwrap_or_default();
        pairs.extend(found.into_iter().map(|(one, two)| (one + old_start, two + new_start)));
        if old_end < old.len() {
            pairs.push((old_end, new_end));
        }
        (old_start, new_start) = (old_end + 1, new_end + 1);
    }
    pairs
}

/// The furthest old position per diagonal (old minus new), after Eugene Myers.
struct Furthest {
    steps: i64,
    positions: Vec<i64>,
}

impl Furthest {
    fn at(&self, diagonal: i64) -> i64 {
        usize::try_from(diagonal + self.steps + 1)
            .ok()
            .and_then(|place| self.positions.get(place))
            .copied()
            .unwrap_or(0)
    }

    fn previous(&self, diagonal: i64, steps: i64) -> i64 {
        if diagonal == -steps || diagonal != steps && self.at(diagonal - 1) < self.at(diagonal + 1) {
            diagonal + 1
        } else {
            diagonal - 1
        }
    }

    /// Before the run of equal items.
    fn start(&self, diagonal: i64, steps: i64) -> i64 {
        if steps == 0 {
            return 0;
        }
        let previous = self.previous(diagonal, steps);
        self.at(previous) + i64::from(previous < diagonal)
    }
}

/// `None` if there are too many differences.
fn shortest_way<Item: Eq>(old: &[Item], new: &[Item]) -> Option<Vec<(usize, usize)>> {
    if old.is_empty() || new.is_empty() {
        return Some(Vec::new());
    }
    let is_same = |one: i64, two: i64| {
        let (one, two) = (usize::try_from(one).ok(), usize::try_from(two).ok());
        match (one.and_then(|one| old.get(one)), two.and_then(|two| new.get(two))) {
            (Some(one), Some(two)) => one == two,
            _ => false,
        }
    };
    let (old_length, new_length) = (i64::try_from(old.len()).ok()?, i64::try_from(new.len()).ok()?);
    let mut history = vec![Furthest {
        steps: -1,
        positions: vec![0],
    }];
    for steps in 0..=MOST_STEPS.min(old_length + new_length) {
        let before = history.last()?;
        let mut positions = vec![0; usize::try_from(2 * steps + 3).ok()?];
        for (place, position) in positions.iter_mut().enumerate().skip(1).step_by(2) {
            let diagonal = i64::try_from(place).ok()? - steps - 1;
            *position = before.start(diagonal, steps);
            while is_same(*position, *position - diagonal) {
                *position += 1;
            }
            if *position >= old_length && *position - diagonal >= new_length {
                return Some(walk_back(&history, steps, old_length, new_length));
            }
        }
        history.push(Furthest { steps, positions });
    }
    None
}

fn walk_back(history: &[Furthest], steps: i64, mut old: i64, mut new: i64) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    for (before, steps) in history.iter().rev().zip((0..=steps).rev()) {
        let diagonal = old - new;
        let start = before.start(diagonal, steps);
        while old > start && new > start - diagonal {
            old -= 1;
            new -= 1;
            pairs.extend(usize::try_from(old).ok().zip(usize::try_from(new).ok()));
        }
        if steps > 0 {
            let previous = before.previous(diagonal, steps);
            old = before.at(previous);
            new = old - previous;
        }
    }
    pairs.reverse();
    pairs
}

/// Marks a longest increasing subsequence.
pub(crate) fn longest_increasing(positions: &[usize]) -> Vec<bool> {
    // for each length the smallest end so far, as value and index
    let mut ends: Vec<(usize, usize)> = Vec::new();
    let mut before: Vec<Option<usize>> = Vec::with_capacity(positions.len());
    for (place, position) in positions.iter().enumerate() {
        let length = ends.partition_point(|(end, _)| end < position);
        before.push(
            length
                .checked_sub(1)
                .and_then(|last| ends.get(last))
                .map(|(_, place)| *place),
        );
        match ends.get_mut(length) {
            Some(end) => *end = (*position, place),
            None => ends.push((*position, place)),
        }
    }
    let mut is_in_run = vec![false; positions.len()];
    let mut at = ends.last().map(|(_, place)| *place);
    while let Some(place) = at {
        if let Some(mark) = is_in_run.get_mut(place) {
            *mark = true;
        }
        at = before.get(place).copied().flatten();
    }
    is_in_run
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Pseudorandom numbers, the same in every run.
    pub(crate) struct Numbers(pub(crate) u64);

    impl Numbers {
        pub(crate) fn below(&mut self, limit: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as usize % limit
        }
    }

    /// The slow textbook solution.
    fn longest(old: &[usize], new: &[usize]) -> usize {
        let mut lengths = vec![0; new.len() + 1];
        for one in old {
            let mut diagonal = 0;
            for (place, two) in new.iter().enumerate() {
                let above = lengths[place + 1];
                lengths[place + 1] = if one == two {
                    diagonal + 1
                } else {
                    above.max(lengths[place])
                };
                diagonal = above;
            }
        }
        lengths[new.len()]
    }

    fn check_pairs(old: &[usize], new: &[usize], pairs: &[(usize, usize)]) {
        assert!(pairs.iter().all(|(one, two)| old[*one] == new[*two]));
        assert!(
            pairs
                .windows(2)
                .all(|pair| pair[0].0 < pair[1].0 && pair[0].1 < pair[1].1)
        );
    }

    #[test]
    fn as_much_as_possible_is_common() {
        let mut numbers = Numbers(1);
        for round in 0..3000 {
            let kinds = 1 + round % 7;
            let mut sequence = |_| (0..numbers.below(30)).map(|_| numbers.below(kinds)).collect::<Vec<_>>();
            let (old, new) = (sequence(0), sequence(1));
            let pairs = common(&old, &new);
            check_pairs(&old, &new, &pairs);
            assert_eq!(pairs.len(), longest(&old, &new), "{old:?} {new:?}");
        }
    }

    #[test]
    fn long_sequences_with_many_differences_are_divided() {
        let old: Vec<usize> = (0..9000).collect();
        let new: Vec<usize> = (0..9000)
            .map(|number| if number % 3 == 0 { number + 10_000 } else { number })
            .collect();
        let pairs = common(&old, &new);
        check_pairs(&old, &new, &pairs);
        assert_eq!(pairs.len(), 6000);
        assert!(common(&vec![1; 5000], &vec![2; 5000]).is_empty());
    }

    #[test]
    fn changes_are_the_gaps_between_common_items() {
        for (old, new, expected) in [
            (&[1, 2, 3][..], &[1, 2, 3][..], vec![]),
            (&[], &[1], vec![(0..0, 0..1)]),
            (&[1, 2], &[], vec![(0..2, 0..0)]),
            (&[1, 2, 3], &[1, 9, 3], vec![(1..2, 1..2)]),
            (&[1, 2, 3, 4, 5], &[1, 3, 4, 9, 5], vec![(1..2, 1..1), (4..4, 3..4)]),
        ] {
            let found: Vec<_> = changes(old, new)
                .into_iter()
                .map(|change| (change.old, change.new))
                .collect();
            assert_eq!(found, expected);
        }
    }

    #[test]
    fn the_longest_run_is_found() {
        for (positions, expected) in [
            (vec![], 0),
            (vec![5], 1),
            (vec![3, 1, 2, 0, 4], 3),
            (vec![4, 3, 2, 1], 1),
            (vec![0, 1, 2], 3),
        ] {
            let marks = longest_increasing(&positions);
            let run: Vec<_> = positions
                .iter()
                .zip(&marks)
                .filter(|(_, mark)| **mark)
                .map(|(place, _)| *place)
                .collect();
            assert_eq!(run.len(), expected, "{positions:?}");
            assert!(run.windows(2).all(|pair| pair[0] < pair[1]));
        }
    }
}
