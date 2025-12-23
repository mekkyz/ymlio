//! Where each value of a file stands. Looking for it in its map or list each time would take long in a large file.

use crate::path::{Path, Step};
use crate::tree::{Kind, NodeId, Tree};
use std::cell::RefCell;
use std::collections::HashMap;

/// A key, a value or an item, seen from the map or the list around it.
#[derive(Clone, Copy)]
struct Place {
    /// `None` in a list.
    key: Option<NodeId>,
    index: usize,
    is_last: bool,
}

pub(super) struct Places<'t> {
    tree: &'t Tree<'t>,
    known: RefCell<HashMap<NodeId, Place>>,
}

impl<'t> Places<'t> {
    pub(super) fn new(tree: &'t Tree<'t>) -> Places<'t> {
        Places {
            tree,
            known: RefCell::default(),
        }
    }

    /// `None` for the whole document.
    fn of(&self, node: NodeId) -> Option<Place> {
        let around = self.tree.parent(node)?;
        let mut known = self.known.borrow_mut();
        if !known.contains_key(&node) {
            let is_map = self.tree.node(around).kind == Kind::Map;
            let last = self.tree.children(around).last();
            let mut key = None;
            for (index, child) in self.tree.children(around).enumerate() {
                if is_map && index % 2 == 0 {
                    key = Some(child);
                }
                let is_last = Some(child) == last;
                known.insert(child, Place { key, index, is_last });
            }
        }
        known.get(&node).copied()
    }

    /// The key of a value. An item and a document stand for themselves.
    pub(super) fn start(&self, node: NodeId) -> NodeId {
        self.of(node).and_then(|place| place.key).unwrap_or(node)
    }

    /// True if nothing stands behind this value in its map or list.
    pub(super) fn is_last(&self, node: NodeId) -> bool {
        self.of(node).is_none_or(|place| place.is_last)
    }

    pub(super) fn path(&self, mut node: NodeId) -> Path {
        let mut steps = Vec::new();
        while let (Some(place), Some(around)) = (self.of(node), self.tree.parent(node)) {
            steps.push(match place.key {
                Some(key) => Step::Key(self.tree.value(key).into_owned()),
                None => Step::Index(place.index),
            });
            node = around;
        }
        steps.into_iter().rev().collect()
    }
}
