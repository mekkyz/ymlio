//! Proves a merge from the four texts alone. It shares no code with [`three_way`](crate::three_way), which makes the merge.

mod alike;
mod clean;
mod data;
mod proof;
mod read;
mod tables;

use std::cmp::Ordering;
use std::collections::HashMap;
use std::hash::Hash;
use std::ops::RangeInclusive;

pub use clean::Finding;
pub(crate) use clean::judge;
pub(crate) use proof::prove;

/// Why something is not proved, for people.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Doubt(pub(crate) String);

impl Doubt {
    fn new(reason: impl Into<String>) -> Doubt {
        Doubt(reason.into())
    }

    fn no_data() -> Doubt {
        Doubt::new("it has no data")
    }

    fn other_version() -> Doubt {
        Doubt::new("the line %YAML is another one")
    }

    /// Says which text it is about.
    fn about(self, text: &str) -> Doubt {
        let Doubt(reason) = self;
        Doubt(match reason.strip_prefix("it ") {
            Some(rest) => format!("{text} {rest}"),
            None => format!("in {text}, {reason}"),
        })
    }
}

/// What was found in the base, ours, theirs and the result, or the first doubt with the name of its text.
fn each<T>([base, ours, theirs, result]: [Result<T, Doubt>; 4]) -> Result<[T; 4], Doubt> {
    let named = |found: Result<T, Doubt>, text: &str| found.map_err(|doubt| doubt.about(text));
    Ok([
        named(base, "the base")?,
        named(ours, "ours")?,
        named(theirs, "theirs")?,
        named(result, "the result")?,
    ])
}

/// Who changed an entry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    /// Only our version.
    Ours,
    /// Only their version.
    Theirs,
    /// Both versions in the same way.
    Both,
}

/// An entry that is not as in the base.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Change {
    /// Its address, such as `containers[name=web].image`.
    pub place: String,
    /// Who changed it.
    pub by: Side,
}

/// What a value has to be after the merge. `None` if both sides changed it in different ways.
fn rule<T: PartialEq>(base: T, ours: T, theirs: T) -> Option<T> {
    if ours == base || ours == theirs {
        Some(theirs)
    } else if theirs == base {
        Some(ours)
    } else {
        None
    }
}

/// How often something can be there after a merge. What both sides added or took out counts once or twice.
fn allowed([base, ours, theirs]: [usize; 3]) -> RangeInclusive<usize> {
    let sum = (ours + theirs).saturating_sub(base);
    match (ours.cmp(&base), theirs.cmp(&base)) {
        (Ordering::Greater, Ordering::Greater) => ours.max(theirs)..=sum,
        (Ordering::Less, Ordering::Less) => sum..=ours.min(theirs),
        _ => sum..=sum,
    }
}

/// How often each list has the same thing.
fn count_each<T: Hash + Eq, const COUNT: usize>(lists: [impl Iterator<Item = T>; COUNT]) -> HashMap<T, [usize; COUNT]> {
    let mut counts = HashMap::new();
    for (number, list) in lists.into_iter().enumerate() {
        for one in list {
            let count = counts.entry(one).or_insert([0; COUNT]).get_mut(number);
            count.into_iter().for_each(|count| *count += 1);
        }
    }
    counts
}
