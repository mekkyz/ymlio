//! Notes about what a new value does besides what was asked for.

use super::ReadAs;
use crate::entries::Places;
use crate::find::plural;
use crate::problem::Note;
use crate::tree::{Kind, NodeId};
use crate::write::parse_plain;

/// A single value such as `{{ name }}` or `null` in place of a whole map or list can be a mistake.
pub(super) fn replaced_note(places: &Places, old: NodeId, value: &str, read_as: ReadAs) -> Option<Note> {
    let node = places.node(old);
    let count = places.entries(old).len();
    if read_as != ReadAs::LikeBefore || !node.is_collection() || count == 0 || places.tree.bare_action(old).is_some() {
        return None;
    }
    let tree = parse_plain(value);
    let root = tree.first_root()?;
    if tree.node(root).is_collection() && tree.bare_action(root).is_none() {
        return None;
    }
    let what = match node.kind {
        Kind::Map => format!("a map with {}", plural(count, "key")),
        _ => format!("a list with {}", plural(count, "item")),
    };
    Some(Note::new(format!("this was {what}, all of it is replaced")))
}

/// Whoever adds `<<` most likely wants a merge key, and a new key with this name gets quotes.
pub(crate) fn quoted_merge_key(places: &Places, around: Option<NodeId>) -> Note {
    let message = "the new key \"<<\" has quotes, so it takes in nothing, 'ymlio edit' can write << without them";
    Note {
        place: around.map(|map| places.tree.place_of(map)),
        ..Note::new(message)
    }
}
