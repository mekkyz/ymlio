//! Names the maps that no longer get a key through a merge key, because a new key hides it.

use crate::find::plural;
use crate::problem::Note;
use crate::text::{MOST_SHOWN, listed};
use crate::tree::{Kind, NodeId, Tree, Visit};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

const MOST_NOTES: usize = 5;

/// A map with a merge key, and the maps that it takes in.
type Taker = (NodeId, Vec<NodeId>);

/// What one map loses.
#[derive(Default)]
struct Loss {
    /// Such as `image from &base`.
    keys: Vec<String>,
    /// The paths of the new keys.
    hidden_by: Vec<String>,
}

pub(super) fn hidden_notes(before: &Tree, after: &Tree) -> Vec<Note> {
    if before.text() == after.text() || !after.text().contains("<<") {
        return Vec::new();
    }
    let new_takers = takers(after);
    if !can_have_new_key(before, after, &new_takers) {
        return Vec::new();
    }
    let (old_takers, takers) = (takers(before), new_takers);
    let same = same_maps(before, after);
    let same_after: HashMap<NodeId, NodeId> = same.iter().map(|(new, old)| (*old, *new)).collect();
    let mut losses: BTreeMap<(u32, NodeId), Loss> = BTreeMap::new();
    for (name, owners) in new_keys(before, after, &takers, &same) {
        let (old_values, values) = (values_of(before, &old_takers, &name), values_of(after, &takers, &name));
        for (map, _) in &takers {
            let hidden = || {
                let value = *values.get(map)?;
                let owner = after
                    .parent(value)
                    .filter(|owner| owner != map && owners.contains(owner));
                let old_map = owner.and_then(|_| same.get(map))?;
                let old_owner = before.parent(*old_values.get(old_map)?)?;
                let is_still_there = |owner: &NodeId| entry(after, *owner, &name).is_some();
                let is_hidden = same_after.get(&old_owner).is_some_and(is_still_there);
                // whoever changes the merge key or the map itself knows what it gets
                let is_untouched = old_owner != *old_map && merged(before, *old_map).eq(merged(after, *map));
                (is_hidden && is_untouched).then_some((value, old_owner))
            };
            let Some((value, old_owner)) = hidden() else { continue };
            let source = match before.anchor(old_owner) {
                Some(anchor) => format!("&{anchor}"),
                None => format!("the map on line {}", before.place_of(old_owner).line),
            };
            let (_, path) = after.locate_value(value);
            let key = path.steps().last().cloned().into_iter().collect::<crate::Path>();
            let loss = losses.entry((after.node(*map).outer_start, *map)).or_default();
            loss.keys.push(format!("{key} from {source}"));
            loss.hidden_by.push(path.to_string());
        }
    }
    let count = losses.len();
    // a line about one more map is not shorter than its note
    let shown = if count > MOST_NOTES + 1 { MOST_NOTES } else { count };
    let note = |((_, map), loss): (&(u32, NodeId), &Loss)| {
        let message = format!(
            "{} no longer gets {}{}, because the new {} {}",
            after.locate_value(*map).1.name(),
            listed(&loss.keys, MOST_SHOWN),
            // `why` says so too, others take the last merge key first
            if merged(after, *map).nth(1).is_some() {
                " in some programs"
            } else {
                ""
            },
            listed(&loss.hidden_by, MOST_SHOWN),
            if loss.keys.len() == 1 { "hides it" } else { "hide them" },
        );
        let place = same.get(map).map(|old| before.place(start_with_key(before, *old)));
        Note {
            place,
            ..Note::new(message)
        }
    };
    let mut notes: Vec<Note> = losses.iter().take(shown).map(note).collect();
    if shown < count {
        let more = plural(count - shown, "more map");
        notes.push(Note::new(format!("{more} no longer get a key that a new one hides")));
    }
    notes
}

/// The maps with a merge key. Each comes after the maps that it takes in, because an anchor is before its aliases.
fn takers(tree: &Tree) -> Vec<Taker> {
    let mut found = Vec::new();
    for visit in tree.roots().flat_map(|root| tree.walk(root)) {
        let Visit::Leave(map) = visit else { continue };
        let mut values = tree.entries(map).filter(|(key, _)| tree.is_merge_key(*key)).peekable();
        if values.peek().is_some() {
            found.push((map, values.flat_map(|(_, value)| tree.merged_maps(value)).collect()));
        }
    }
    found
}

/// False if the maps that others take in have only their old keys. Then nothing has to be compared.
fn can_have_new_key(before: &Tree, after: &Tree, takers: &[Taker]) -> bool {
    let mut old_maps: HashMap<&str, Vec<NodeId>> = HashMap::new();
    for id in before.roots().flat_map(|root| before.below(root)) {
        if let Some(name) = before.anchor(id) {
            old_maps.entry(name).or_default().push(id);
        }
    }
    let sources: HashSet<NodeId> = takers.iter().flat_map(|(_, sources)| sources).copied().collect();
    sources.into_iter().any(|source| {
        let Some(name) = after.anchor(source) else { return true };
        match old_maps.get(name).map(Vec::as_slice) {
            None => false,
            Some([old]) => {
                let known: HashSet<_> = named(before, *old).map(|(name, _)| name).collect();
                named(after, source).any(|(name, _)| !known.contains(&name))
            }
            Some(_) => true,
        }
    })
}

/// The maps that are at the same place in both texts, the new one first.
fn same_maps(before: &Tree, after: &Tree) -> HashMap<NodeId, NodeId> {
    let documents = before.documents().iter().zip(after.documents());
    let mut open: Vec<_> = documents.filter_map(|(old, new)| old.root.zip(new.root)).collect();
    let mut found = HashMap::new();
    while let Some((old, new)) = open.pop() {
        match (before.node(old).kind, after.node(new).kind) {
            (Kind::Map, Kind::Map) => {
                let values: HashMap<_, _> = named(before, old).collect();
                let both = named(after, new).filter_map(|(name, value)| Some((*values.get(&name)?, value)));
                open.extend(both);
                found.insert(new, old);
            }
            (Kind::List, Kind::List) => open.extend(before.children(old).zip(after.children(new))),
            _ => {}
        }
    }
    found
}

/// The new keys in maps that others take in, each with these maps.
fn new_keys(
    before: &Tree,
    after: &Tree,
    takers: &[Taker],
    same: &HashMap<NodeId, NodeId>,
) -> BTreeMap<String, HashSet<NodeId>> {
    let mut found: BTreeMap<String, HashSet<NodeId>> = BTreeMap::new();
    let sources: HashSet<NodeId> = takers.iter().flat_map(|(_, sources)| sources).copied().collect();
    for source in sources {
        let old = same.get(&source).copied();
        let Some(old) = old.filter(|old| before.anchor(*old) == after.anchor(source)) else {
            continue;
        };
        let known: HashSet<_> = named(before, old).map(|(name, _)| name).collect();
        for (name, _) in named(after, source).filter(|(name, _)| !known.contains(name)) {
            found.entry(name.into_owned()).or_default().insert(source);
        }
    }
    found
}

/// What each map with a merge key has at this key, of its own or from another map.
fn values_of(tree: &Tree, takers: &[Taker], name: &str) -> HashMap<NodeId, NodeId> {
    let mut found: HashMap<NodeId, NodeId> = HashMap::new();
    for (map, sources) in takers {
        let value_in = |map: &NodeId| found.get(map).copied().or_else(|| entry(tree, *map, name));
        if let Some(value) = [map].into_iter().chain(sources).find_map(value_in) {
            found.insert(*map, value);
        }
    }
    found
}

fn entry(tree: &Tree, map: NodeId, name: &str) -> Option<NodeId> {
    tree.entry(map, name).ok()?.map(|(_, value)| value)
}

fn named<'t>(tree: &'t Tree, map: NodeId) -> impl Iterator<Item = (Cow<'t, str>, NodeId)> {
    let entries = tree.entries(map);
    let single = entries.filter(|(key, _)| tree.node(*key).kind == Kind::Scalar);
    single.map(|(key, value)| (tree.value(key), value))
}

/// The values of the merge keys as they are written.
fn merged<'t>(tree: &'t Tree, map: NodeId) -> impl Iterator<Item = &'t str> {
    let entries = tree.entries(map).filter(|(key, _)| tree.is_merge_key(*key));
    entries.map(|(_, value)| tree.raw(tree.node(value).span))
}

fn start_with_key(tree: &Tree, map: NodeId) -> u32 {
    let around = tree.parent(map).into_iter().flat_map(|around| tree.entries(around));
    let key = around.filter(|(_, value)| *value == map).map(|(key, _)| key).next();
    tree.node(key.unwrap_or(map)).outer_start
}
