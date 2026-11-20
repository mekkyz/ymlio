//! The data of a text without its form, to prove a change.

use super::kind_of;
use crate::path::{Path, Position, Step};
use crate::tree::{Kind, NodeId, Tree};
use std::collections::BTreeMap;

/// The order of keys means nothing in TOML.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum Data {
    Map(BTreeMap<String, Data>),
    List(Vec<Data>),
    /// The type counts too, because `"1"` is not `1`.
    Single(&'static str, String),
}

impl Data {
    pub(super) fn of(tree: &Tree, id: NodeId) -> Data {
        match tree.node(id).kind {
            Kind::Map => {
                let entry = |(key, value)| (tree.value(key).into_owned(), Data::of(tree, value));
                Data::Map(tree.entries(id).map(entry).collect())
            }
            Kind::List => Data::List(tree.children(id).map(|item| Data::of(tree, item)).collect()),
            Kind::Scalar | Kind::Alias => {
                let name = kind_of(tree.dialect().unwrap_or_default(), tree.raw(tree.node(id).span));
                Data::Single(name, tree.value(id).into_owned())
            }
        }
    }

    /// Everything that is counted for the proof.
    pub(super) fn count(&self) -> usize {
        1 + match self {
            Data::Map(entries) => entries.values().map(|value| 1 + value.count()).sum(),
            Data::List(items) => items.iter().map(Data::count).sum(),
            Data::Single(..) => 0,
        }
    }

    /// Sets a value and adds what is missing around it. False if the path does not fit.
    pub(super) fn set(&mut self, path: &Path, value: Data) -> bool {
        let mut here = self;
        let mut steps = path.steps().iter().peekable();
        while let Some(step) = steps.next() {
            let is_list_next = steps
                .peek()
                .is_some_and(|next| matches!(next, Step::Index(_) | Step::NewItem));
            let empty = if is_list_next {
                Data::List(Vec::new())
            } else {
                Data::Map(BTreeMap::new())
            };
            here = match here {
                Data::Map(entries) => {
                    let Some(key) = step.as_key() else { return false };
                    entries.entry(key.to_string()).or_insert(empty)
                }
                Data::List(items) => {
                    let index = match step.as_position() {
                        Some(Position::At(index)) => index,
                        Some(Position::End) => items.len(),
                        None => return false,
                    };
                    if index == items.len() {
                        items.push(empty);
                    }
                    let Some(item) = items.get_mut(index) else { return false };
                    item
                }
                Data::Single(..) => return false,
            };
        }
        *here = value;
        true
    }

    /// The value at a path, to change what is in it.
    fn inside(&mut self, path: &Path) -> Option<&mut Data> {
        let mut here = self;
        for step in path.steps() {
            here = match here {
                Data::Map(entries) => step.as_key().and_then(|key| entries.get_mut(key))?,
                Data::List(items) => match step.as_position() {
                    Some(Position::At(index)) => items.get_mut(index)?,
                    _ => return None,
                },
                Data::Single(..) => return None,
            };
        }
        Some(here)
    }

    pub(super) fn rename(&mut self, path: &Path, name: &str) -> bool {
        let found = path
            .split_last()
            .and_then(|(around, last)| Some((self.inside(&around)?, last)));
        let Some((Data::Map(entries), last)) = found else {
            return false;
        };
        let value = last.as_key().and_then(|key| entries.remove(key));
        value.is_some_and(|value| entries.insert(name.to_string(), value).is_none())
    }

    /// Puts the items of a list in a new order, given by their old indexes. A map stays as it is.
    pub(super) fn reorder(&mut self, path: &Path, order: &[usize]) {
        if let Some(Data::List(items)) = self.inside(path) {
            *items = order.iter().filter_map(|index| items.get(*index).cloned()).collect();
        }
    }

    /// Adds an item in front of another one.
    pub(super) fn insert(&mut self, list: &Path, index: usize, value: Data) -> bool {
        match self.inside(list) {
            Some(Data::List(items)) if index <= items.len() => {
                items.insert(index, value);
                true
            }
            _ => false,
        }
    }

    /// Several blocks of the same name are a list in HCL, and a single one is none.
    pub(super) fn one_block(&mut self, path: &Path) {
        let Some(here) = self.inside(path) else { return };
        if let Data::List(items) = here
            && items.len() == 1
            && let Some(only) = items.pop()
        {
            *here = only;
        }
    }

    /// The other way round, before a second block comes.
    pub(super) fn several_blocks(&mut self, path: &Path) {
        let Some(here) = self.inside(path) else { return };
        if matches!(here, Data::Map(_)) {
            let only = std::mem::replace(here, Data::List(Vec::new()));
            *here = Data::List(vec![only]);
        }
    }

    pub(super) fn delete(&mut self, path: &Path) -> bool {
        let Some((around, last)) = path.split_last() else {
            return false;
        };
        let Some(here) = self.inside(&around) else { return false };
        match (here, last.as_position()) {
            (Data::Map(entries), _) => last.as_key().is_some_and(|key| entries.remove(key).is_some()),
            (Data::List(items), Some(Position::At(index))) if index < items.len() => {
                items.remove(index);
                true
            }
            _ => false,
        }
    }
}
