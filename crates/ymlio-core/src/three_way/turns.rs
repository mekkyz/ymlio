//! The order in which the entries of two sides stand in a merged map, and the entries that are the same one under different
//! names.

use super::align::Slots;
use super::side::{Key, Side, Three};
use super::weave::Unclear;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// What comes next in a merged map. The numbers are the places of the entries in their own side.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Turn {
    /// An entry of our side, with or without a partner.
    Ours(usize),
    /// An entry that only their side has.
    Theirs(usize),
    /// Both sides did something else with the same entries.
    Conflict(Three<Range<usize>>),
}

/// Entries of the base that one side changed, removed or gave a new name, and the other side did something else.
struct Group {
    ranges: Three<Range<usize>>,
    /// The number of entries that both sides took out.
    gone: usize,
    /// One side changed what the other one replaced.
    is_certain: bool,
}

fn join(one: &Range<usize>, two: &Range<usize>) -> Range<usize> {
    one.start.min(two.start)..one.end.max(two.end)
}

fn overlap(one: &Range<usize>, two: &Range<usize>) -> bool {
    one.start.max(two.start) < one.end.min(two.end)
}

/// The place of an entry of the base in a side that does not have it: its new entries there, or an empty range.
fn place_of(slots: &Slots, old: usize) -> Result<Range<usize>, Unclear> {
    let [one, two] = slots.new_at(old);
    if one == two || one.is_empty() {
        Ok(two)
    } else if two.is_empty() {
        Ok(one)
    } else {
        Err(Unclear)
    }
}

/// The entries of the base that are gone on both sides while a new one stands at their place, and those that one side
/// replaced while the other one changed them.
fn groups(
    keys: &Three<Vec<Key>>,
    slots: &Three<Slots>,
    is_changed: impl Fn(Side, usize, usize) -> bool,
) -> Result<Vec<Three<Range<usize>>>, Unclear> {
    let mut groups: Vec<Group> = Vec::new();
    for old in 0..keys.base.len() {
        let kept = |side: Side| slots.as_ref().of(side).kept.get(old).copied().flatten();
        let removed_by = match (kept(Side::Ours), kept(Side::Theirs)) {
            (Some(_), Some(_)) => continue,
            (None, None) => None,
            (Some(place), None) if is_changed(Side::Ours, old, place) => Some(Side::Theirs),
            (None, Some(place)) if is_changed(Side::Theirs, old, place) => Some(Side::Ours),
            _ => continue,
        };
        let range = |side: Side| match kept(side) {
            Some(place) => Ok(place..place + 1),
            None => place_of(slots.as_ref().of(side), old),
        };
        let ranges = Three::new(old..old + 1, range(Side::Ours)?, range(Side::Theirs)?);
        if removed_by.is_some_and(|side| ranges.as_ref().of(side).is_empty()) {
            continue;
        }
        let (gone, is_certain) = (usize::from(removed_by.is_none()), removed_by.is_some());
        match groups.last_mut() {
            Some(last) if overlap(&last.ranges.ours, &ranges.ours) || overlap(&last.ranges.theirs, &ranges.theirs) => {
                last.ranges = last
                    .ranges
                    .as_ref()
                    .zip(ranges.as_ref())
                    .map(|(one, two)| join(one, two));
                last.gone += gone;
                last.is_certain |= is_certain;
            }
            _ => groups.push(Group {
                ranges,
                gone,
                is_certain,
            }),
        }
    }
    let of = |keys: &Vec<Key>, range: &Range<usize>| -> HashSet<Key> {
        keys.get(range.clone()).unwrap_or_default().iter().copied().collect()
    };
    let is_open = |group: &Group| {
        let keys = keys
            .as_ref()
            .zip(group.ranges.as_ref())
            .map(|(keys, range)| of(keys, range));
        let same = keys.ours.intersection(&keys.theirs).count();
        // the same new entries on both sides stand for those that are gone
        group.is_certain || keys.ours != keys.theirs && same < group.gone
    };
    let open: Vec<_> = groups.into_iter().filter(is_open).map(|group| group.ranges).collect();
    let is_in_order = |find: fn(&Three<Range<usize>>) -> &Range<usize>| {
        open.windows(2).all(|pair| match pair {
            [one, two] => find(one).end <= find(two).start,
            _ => true,
        })
    };
    if !is_in_order(|ranges| &ranges.ours) || !is_in_order(|ranges| &ranges.theirs) {
        return Err(Unclear);
    }
    // an entry must not stand in a conflict and outside of it
    let places = keys
        .as_ref()
        .map(|keys| -> HashMap<Key, usize> { keys.iter().enumerate().map(|(place, key)| (*key, place)).collect() });
    for ranges in &open {
        let all = keys.as_ref().zip(ranges.as_ref()).map(|(keys, range)| of(keys, range));
        for key in all.into_iter().flatten() {
            let all = places.as_ref().zip(ranges.as_ref());
            let is_inside = all.map(|(places, range)| places.get(&key).is_none_or(|place| range.contains(place)));
            if is_inside != Three::new(true, true, true) {
                return Err(Unclear);
            }
        }
    }
    Ok(open)
}

/// Puts the entries of both sides into the order of ours. What only their side has stands before the entry that follows
/// it there.
pub(super) fn turns(
    keys: &Three<Vec<Key>>,
    is_changed: impl Fn(Side, usize, usize) -> bool,
) -> Result<Vec<Turn>, Unclear> {
    let slots = Three::new(&keys.base, &keys.ours, &keys.theirs).map(|side| Slots::new(&keys.base, side));
    let groups = groups(keys, &slots, is_changed)?;
    let find =
        |keys: &[Key]| -> HashMap<Key, usize> { keys.iter().enumerate().map(|(place, key)| (*key, place)).collect() };
    let (base, ours) = (find(&keys.base), find(&keys.ours));
    // the place in ours, the place in theirs, and what stands there
    let mut others: Vec<(usize, usize, Turn)> = Vec::new();
    // a new entry stands where the one was that it replaced
    let mut replaced: Vec<Option<usize>> = vec![None; keys.theirs.len()];
    for (old, here) in slots.ours.kept.iter().enumerate() {
        if let (Some(here), Some(None)) = (here, slots.theirs.kept.get(old)) {
            for place in replaced.get_mut(place_of(&slots.theirs, old)?).into_iter().flatten() {
                *place = Some(place.map_or(*here, |known| known.min(*here)));
            }
        }
    }
    let mut open = groups.iter().rev().peekable();
    let mut next = keys.ours.len();
    for (place, key) in keys.theirs.iter().enumerate().rev() {
        while open.next_if(|group| group.theirs.start > place).is_some() {}
        if let Some(group) = open.peek().filter(|group| group.theirs.contains(&place)) {
            next = group.ours.start;
        } else if let Some(here) = ours.get(key) {
            next = *here;
        } else {
            if let Some(old) = base.get(key) {
                next = place_of(&slots.ours, *old)?.start;
            } else if let Some(here) = replaced.get(place).copied().flatten() {
                next = next.min(here);
            }
            others.push((next, place, Turn::Theirs(place)));
        }
    }
    for group in &groups {
        others.push((group.ours.start, group.theirs.start, Turn::Conflict(group.clone())));
    }
    // a conflict without an entry of their side comes before what stands there
    others.sort_by_key(|(ours, theirs, turn)| (*ours, *theirs, matches!(turn, Turn::Theirs(_))));
    let mut others = others.into_iter().peekable();
    let (mut turns, mut place) = (Vec::new(), 0);
    loop {
        let mut behind = place;
        while let Some((at, _, turn)) = others.next_if(|(at, ..)| *at <= place) {
            if at < place {
                return Err(Unclear);
            }
            if let Turn::Conflict(ranges) = &turn {
                behind = behind.max(ranges.ours.end);
            }
            turns.push(turn);
        }
        if behind > place {
            place = behind;
        } else if place < keys.ours.len() {
            turns.push(Turn::Ours(place));
            place += 1;
        } else {
            return Ok(turns);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shows the turns, where the keys in capital letters have another value than in the base.
    fn show(base: &str, ours: &str, theirs: &str) -> String {
        let key = |letter: char| (letter.to_ascii_lowercase() as usize, 0);
        let keys = Three::new(base, ours, theirs).map(|text| text.chars().map(key).collect::<Vec<_>>());
        let letter = |text: &str, place: usize| text.chars().nth(place).unwrap();
        let is_changed = |side: Side, _: usize, place: usize| {
            letter(Three::new(base, ours, theirs).of(side), place).is_ascii_uppercase()
        };
        let Ok(turns) = turns(&keys, is_changed) else {
            return "unclear".into();
        };
        let part = |text: &str, range: Range<usize>| text.get(range).unwrap().to_string();
        let show = |turn: Turn| match turn {
            Turn::Ours(place) => letter(ours, place).to_string(),
            Turn::Theirs(place) => letter(theirs, place).to_string(),
            Turn::Conflict(ranges) => {
                format!(
                    "({}|{}|{})",
                    part(base, ranges.base),
                    part(ours, ranges.ours),
                    part(theirs, ranges.theirs)
                )
            }
        };
        turns.into_iter().map(show).collect()
    }

    #[test]
    fn entries_stand_in_the_order_of_ours() {
        for (base, ours, theirs, expected) in [
            ("abc", "abc", "abc", "abc"),
            ("az", "axz", "ayz", "axyz"),
            ("ab", "ba", "axb", "xba"),
            ("v", "w", "nv", "nwv"),
            ("v", "w", "vn", "wvn"),
            ("v", "vn", "w", "wn"),
            ("v", "nv", "w", "nw"),
            ("akz", "nkz", "mnz", "mnkz"),
            ("vz", "wz", "nvmz", "nwvmz"),
            ("amz", "mzb", "mz", "mzb"),
            ("az", "bz", "bz", "bz"),
            ("az", "bz", "bcz", "bcz"),
        ] {
            // an unchanged entry that ours removed still has its turn
            let found = show(base, ours, theirs);
            let without = |text: &str| text.replace('v', "");
            assert_eq!(without(&found), without(expected), "{base} {ours} {theirs}");
        }
    }

    #[test]
    fn an_entry_that_both_took_out_is_a_conflict_with_the_new_ones_there() {
        for (base, ours, theirs, expected) in [
            ("a", "b", "c", "(a|b|c)"),
            ("az", "z", "bz", "(a||b)z"),
            ("xaz", "xbz", "xz", "x(a|b|)z"),
            ("az", "bz", "Az", "(a|b|A)z"),
            ("az", "z", "Az", "Az"),
            ("abz", "nz", "nmz", "(ab|n|nm)z"),
            ("ambz", "xmz", "ymz", "(a|x|y)mz"),
            ("az", "zb", "cz", "(a||c)zb"),
            ("az", "xz", "za", "axz"),
        ] {
            assert_eq!(show(base, ours, theirs), expected, "{base} {ours} {theirs}");
        }
    }
}
