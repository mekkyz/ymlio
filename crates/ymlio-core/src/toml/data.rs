//! The data of a text without its form, to prove a change.

use super::kind_of;
use crate::path::{Path, Position, Step};
use crate::tree::{Kind, NodeId, Tree};
use std::collections::BTreeMap;

/// The order of keys means nothing in TOML.
#[derive(Clone, PartialEq, Eq, Debug)]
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
                let name = kind_of(tree.language().unwrap_or_default(), tree.raw(tree.node(id).span));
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

    /// Several blocks of the same name are a list in HCL, and a single one is none.
    pub(super) fn one_block(&mut self, path: &Path) {
        let mut here = self;
        for step in path.steps() {
            let next = match here {
                Data::Map(entries) => step.as_key().and_then(|key| entries.get_mut(key)),
                Data::List(items) => match step.as_position() {
                    Some(Position::At(index)) => items.get_mut(index),
                    _ => None,
                },
                Data::Single(..) => None,
            };
            let Some(next) = next else { return };
            here = next;
        }
        if let Data::List(items) = here
            && items.len() == 1
            && let Some(only) = items.pop()
        {
            *here = only;
        }
    }

    pub(super) fn delete(&mut self, path: &Path) -> bool {
        let Some((around, last)) = path.split_last() else {
            return false;
        };
        let mut here = self;
        for step in around.steps() {
            let next = match here {
                Data::Map(entries) => step.as_key().and_then(|key| entries.get_mut(key)),
                Data::List(items) => match step.as_position() {
                    Some(Position::At(index)) => items.get_mut(index),
                    _ => None,
                },
                Data::Single(..) => None,
            };
            let Some(next) = next else { return false };
            here = next;
        }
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
