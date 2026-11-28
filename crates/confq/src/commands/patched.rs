//! The places of a patch in the old file and in the new one, because each operation can move those of the others.

use super::one_file::is_same;
use confq_core::{Action, Change, Path, Step, Tree};

/// A value that a patch changes, or only one of its two places if it adds or removes the value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Patched {
    pub(super) old: Option<Path>,
    pub(super) new: Option<Path>,
    /// True if an item of a list came or went there.
    is_item: bool,
}

struct Operation<'change> {
    action: &'change Action,
    place: Vec<String>,
    /// The position of an item that comes or goes.
    item: Option<usize>,
}

/// Every place stands here once, and only if it is in the old file or in the new one.
pub(super) fn patched(before: &Tree, document: usize, changes: &[Change]) -> Vec<Patched> {
    let operations: Vec<Operation> = changes.iter().map(Operation::of).collect();
    let is_there = |path: &Path| before.find(document, path).is_ok();
    let mut all = Vec::new();
    for (number, operation) in operations.iter().enumerate() {
        let (earlier, rest) = operations.split_at_checked(number).unwrap_or_default();
        let later = rest.get(1..).unwrap_or_default();
        let is_removed = matches!(operation.action, Action::Delete);
        // what a later operation removes or writes over belongs to the entry of that one
        let Some(new) = operation.after_all(later) else {
            continue;
        };
        let (old, is_in_new_value) = operation.before_all(earlier);
        let is_new_item = matches!(operation.action, Action::Add(_)) && operation.item.is_some();
        let is_from_file = |old: &Path| is_there(old) && !is_new_item && !(is_removed && is_in_new_value);
        let one = Patched {
            old: old.filter(is_from_file),
            new: (!is_removed).then_some(new),
            is_item: operation.item.is_some(),
        };
        add(&mut all, one);
    }
    all
}

/// Where the values that come with these changes of a document are in the new file, `None` for one that is not there any more.
pub(super) fn places_after(changes: &[&Change]) -> Vec<Option<Vec<String>>> {
    let operations: Vec<Operation> = changes.iter().map(|change| Operation::of(change)).collect();
    // without an item that comes or goes, no place has moved
    let has_items = operations.iter().any(|operation| operation.item.is_some());
    let place = |(number, operation): (usize, &Operation)| {
        let later = operations.get(number + 1..).filter(|_| has_items).unwrap_or_default();
        operation.after_all(later).map(|path| words_of(&path))
    };
    operations.iter().enumerate().map(place).collect()
}

pub(super) fn words_of(path: &Path) -> Vec<String> {
    path.steps().iter().map(name_of).collect()
}

fn name_of(step: &Step) -> String {
    match step {
        Step::Index(index) => index.to_string(),
        Step::Key(key) | Step::Pointer(key) => key.clone(),
        Step::NewItem => "-".into(),
    }
}

fn around(path: &Path) -> Path {
    path.split_last().map(|(around, _)| around).unwrap_or_default()
}

/// A value that comes to the place of a removed one is a changed one.
fn add(all: &mut Vec<Patched>, mut one: Patched) {
    while let Some(place) = one.new.clone().or(one.old.clone()) {
        let other = all
            .iter_mut()
            .find(|other| other.new.as_ref().or(other.old.as_ref()) == Some(&place));
        let Some(other) = other else {
            all.push(one);
            return;
        };
        if other.new.is_some() == one.new.is_some() {
            return;
        }
        // another item of the list can have moved to this place, then its own one is gone
        let is_near = |old: &Path| *old != place && around(old) == around(&place);
        let moved = if one.new.is_some() { one.old } else { other.old.take() };
        let is_item = one.is_item || other.is_item;
        *other = Patched {
            old: Some(place.clone()),
            new: Some(place.clone()),
            is_item,
        };
        one = Patched {
            old: moved.filter(is_near),
            new: None,
            is_item,
        };
    }
}

impl Patched {
    /// True if a changed value is the same one again. For an item, the whole list has to be as before.
    pub(super) fn is_as_before(&self, document: usize, before: &Tree, after: &Tree) -> bool {
        let is_same_list = |old: &Path, new: &Path| is_same((before, &around(old)), (after, &around(new)), document);
        match (&self.old, &self.new) {
            (Some(old), Some(new)) => {
                is_same((before, old), (after, new), document) && (!self.is_item || is_same_list(old, new))
            }
            // one of several equal items that only changed their places
            (Some(place), None) | (None, Some(place)) => self.is_item && is_same_list(place, place),
            (None, None) => false,
        }
    }
}

impl Operation<'_> {
    fn of(change: &Change) -> Operation<'_> {
        Operation {
            action: &change.action,
            place: words_of(&change.path),
            item: match change.path.steps().last() {
                Some(Step::Index(index)) => Some(*index),
                _ => None,
            },
        }
    }

    /// Where this place is in the new file, `None` if a later operation removes it or writes over it.
    fn after_all(&self, later: &[Operation]) -> Option<Path> {
        let is_removed = matches!(self.action, Action::Delete);
        let mut place = self.place.clone();
        for other in later {
            let is_lost = match other.action {
                Action::Add(_) | Action::Rename(_) | Action::Sort | Action::Move(_) => false,
                Action::Replace(_) => other.is_around(&place),
                Action::Delete => other.is_around(&place) || !is_removed && other.place == place,
            };
            if is_lost {
                return None;
            }
            other.move_items(&mut place, matches!(other.action, Action::Add(_)));
        }
        Some(as_path(place))
    }

    /// Where this place was in the old file, `None` if the patch has made it. True if it is in a value of the patch.
    fn before_all(&self, earlier: &[Operation]) -> (Option<Path>, bool) {
        let mut place = self.place.clone();
        let mut is_in_new_value = false;
        for other in earlier.iter().rev() {
            match other.action {
                Action::Add(_) if other.place == place || other.is_around(&place) => return (None, true),
                Action::Replace(_) => is_in_new_value |= other.is_around(&place),
                _ => {}
            }
            other.move_items(&mut place, matches!(other.action, Action::Delete));
        }
        (Some(as_path(place)), is_in_new_value)
    }

    fn is_around(&self, place: &[String]) -> bool {
        place.len() > self.place.len() && place.starts_with(&self.place)
    }

    /// Moves a place in the same list if there is one item more, or one less.
    fn move_items(&self, place: &mut [String], is_more: bool) {
        let (Some(item), Some((_, list))) = (self.item, self.place.split_last()) else {
            return;
        };
        if !matches!(self.action, Action::Replace(_))
            && place.starts_with(list)
            && let Some(name) = place.get_mut(list.len())
            && let Ok(number) = name.parse::<usize>()
        {
            let moved = match is_more {
                true if number >= item => number + 1,
                false if number > item => number - 1,
                _ => number,
            };
            *name = moved.to_string();
        }
    }
}

pub(super) fn as_path(place: Vec<String>) -> Path {
    place.into_iter().map(Step::Pointer).collect()
}
