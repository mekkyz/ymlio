//! The data of a text without its form.

use super::scalar::type_of;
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
                let name = type_of(tree.raw(tree.node(id).span)).map_or("", |found| found.name());
                Data::Single(name, tree.value(id).into_owned())
            }
        }
    }
}
