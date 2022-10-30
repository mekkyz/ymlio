//! The way through three sequences at the same time: what all of them have, and the gaps where something is different.

use super::side::Three;
use std::ops::Range;

/// One step of the way.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Step {
    /// An item that all three have, with its place in each.
    Same(Three<usize>),
    /// Items that at least one of them does not have.
    Gap(Three<Range<usize>>),
}

/// Pairs of places in the base and in one side, increasing in both.
pub(super) type Pairs = Vec<(usize, usize)>;

/// Walks through all three. Every item of each one is in exactly one step.
pub(super) fn steps(lengths: Three<usize>, ours: &[(usize, usize)], theirs: &[(usize, usize)]) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut start = Three::new(0, 0, 0);
    let mut theirs = theirs.iter().peekable();
    let in_all = ours.iter().filter_map(|(base, ours)| {
        while theirs.next_if(|(other, _)| other < base).is_some() {}
        let (_, theirs) = theirs.next_if(|(other, _)| other == base)?;
        Some(Three::new(*base, *ours, *theirs))
    });
    for (same, is_end) in in_all.map(|same| (same, false)).chain([(lengths, true)]) {
        let gap = start.zip(same).map(|(start, end)| start..end);
        if gap.as_ref().into_iter().any(|range| !range.is_empty()) {
            steps.push(Step::Gap(gap));
        }
        if !is_end {
            steps.push(Step::Same(same));
        }
        start = same.map(|place| place + 1);
    }
    steps
}

/// Cuts a gap where one side changed something before a place and the other one behind it. Both must have replaced or
/// removed something, because the order of two new items at the same place is not known.
pub(super) fn divide(
    gap: &Three<Range<usize>>,
    ours: &[(usize, usize)],
    theirs: &[(usize, usize)],
) -> Vec<Three<Range<usize>>> {
    let border = |pairs: &[(usize, usize)], place: usize| -> Option<usize> {
        let partner = |base: usize| {
            let found = pairs.binary_search_by_key(&base, |(base, _)| *base).ok()?;
            pairs.get(found).map(|(_, side)| *side)
        };
        let before = place.checked_sub(1).and_then(partner).map(|side| side + 1);
        match (before, partner(place)) {
            (Some(before), Some(after)) => (before == after).then_some(after),
            (before, after) => before.or(after),
        }
    };
    let mut parts = Vec::new();
    let mut start = gap.clone().map(|range| range.start);
    for place in gap.base.start + 1..gap.base.end {
        let (Some(ours), Some(theirs)) = (border(ours, place), border(theirs, place)) else {
            continue;
        };
        let here = Three::new(place, ours, theirs);
        parts.push(start.zip(here).map(|(start, end)| start..end));
        start = here;
    }
    let end = gap.clone().map(|range| range.end);
    parts.push(start.zip(end).map(|(start, end)| start..end));
    parts
}

/// Cuts a gap at every place that is known in both sides. What one side put between two items of the base is a part of
/// its own there, also if the other one changed an item beside it.
pub(super) fn divide_fully(
    gap: &Three<Range<usize>>,
    ours: &[(usize, usize)],
    theirs: &[(usize, usize)],
) -> Vec<Three<Range<usize>>> {
    // where a side goes on before and behind its own items at a place of the base
    let borders = |pairs: &[(usize, usize)], range: &Range<usize>, place: usize| -> Option<(usize, usize)> {
        let partner = |base: usize| {
            let found = pairs.binary_search_by_key(&base, |(base, _)| *base).ok()?;
            pairs.get(found).map(|(_, side)| *side)
        };
        let before = if place == gap.base.start {
            Some(range.start)
        } else {
            place.checked_sub(1).and_then(partner).map(|side| side + 1)
        };
        let after = if place == gap.base.end {
            Some(range.end)
        } else {
            partner(place)
        };
        Some((before.or(after)?, after.or(before)?))
    };
    let mut parts: Vec<Three<Range<usize>>> = Vec::new();
    let mut start = gap.clone().map(|range| range.start);
    let mut cut = |end: Three<usize>| {
        let part = start.zip(end).map(|(start, end)| start..end);
        if part.as_ref().into_iter().any(|range| !range.is_empty()) {
            parts.push(part);
        }
        start = end;
    };
    for place in gap.base.clone().chain([gap.base.end]) {
        if let (Some(ours), Some(theirs)) = (borders(ours, &gap.ours, place), borders(theirs, &gap.theirs, place)) {
            cut(Three::new(place, ours.0, theirs.0));
            cut(Three::new(place, ours.1, theirs.1));
        }
    }
    cut(gap.clone().map(|range| range.end));
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sequence::{common, tests::Numbers};

    fn three(base: &str, ours: &str, theirs: &str) -> (Three<Vec<char>>, Pairs, Pairs) {
        let all = Three::new(base, ours, theirs).map(|text| text.chars().collect::<Vec<_>>());
        let (ours, theirs) = (common(&all.base, &all.ours), common(&all.base, &all.theirs));
        (all, ours, theirs)
    }

    type Divide = fn(&Three<Range<usize>>, &[(usize, usize)], &[(usize, usize)]) -> Vec<Three<Range<usize>>>;

    /// Shows common items as they are and gaps as `(base|ours|theirs)`.
    fn show(base: &str, ours: &str, theirs: &str, divides: Option<Divide>) -> String {
        let (all, ours, theirs) = three(base, ours, theirs);
        let gap = |gap: &Three<Range<usize>>| {
            let text = all
                .as_ref()
                .zip(gap.clone())
                .map(|(all, range)| String::from_iter(&all[range]));
            format!("({}|{}|{})", text.base, text.ours, text.theirs)
        };
        let mut shown = String::new();
        for step in steps(all.as_ref().map(Vec::len), &ours, &theirs) {
            match step {
                Step::Same(place) => shown.push(all.base[place.base]),
                Step::Gap(found) => match divides {
                    Some(divide) => divide(&found, &ours, &theirs)
                        .iter()
                        .for_each(|part| shown.push_str(&gap(part))),
                    None => shown.push_str(&gap(&found)),
                },
            }
        }
        shown
    }

    #[test]
    fn gaps_hold_what_is_different() {
        for (base, ours, theirs, expected) in [
            ("abc", "abc", "abc", "abc"),
            ("", "", "", ""),
            ("", "x", "y", "(|x|y)"),
            ("abc", "aXbc", "abYc", "a(|X|)b(||Y)c"),
            ("abc", "aXc", "abc", "a(b|X|b)c"),
            ("abc", "Xbc", "abY", "(a|X|a)b(c|c|Y)"),
            ("ab", "Xb", "aY", "(ab|Xb|aY)"),
            ("abc", "c", "ab", "(abc|c|ab)"),
            ("abc", "abcX", "abcY", "abc(|X|Y)"),
        ] {
            assert_eq!(show(base, ours, theirs, None), expected, "{base} {ours} {theirs}");
        }
    }

    #[test]
    fn changes_side_by_side_are_divided_if_their_order_is_clear() {
        for (base, ours, theirs, expected) in [
            ("ab", "Xb", "aY", "(a|X|a)(b|b|Y)"),
            ("abc", "Xbc", "ac", "(a|X|a)(b|b|)c"),
            ("ab", "XZb", "aY", "(a|XZ|a)(b|b|Y)"),
            ("ab", "Xb", "aNb", "(a|X|aN)b"),
            ("ab", "aNb", "aY", "a(b|Nb|Y)"),
            ("a", "X", "Y", "(a|X|Y)"),
            ("", "X", "Y", "(|X|Y)"),
            ("abc", "Xc", "aYc", "(ab|X|aY)c"),
        ] {
            assert_eq!(
                show(base, ours, theirs, Some(divide)),
                expected,
                "{base} {ours} {theirs}"
            );
        }
    }

    #[test]
    fn what_stands_between_two_items_is_a_part_of_its_own() {
        for (base, ours, theirs, expected) in [
            ("ab", "Xb", "aNb", "(a|X|a)(||N)b"),
            ("ab", "aNb", "aY", "a(|N|)(b|b|Y)"),
            ("a", "aN", "X", "(a|a|X)(|N|)"),
            ("a", "Na", "X", "(|N|)(a|a|X)"),
            ("a", "aN", "aM", "a(|N|M)"),
            ("ab", "aNb", "X", "(ab|aNb|X)"),
            ("ab", "NM", "aXb", "(ab|NM|aXb)"),
        ] {
            assert_eq!(
                show(base, ours, theirs, Some(divide_fully)),
                expected,
                "{base} {ours} {theirs}"
            );
        }
    }

    #[test]
    fn every_item_is_in_exactly_one_step() {
        let mut numbers = Numbers(3);
        for _ in 0..5000 {
            let mut text = || -> String {
                (0..numbers.below(9))
                    .map(|_| ['a', 'b', 'c', 'd'][numbers.below(4)])
                    .collect()
            };
            let (base, ours, theirs) = (text(), text(), text());
            let (all, our_pairs, their_pairs) = three(&base, &ours, &theirs);
            let mut seen = Three::new(0, 0, 0);
            let mut check = |range: Three<Range<usize>>| {
                assert_eq!(range.clone().map(|range| range.start), seen);
                seen = range.map(|range| range.end);
            };
            for step in steps(all.as_ref().map(Vec::len), &our_pairs, &their_pairs) {
                match step {
                    Step::Same(place) => {
                        let item = all.as_ref().zip(place).map(|(all, place)| all[place]);
                        assert!(item.are_same());
                        check(place.map(|place| place..place + 1));
                    }
                    Step::Gap(gap) => {
                        let divide = if numbers.below(2) == 0 { divide } else { divide_fully };
                        divide(&gap, &our_pairs, &their_pairs).into_iter().for_each(&mut check);
                    }
                }
            }
            assert_eq!(seen, all.as_ref().map(Vec::len));
        }
    }
}
