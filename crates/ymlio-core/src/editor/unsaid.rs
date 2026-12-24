//! Notes about what a new value does besides what was asked for.

use super::ReadAs;
use crate::entries::Places;
use crate::find::plural;
use crate::problem::Note;
use crate::tree::{Kind, NodeId, Tree};
use crate::write::parse_plain;
use std::collections::{HashMap, HashSet};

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
    let now = circles(after);
    if now.is_empty() {
        return Vec::new();
    }
    let known: HashSet<_> = circles(before)
        .into_iter()
        .map(|(_, target)| name_of(before, target))
        .collect();
    let mut places = HashMap::new();
    for id in before.roots().flat_map(|root| before.below(root)) {
        if before.anchor(id).is_some() {
            let here = before.place(before.node(id).outer().start);
            // the same name twice says nothing about the place
            let place = places.entry(name_of(before, id)).or_insert(Some(here));
            *place = place.filter(|place| *place == here);
        }
    }
    let new = now
        .into_iter()
        .filter(|(_, target)| !known.contains(&name_of(after, *target)));
    let note = |(alias, target)| {
        let name = name_of(after, target);
        let ((_, inside), (_, path)) = (after.locate_value(alias), after.locate_value(target));
        let message = format!(
            "{} contains itself now, because {inside} is *{}, and many programs cannot read that",
            path.name(),
            name.1
        );
        Note {
            place: places.get(&name).copied().flatten(),
            ..Note::new(message)
        }
    };
    new.map(note).collect()
}

/// An anchor keeps its name if its entry moves, and counts for one document.
fn name_of<'t>(tree: &Tree<'t>, id: NodeId) -> (u32, &'t str) {
    (tree.node(id).document, tree.anchor(id).unwrap_or_default())
}

/// Each map or list with an alias of itself inside, after the first such alias.
fn circles(tree: &Tree) -> Vec<(NodeId, NodeId)> {
    let aliases = tree.roots().flat_map(|root| tree.aliases_below(root));
    let targets = aliases.filter_map(|alias| Some((alias, tree.anchors().target(alias)?)));
    let is_inside = |(alias, target): &(NodeId, NodeId)| {
        let outer = tree.node(*target).outer();
        outer.contains(tree.node(*alias).span)
    };
    let mut seen = HashSet::new();
    let first = targets.filter(is_inside).filter(|(_, target)| seen.insert(*target));
    first.collect()
}
