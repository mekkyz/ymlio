//! Notes about what a new value does besides what was asked for.

use super::{Moves, ReadAs};
use crate::change::{Action, Change};
use crate::entries::Places;
use crate::find::plural;
use crate::problem::Note;
use crate::program::PROGRAM;
use crate::text::Span;
use crate::tree::{Kind, NodeId, Tree};
use crate::write::{is_json, parse_plain};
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
pub(super) fn quoted_merge_key(places: &Places, around: Option<NodeId>) -> Note {
    Note {
        place: around.map(|map| places.tree.place_of(map)),
        ..Note::new(about_quotes(places))
    }
}

fn about_quotes(places: &Places) -> String {
    if is_json(places) {
        "the new key \"<<\" takes in nothing, because JSON has no merge keys".into()
    } else {
        format!("the new key \"<<\" has quotes, so it takes in nothing, '{PROGRAM} edit' can write << without them")
    }
}

/// The keys `<<` that are no merge keys, in the order of the text. True for one that a patch has added.
pub(crate) struct QuotedKeys(Vec<bool>);

impl QuotedKeys {
    pub(crate) fn of(tree: &Tree) -> QuotedKeys {
        QuotedKeys(quoted_keys(tree).map(|_| false).collect())
    }

    pub(crate) fn has_new(&self) -> bool {
        self.0.contains(&true)
    }

    /// Follows one operation. A copy or a move brings only what was there.
    pub(crate) fn follow(&mut self, before: &Tree, after: &Tree, changes: &[Change], brings_new: bool) {
        let is_gone = |change: &&Change| !matches!(change.action, Action::Add(_));
        let is_here = |change: &&Change| !matches!(change.action, Action::Delete);
        let gone: Vec<_> = changes.iter().filter(is_gone).map(|one| span_of(before, one)).collect();
        let here: Vec<_> = changes.iter().filter(is_here).map(|one| span_of(after, one)).collect();
        let is_in = |tree: &Tree, spans: &[Option<Span>], key: NodeId| {
            let mut spans = spans.iter().flatten();
            spans.any(|span| span.contains(tree.node(key).span))
        };
        let old = quoted_keys(before).zip(self.0.drain(..));
        let (moved, stay): (Vec<_>, Vec<_>) = old.partition(|((_, key), _)| is_in(before, &gone, *key));
        let [mut moved, mut stay] = [moved, stay].map(|keys| keys.into_iter().map(|(_, is_new)| is_new));
        // a merge key gets quotes there
        let is_named = |change: &Change| {
            let last = change.path.split_last();
            matches!(change.action, Action::Add(_)) && last.is_some_and(|(_, step)| step.as_key() == Some("<<"))
        };
        let makes_key = changes.iter().any(is_named);
        let is_new = |(_, key)| match is_in(after, &here, key) {
            true => brings_new || moved.next().unwrap_or(makes_key),
            false => stay.next().unwrap_or(false),
        };
        self.0 = quoted_keys(after).map(is_new).collect();
    }

    pub(crate) fn notes(&self, after: &Tree, moves: &Moves) -> Vec<Note> {
        let message = about_quotes(&Places::new(after));
        let new = quoted_keys(after).zip(&self.0).filter(|(_, is_new)| **is_new);
        new.map(|((map, _), _)| Note::new(message.clone()).at(moves.origin(after.node(map).span.start as usize)))
            .collect()
    }
}

/// Each key `<<` that is no merge key, with its map.
fn quoted_keys(tree: &Tree) -> impl Iterator<Item = (NodeId, NodeId)> {
    let maps = tree.roots().flat_map(|root| tree.below(root));
    let keys = maps.flat_map(|map| tree.entries(map).map(move |(key, _)| (map, key)));
    keys.filter(|(_, key)| tree.node(*key).kind == Kind::Scalar && tree.value(*key) == "<<" && !tree.is_merge_key(*key))
}

/// The changed entry, and only its value if that was replaced, because the key stays.
fn span_of(tree: &Tree, change: &Change) -> Option<Span> {
    let found = tree.find(change.document, &change.path).ok()?;
    let value = tree.node(found.value).outer();
    let key = found.key.filter(|_| !matches!(change.action, Action::Replace(_)));
    let start = key.map_or(value.start, |key| tree.node(key).outer().start);
    Some(Span { start, ..value })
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
