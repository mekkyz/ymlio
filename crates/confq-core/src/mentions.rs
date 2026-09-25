//! Places that name another entry, such as `depends_on: [db]`.

use crate::path::{Path, Step};
use crate::suggest::path_of;
use crate::tree::{NodeId, Tree};

/// The keys that take the name of an entry in a map with this name.
fn users(around: Option<&str>) -> &'static [&'static str] {
    match around {
        Some("networks") => &["networks"],
        Some("volumes") => &["volumes"],
        _ => &["depends_on", "needs", "extends"],
    }
}

/// The key above an entry, such as `services` for `services.db`.
pub(crate) fn key_around(path: &Path) -> Option<&str> {
    path.steps().iter().rev().nth(1)?.as_key()
}

pub(crate) fn is_key(tree: &Tree, id: NodeId) -> bool {
    let map = tree.parent(id);
    map.is_some_and(|map| tree.entries(map).any(|(key, _)| key == id))
}

/// True for the value of `name`, which is never a password.
pub(crate) fn is_name_of(tree: &Tree, id: NodeId) -> bool {
    path_of(tree, id).steps().last().and_then(Step::as_key) == Some("name")
}

/// True only where a program looks for the name of an entry. Any other value with the same text could be a password.
pub(crate) fn names_entry(tree: &Tree, id: NodeId, around: Option<&str>) -> bool {
    let path = path_of(tree, id);
    let step = |number: usize| path.steps().iter().rev().nth(number);
    let is_item = |number: usize| matches!(step(number), Some(Step::Index(_)));
    let key = |number: usize| step(number).and_then(Step::as_key);
    let is_user = |number: usize| key(number).is_some_and(|key| users(around).contains(&key));
    if is_key(tree, id) {
        // the maps at the top are the networks and volumes themselves
        return is_user(1) && path.steps().len() > 2;
    }
    if is_item(0) {
        return is_user(1);
    }
    match key(0) {
        Some("needs" | "extends") => is_user(0),
        Some("job") => is_item(1) && key(2) == Some("needs") && is_user(2),
        Some("service") => key(1) == Some("extends") && is_user(1),
        Some("source") => is_item(1) && key(2) == Some("volumes") && is_user(2),
        _ => false,
    }
}
