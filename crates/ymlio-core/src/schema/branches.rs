//! Which part of `anyOf` and `oneOf` people probably meant if none fits.

use super::checker::{Checker, Found, Mistake, Outcome};
use super::rules::Type;
use crate::suggest::closest;
use crate::tree::{Kind, NodeId, Tree};
use std::cmp::Reverse;

/// First the parts for the right type, then the one that knows the most keys.
pub(super) fn nearest(checker: &Checker, node: NodeId, parts: Vec<Outcome>) -> Outcome {
    let tree = checker.tree;
    let types = other_types(node, &parts);
    let parts: Vec<Outcome> = match parts.iter().any(|part| is_for_type(tree, node, part)) {
        true => parts.into_iter().filter(|part| is_for_type(tree, node, part)).collect(),
        false if !types.is_empty() => return Outcome::only(node, Mistake::WrongType(types)),
        false => parts,
    };
    // such as a number or the text ${{ ... }}
    let has_only_other_form =
        |part: &Outcome| matches!(part.found.as_slice(), [found] if found.mistake == Mistake::WrongForm);
    if !types.is_empty() && parts.iter().all(has_only_other_form) {
        return Outcome::only(node, Mistake::WrongType(types));
    }
    if let Some(values) = only_values(node, &parts) {
        return Outcome::only(node, Mistake::WrongValue(values));
    }
    let (parts, wrong_words) = with_fewest_wrong_words(tree, node, parts);
    // an if and its else can both have the key
    let is_twice = |found: &Found| is_wrong_word(tree, node, found) && stands_twice(tree, node, found.node);
    if tree.is_template() && parts.iter().any(|part| part.found.iter().any(is_twice)) {
        return Outcome::unknown();
    }
    if !wrong_words.found.is_empty() {
        return wrong_words;
    }
    if parts.iter().any(|part| part.has_open_word) {
        return Outcome::unknown();
    }
    let mut parts = parts;
    let nearest = (0..parts.len()).min_by_key(|index| parts.get(*index).map(|part| distance(checker, node, part)));
    nearest.map(|index| parts.swap_remove(index)).unwrap_or_default()
}

/// What is wrong with the value itself, and not with something in it.
fn own(node: NodeId, part: &Outcome) -> impl Iterator<Item = &Mistake> {
    let own = part.found.iter().filter(move |found| found.node == node);
    own.map(|found| &found.mistake)
}

fn is_for_type(tree: &Tree, node: NodeId, part: &Outcome) -> bool {
    let is_collection = tree.node(node).is_collection();
    let is_other = |mistake: &Mistake| match mistake {
        Mistake::WrongType(_) | Mistake::Forbidden => true,
        // a list of words is not for a map
        Mistake::WrongValue(allowed) => is_collection && allowed.iter().all(Option::is_some),
        _ => false,
    };
    !own(node, part).any(is_other)
}

fn other_types(node: NodeId, parts: &[Outcome]) -> Vec<Type> {
    let mut types: Vec<Type> = Vec::new();
    for mistake in parts.iter().flat_map(|part| own(node, part)) {
        if let Mistake::WrongType(wanted) = mistake {
            let new: Vec<Type> = wanted.iter().filter(|one| !types.contains(one)).copied().collect();
            types.extend(new);
        }
    }
    types
}

/// The values of all parts if nothing but the value is wrong in each of them.
fn only_values(node: NodeId, parts: &[Outcome]) -> Option<Vec<Option<String>>> {
    let mut values = Vec::new();
    for part in parts {
        match part.found.as_slice() {
            [
                Found {
                    node: found,
                    mistake: Mistake::WrongValue(allowed),
                    ..
                },
            ] if *found == node => {
                values.extend(allowed.iter().cloned());
            }
            _ => return None,
        }
    }
    (!values.is_empty()).then_some(values)
}

/// A word such as `kind: Service` says which part is meant. If it is wrong in all of them, nothing else is worth saying.
fn with_fewest_wrong_words(tree: &Tree, node: NodeId, mut parts: Vec<Outcome>) -> (Vec<Outcome>, Outcome) {
    let is_word = |found: &&Found| is_wrong_word(tree, node, found);
    let count = |part: &Outcome| part.found.iter().filter(is_word).count();
    let fewest = parts.iter().map(count).min().unwrap_or_default();
    parts.retain(|part| count(part) == fewest);
    let mut wrong = Outcome::unknown();
    let first = parts
        .first()
        .into_iter()
        .flat_map(|part| part.found.iter().filter(is_word));
    for Found { node: word, .. } in first {
        let in_part = |part: &Outcome| {
            part.found.iter().find_map(|found| match &found.mistake {
                Mistake::WrongValue(allowed) if found.node == *word => Some(allowed.clone()),
                _ => None,
            })
        };
        if let Some(allowed) = parts.iter().map(in_part).collect::<Option<Vec<_>>>() {
            let mut all = allowed.concat();
            all.sort();
            all.dedup();
            wrong.found.push(Found {
                node: *word,
                mistake: Mistake::WrongValue(all),
            });
        }
    }
    (parts, wrong)
}

fn is_wrong_word(tree: &Tree, map: NodeId, found: &Found) -> bool {
    let is_single = tree.node(found.node).kind == Kind::Scalar;
    is_single && tree.parent(found.node) == Some(map) && matches!(found.mistake, Mistake::WrongValue(_))
}

fn stands_twice(tree: &Tree, map: NodeId, value: NodeId) -> bool {
    let name = tree
        .entries(map)
        .find(|(_, other)| *other == value)
        .map(|(key, _)| tree.value(key));
    tree.entries(map)
        .filter(|(key, _)| Some(tree.value(*key)) == name)
        .count()
        > 1
}

/// Many known keys, few mistakes. A key with a typing mistake is nearly known.
fn distance(checker: &Checker, node: NodeId, part: &Outcome) -> (Reverse<usize>, usize) {
    let (mut unknown, mut misspelled) = (0, 0);
    for found in &part.found {
        let Mistake::UnknownKey(key, schemas) = &found.mistake else {
            continue;
        };
        if checker.tree.parent(found.node) == Some(node) {
            let names = checker.names(schemas);
            unknown += 1;
            misspelled += usize::from(closest(key, names.iter().map(String::as_str)).is_some());
        }
    }
    let known = part.seen.keys.len().saturating_sub(unknown);
    (Reverse(known + misspelled), part.found.len())
}
