//! Notes about what a new value does besides what was asked for.

use super::ReadAs;
use crate::entries::Places;
use crate::find::plural;
use crate::problem::Note;
use crate::tree::{Kind, NodeId, Tree};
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

/// Names each map or list that contains itself now, because many programs cannot read that.
pub(super) fn circle_notes(before: &Tree, after: &Tree) -> Vec<Note> {
    let (known, now) = (circles(before), circles(after));
    // an item that is gone moves the others
    if now.len() <= known.len() {
        return Vec::new();
    }
    let known: Vec<_> = known.into_iter().map(|(alias, _)| before.locate_value(alias)).collect();
    let new = now
        .into_iter()
        .map(|(alias, target)| (after.locate_value(alias), target));
    let new = new.filter(|(place, _)| !known.contains(place));
    let note = |((document, alias), target)| {
        let (_, path) = after.locate_value(target);
        let name = after.anchor(target).unwrap_or_default();
        let message = format!(
            "{} contains itself now, because {alias} is *{name}, and many programs cannot read that",
            path.name()
        );
        let old = before.find(document, &path).ok();
        Note {
            place: old.map(|old| before.place_of(old.value)),
            ..Note::new(message)
        }
    };
    new.map(note).collect()
}

/// The aliases inside of their own anchor, each with this anchor.
fn circles(tree: &Tree) -> Vec<(NodeId, NodeId)> {
    let aliases = tree.roots().flat_map(|root| tree.aliases_below(root));
    let targets = aliases.filter_map(|alias| Some((alias, tree.anchors().target(alias)?)));
    let is_inside = |(alias, target): &(NodeId, NodeId)| {
        let outer = tree.node(*target).outer();
        outer.contains(tree.node(*alias).span)
    };
    targets.filter(is_inside).collect()
}
