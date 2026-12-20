//! Which side is taken at a place, and what happens to the empty lines there that the other side added or removed.

use super::side::{Side, Three};
use super::weave::Place;
use crate::sequence::common;
use std::borrow::Cow;
use std::ops::Range;

/// The side that is taken.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Choice {
    pub(super) side: Side,
    /// All lines and entries with the side that they come from, if not all of them are from the same one.
    pub(super) elements: Option<Vec<(Side, usize)>>,
    /// The other side changed empty lines that have no clear place here.
    pub(super) loses_lines: bool,
}

/// The lines and entries of a piece, divided by the empty lines between them.
struct Runs<'a> {
    /// The places of those that are not empty, with their texts.
    full: Vec<(usize, Cow<'a, str>)>,
    /// The places of the empty lines before each of them and behind the last one.
    empty: Vec<Vec<usize>>,
}

impl<'a> Runs<'a> {
    fn new(place: Place<'_, 'a>, range: Range<usize>) -> Runs<'a> {
        let mut runs = Runs {
            full: Vec::new(),
            empty: vec![Vec::new()],
        };
        for (at, (_, text)) in range.clone().zip(place.normal(range, true)) {
            if !text.is_empty() {
                runs.full.push((at, text));
                runs.empty.push(Vec::new());
            } else if let Some(last) = runs.empty.last_mut() {
                last.push(at);
            }
        }
        runs
    }

    fn texts(&self) -> Vec<&str> {
        self.full.iter().map(|(_, text)| &**text).collect()
    }

    fn number(&self, gap: usize) -> usize {
        self.empty.get(gap).map_or(0, Vec::len)
    }

    /// The gap of the other one that stands for each gap of this one.
    fn gaps_in(&self, other: &Runs, is_at_end: bool) -> Vec<Option<usize>> {
        let (length, other_length) = (self.full.len(), other.full.len());
        if length == other_length {
            return (0..=length).map(Some).collect();
        }
        let pairs = common(&self.texts(), &other.texts());
        let partner = |place: usize| {
            let found = pairs.binary_search_by_key(&place, |(one, _)| *one).ok()?;
            pairs.get(found).map(|(_, two)| *two)
        };
        let gap = |gap: usize| {
            if gap == length && (length > 0 || is_at_end) {
                return Some(other_length);
            }
            if gap == 0 {
                return Some(0);
            }
            partner(gap - 1).map(|place| place + 1).or_else(|| partner(gap))
        };
        (0..=length).map(gap).collect()
    }
}

/// Finds the side that changed something in these elements. `None` if both did, in different ways. The number of empty
/// lines is decided for each gap between two elements.
pub(super) fn choose(places: &Three<Place>, ranges: &Three<Range<usize>>) -> Option<Choice> {
    let normal = |counts_empty: bool| {
        let all = places.zip(ranges.clone());
        all.map(|(place, range)| place.normal(range, counts_empty)).decide()
    };
    if let Some(side) = normal(true) {
        return Some(Choice {
            side,
            elements: None,
            loses_lines: false,
        });
    }
    let side = normal(false)?;
    let is_at_end = places.of(side).region.elements.len() == ranges.as_ref().of(side).end;
    let runs = places.zip(ranges.clone()).map(|(place, range)| Runs::new(place, range));
    let (own, other) = (runs.as_ref().of(side), runs.as_ref().of(side.other()));
    let mut before: Vec<Option<usize>> = vec![None; own.empty.len()];
    let mut loses_lines = false;
    for (gap, target) in runs.base.gaps_in(own, is_at_end).into_iter().enumerate() {
        match target.and_then(|target| before.get_mut(target)) {
            Some(before) => *before = Some(before.unwrap_or(0) + runs.base.number(gap)),
            None => loses_lines |= runs.base.number(gap) > 0,
        }
    }
    // what stands in each gap: the empty lines of this side, or those of the other one
    let mut taken: Vec<(Side, &Vec<usize>)> = own.empty.iter().map(|lines| (side, lines)).collect();
    for (gap, target) in other.gaps_in(own, is_at_end).into_iter().enumerate() {
        let lines = other.empty.get(gap).filter(|lines| !lines.is_empty());
        let Some(target) = target else {
            loses_lines |= lines.is_some();
            continue;
        };
        let (here, old) = (own.number(target), before.get(target).copied().flatten().unwrap_or(0));
        let number = other.number(gap);
        if number == old || number == here {
            continue;
        }
        match taken.get_mut(target) {
            Some(place) if here == old && place.0 == side => *place = (side.other(), other.empty.get(gap)?),
            _ => loses_lines = true,
        }
    }
    let mut elements = Vec::new();
    for (gap, (from, lines)) in taken.into_iter().enumerate() {
        elements.extend(lines.iter().map(|line| (from, *line)));
        elements.extend(own.full.get(gap).map(|(place, _)| (side, *place)));
    }
    Some(Choice {
        side,
        elements: Some(elements),
        loses_lines,
    })
}
