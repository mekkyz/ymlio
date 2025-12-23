//! Suggestions for wrong names and paths.

use crate::address::Address;
use crate::path::{Path, Step, Typed};
use crate::several::Match;
use crate::tree::{Kind, NodeId, Style, Tree};
use std::collections::HashSet;

const MOST_SUGGESTIONS: usize = 3;

/// The closest known name, `None` if none is close enough.
pub fn closest<'name>(wrong: &str, known: impl IntoIterator<Item = &'name str>) -> Option<&'name str> {
    let letters = |text: &str| text.chars().flat_map(char::to_lowercase).collect::<Vec<_>>();
    let wrong = letters(wrong);
    let most = match wrong.len() {
        0..=2 => 0,
        3..=5 => 1,
        6..=8 => 2,
        _ => 3,
    };
    let rank = |name: &'name str| {
        let letters = letters(name);
        let is_start = wrong.len() > 2 && letters.starts_with(&wrong);
        match distance(&wrong, &letters, most) {
            Some(steps) => Some((steps, name)),
            None => is_start.then_some((most + 1, name)),
        }
    };
    let ranked = known.into_iter().filter_map(rank);
    ranked.min_by_key(|(steps, _)| *steps).map(|(_, name)| name)
}

/// The known name that a new one probably misspells, also with a colon, an equals sign or a blank behind it.
/// Names that differ only in a digit or the last letter do not count.
pub fn typing_mistake<'name>(new: &str, known: impl IntoIterator<Item = &'name str>) -> Option<&'name str> {
    // a Helm chart has both
    const TWO_KEYS: [&str; 2] = ["apiVersion", "appVersion"];
    let letters: Vec<char> = new.chars().collect();
    let lower = new.to_lowercase();
    let without_marks = new.trim_start().trim_end_matches([':', '=', ' ']);
    known.into_iter().find(|name| {
        if TWO_KEYS.contains(name) && TWO_KEYS.contains(&new) {
            return false;
        }
        if name.to_lowercase() == lower {
            return *name != new;
        }
        if *name == without_marks {
            return true;
        }
        let other: Vec<char> = name.chars().collect();
        is_one_slip(&letters, &other)
    })
}

/// Like [`typing_mistake`], but also `port` for `ports`. Not for new keys, which can differ in the last letter.
pub fn slip<'name>(wrong: &str, known: &[&'name str]) -> Option<&'name str> {
    const SHORTEST: usize = 3;
    let is_longer = |long: &str, short: &str| {
        let mut rest = long.strip_prefix(short).unwrap_or_default().chars();
        short.len() >= SHORTEST && rest.next().is_some_and(char::is_alphabetic) && rest.next().is_none()
    };
    let at_end = || {
        known
            .iter()
            .find(|name| is_longer(name, wrong) || is_longer(wrong, name))
    };
    typing_mistake(wrong, known.iter().copied()).or_else(|| at_end().copied())
}

/// One typo inside the word, not at its end.
fn is_one_slip(new: &[char], known: &[char]) -> bool {
    const SHORTEST: usize = 4;
    let same_start = new.iter().zip(known).take_while(|(one, two)| one == two).count();
    let (rest_new, rest_known) = (
        new.get(same_start..).unwrap_or_default(),
        known.get(same_start..).unwrap_or_default(),
    );
    let same_end = rest_new
        .iter()
        .rev()
        .zip(rest_known.iter().rev())
        .take_while(|(one, two)| one == two)
        .count();
    let without_end = |rest: &[char]| rest.get(..rest.len() - same_end).unwrap_or_default().to_vec();
    let (wrong, right) = (without_end(rest_new), without_end(rest_known));
    let has_digit = wrong.iter().chain(&right).any(|letter| !letter.is_alphabetic());
    if has_digit || known.len() < SHORTEST {
        return false;
    }
    match (wrong.as_slice(), right.as_slice()) {
        ([one, two], [first, second]) => one == second && two == first,
        ([_], [_]) => known.len() > SHORTEST && same_start > 0 && same_end > 0,
        ([_], []) | ([], [_]) => same_start > 0 && same_end > 0,
        _ => false,
    }
}

/// The number of letters to add, remove, replace or swap. `None` if there are more than `most`.
fn distance(one: &[char], two: &[char], most: usize) -> Option<usize> {
    // one step changes at most two letters
    let letters = |word: &[char]| {
        word.iter()
            .fold(0_u64, |all, letter| all | 1 << (u32::from(*letter) % 64))
    };
    let different = (letters(one) ^ letters(two)).count_ones() as usize;
    if one.len().abs_diff(two.len()) > most || different > 2 * most {
        return None;
    }
    // the last two rows of the table
    let mut before: Vec<usize> = Vec::new();
    let mut row: Vec<usize> = (0..=two.len()).collect();
    let at = |row: &[usize], place: usize| row.get(place).copied().unwrap_or(usize::MAX / 2);
    for (number, letter) in one.iter().enumerate() {
        let mut next = vec![number + 1];
        for (place, other) in two.iter().enumerate() {
            let replaced = at(&row, place) + usize::from(letter != other);
            let mut steps = replaced.min(at(&row, place + 1) + 1).min(at(&next, place) + 1);
            let is_swapped =
                number > 0 && place > 0 && one.get(number - 1) == Some(other) && two.get(place - 1) == Some(letter);
            if is_swapped {
                steps = steps.min(at(&before, place - 1) + 1);
            }
            next.push(steps);
        }
        if next.iter().all(|steps| *steps > most) {
            return None;
        }
        before = std::mem::replace(&mut row, next);
    }
    row.last().copied().filter(|steps| *steps <= most)
}

/// Up to three existing paths that a wrong path could mean, the best one first.
pub fn paths(tree: &Tree, document: usize, wrong: &Path) -> Vec<Path> {
    let root = tree.documents().get(document).and_then(|document| document.root);
    let (Some(first), Some(root), Err(_)) = (wrong.steps().first(), root, tree.find(document, wrong)) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    if tree.find(document, &Path::from_iter([first.clone()])).is_err() {
        found = deeper(tree, document, root, wrong);
    }
    if let Some(path) = repair(tree, root, wrong.steps()).map(Path::from_iter)
        && !found.contains(&path)
    {
        found.push(path);
    }
    found.truncate(MOST_SUGGESTIONS);
    if wrong.steps().iter().all(|step| matches!(step, Step::Pointer(_))) {
        found = found.iter().map(as_pointer).collect();
    }
    found
}

/// The same address with the closest key in place of each one that leads nowhere. `None` if no such address leads anywhere.
pub fn closest_address(tree: &Tree, wrong: &Address) -> Option<Address> {
    corrected(tree, wrong, |key, known| closest(key, known.iter().copied()))
}

/// Like [`closest_address`], but only for keys that are a [`typing_mistake`].
pub fn address_without_typing_mistakes(tree: &Tree, wrong: &Address) -> Option<Address> {
    corrected(tree, wrong, |key, known| typing_mistake(key, known.iter().copied()))
}

/// Like [`closest_address`], but only for keys that are a [`slip`].
pub fn address_without_slips(tree: &Tree, wrong: &Address) -> Option<Address> {
    corrected(tree, wrong, slip)
}

/// The same address with a `[*]` that was forgotten, such as `services[*].image` for `services.image`.
pub fn with_forgotten_star(tree: &Tree, wrong: &Address) -> Option<Address> {
    let is_star = |typed: Option<&Typed>| matches!(typed, Some(Typed::Every | Typed::Anywhere));
    let has_only_entries = |id: &NodeId| {
        let is_single = |child: NodeId| tree.node(child).kind == Kind::Scalar && tree.node(child).style != Style::Empty;
        tree.node(*id).kind == Kind::List || !tree.entries(*id).any(|(_, value)| is_single(value))
    };
    if wrong
        .0
        .iter()
        .any(|typed| matches!(typed, Typed::Step(Step::Pointer(_))))
    {
        return None;
    }
    (1..wrong.0.len()).find_map(|at| {
        let (start, rest) = wrong.0.split_at(at);
        if is_star(start.last()) || is_star(rest.first()) {
            return None;
        }
        let start = Address(start.to_vec());
        let rest = Address([&[Typed::Every], rest].concat());
        let around = tree.roots().filter_map(|root| tree.values_below(root, &start).ok());
        let mut around = around
            .flatten()
            .filter_map(|id| tree.resolve(id).ok())
            .filter(has_only_entries);
        around
            .any(|id| tree.values_below(id, &rest).is_ok_and(|found| !found.is_empty()))
            .then(|| start.join(&rest))
    })
}

/// The same condition with all steps below an entry of `path`, such as `[**].containers[*].limits` for `[**].limits`.
pub fn deeper_below_entries(
    tree: &Tree,
    path: &Address,
    condition: &Address,
    is_meant: impl Fn(NodeId) -> bool,
) -> Option<Address> {
    let shared = path.count_shared_stars(condition);
    let (_, key) = condition.split_at_star(shared);
    (shared..=path.count_stars()).rev().find_map(|star| {
        let ways = (0..tree.documents().len()).flat_map(|document| {
            let places = |address| tree.matches(document, address).unwrap_or_default().into_iter();
            let entries: HashSet<Path> = places(path).filter_map(|place| place.entry_path(star)).collect();
            let found = places(condition).filter(|place| place.found.is_some_and(|found| is_meant(found.value)));
            let from_entry = |place: Match| {
                let map = place.entry_path(shared)?;
                let mut entry = map.clone();
                while !entries.contains(&entry) {
                    entry = entry.split_last()?.0;
                }
                map.steps().get(entry.steps().len()..).map(<[Step]>::to_vec)
            };
            found.filter_map(from_entry).collect::<Vec<_>>()
        });
        let way = ways.min_by_key(Vec::len)?;
        let every = |step| match step {
            Step::Index(_) => Typed::Every,
            step => Typed::Step(step),
        };
        let way = Address(way.into_iter().map(every).collect());
        let (entry, _) = path.split_at_star(star);
        Some(entry.join(&way).join(&key))
    })
}

/// Corrects `sepc.paused` in the same way as `wrong` and `right`, such as `sepc.replicas` and `spec.replicas`.
pub fn corrected_alike(address: &Address, wrong: &Address, right: &Address) -> Option<Address> {
    if address == wrong {
        return Some(right.clone());
    }
    let changed = wrong.0.iter().zip(&right.0).rposition(|(one, two)| one != two)?;
    let (before, after) = (wrong.0.get(..=changed)?, right.0.get(..=changed)?);
    let rest = address
        .0
        .strip_prefix(before)
        .filter(|_| wrong.0.len() == right.0.len())?;
    Some(Address(after.iter().chain(rest).cloned().collect()))
}

/// `services[*].image` for `[**].image`. `None` if it leads to other places or to entries that lack the key.
pub fn with_star_for_any_depth(tree: &Tree, address: &Address) -> Option<Address> {
    let places = |address: &Address| {
        let of_document = |document| {
            let found = tree.matches(document, address).unwrap_or_default().into_iter();
            found.map(move |place| (document, place))
        };
        (0..tree.documents().len()).flat_map(of_document).collect::<Vec<_>>()
    };
    let same = |places: &[(usize, Match)]| -> Vec<(usize, Path, bool)> {
        let parts = |(document, place): &(usize, Match)| (*document, place.path.clone(), place.found.is_some());
        places.iter().map(parts).collect()
    };
    let found = places(address);
    let (_, first) = found.first()?;
    let entry = first.entry_path(1)?;
    let (around, _) = entry.split_last()?;
    let (_, key) = address.split_at_star(1);
    let with_star = Address::from(around).join(&Address(vec![Typed::Every])).join(&key);
    (address.count_stars() == 1 && same(&found) == same(&places(&with_star))).then_some(with_star)
}

fn corrected(
    tree: &Tree,
    wrong: &Address,
    similar: impl for<'name> Fn(&str, &[&'name str]) -> Option<&'name str>,
) -> Option<Address> {
    let mut steps: Vec<Typed> = Vec::new();
    let mut here: Vec<NodeId> = tree.roots().collect();
    for typed in &wrong.0 {
        let is_list = |id: &NodeId| tree.resolve(*id).is_ok_and(|id| tree.node(id).kind == Kind::List);
        let is_new_item = *typed == Typed::Step(Step::NewItem) && here.iter().any(is_list);
        if *typed == Typed::Anywhere || is_new_item {
            steps.push(typed.clone());
            continue;
        }
        let is_any_depth = steps.last() == Some(&Typed::Anywhere);
        let follow = |typed: &Typed| {
            let part = if is_any_depth {
                vec![Typed::Anywhere, typed.clone()]
            } else {
                vec![typed.clone()]
            };
            let below = here
                .iter()
                .filter_map(|id| tree.values_below(*id, &Address(part.clone())).ok());
            let mut known = HashSet::new();
            below.flatten().filter(|id| known.insert(*id)).collect::<Vec<_>>()
        };
        let mut next = follow(typed);
        let mut step = typed.clone();
        if next.is_empty()
            && let Typed::Step(Step::Key(key)) = typed
        {
            let maps = here.iter().filter_map(|id| tree.resolve(*id).ok());
            let known: HashSet<String> = if is_any_depth {
                maps.flat_map(|id| tree.below(id))
                    .flat_map(|id| keys(tree, id))
                    .collect()
            } else {
                maps.flat_map(|id| keys(tree, id)).collect()
            };
            let mut known: Vec<&str> = known.iter().map(String::as_str).collect();
            known.sort_unstable();
            step = Typed::Step(Step::Key(similar(key, &known)?.to_string()));
            next = follow(&step);
        }
        if next.is_empty() {
            return None;
        }
        steps.push(step);
        here = next;
    }
    Some(Address(steps)).filter(|address| address != wrong)
}

/// Converts a path written for yq, jq, JSONPath or as a folder, also with `*` as every entry. `None` for anything else.
pub fn from_other_tools(typed: &str) -> Option<Address> {
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let step = |text: &str| match text.parse() {
        _ if text == "*" => Typed::Every,
        Ok(index) if is_number(text) => Typed::Step(Step::Index(index)),
        _ => Typed::Step(Step::Key(text.to_string())),
    };
    let mut depth = 0_usize;
    let mut has_slash = |letter: char| {
        match letter {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0 && letter == '/'
    };
    if typed.contains(&mut has_slash) {
        if typed.contains('[') {
            // a slash would become a part of a key
            return None;
        }
        let parts: Vec<&str> = typed.trim_end_matches('/').split('/').collect();
        let is_folder = parts.len() > 1 && parts.iter().all(|part| !part.is_empty() && !part.contains(['.', '"']));
        return is_folder.then(|| Address(parts.into_iter().map(step).collect()));
    }
    // yq can write a.b as a | .b, and any depth as ..
    let joined = typed.replace(".. | .", "..").replace(" | .", ".");
    let body = joined.strip_prefix('$').unwrap_or(&joined);
    let mut rest = body;
    let (mut steps, mut is_other) = (Vec::new(), body.len() < typed.len() || body.starts_with('.'));
    while !rest.is_empty() {
        if let Some(after) = rest
            .strip_prefix("..")
            .filter(|after| !after.starts_with(['.', '[', '*']))
        {
            is_other = true;
            steps.push(Typed::Anywhere);
            rest = after;
        } else if let Some(after) = rest.strip_prefix('.') {
            is_other |= after.starts_with('[');
            rest = after;
        }
        if let Some(inside) = rest.strip_prefix('[') {
            let quote = inside.chars().next().filter(|quote| matches!(quote, '"' | '\''));
            let (text, after) = match quote {
                Some(quote) => inside.get(1..)?.split_once(&format!("{quote}]"))?,
                None => inside.split_once(']')?,
            };
            is_other |= quote.is_some() || text.is_empty();
            match quote {
                Some(_) => steps.push(Typed::Step(Step::Key(text.into()))),
                None if text.is_empty() => steps.push(Typed::Every),
                None if text == "*" || is_number(text) => steps.push(step(text)),
                // such as [name=web]
                None => steps.extend(format!("[{text}]").parse::<Address>().ok()?.0),
            }
            let without_mark = after.strip_prefix('?');
            is_other |= without_mark.is_some();
            rest = without_mark.unwrap_or(after);
            continue;
        }
        let (key, after) = rest.split_at(rest.find(['.', '[']).unwrap_or(rest.len()));
        // jq has a question mark behind a key that can be missing
        let without_mark = key.strip_suffix('?');
        is_other |= without_mark.is_some();
        let key = without_mark.unwrap_or(key);
        if key.is_empty() || key != "*" && key.contains(['"', '\'', '*', '|', '(']) {
            return None;
        }
        is_other |= key == "*";
        steps.push(if key == "*" {
            Typed::Every
        } else {
            Typed::Step(Step::Key(key.into()))
        });
        rest = after;
    }
    (is_other && !steps.is_empty()).then_some(Address(steps))
}

/// True for an expression of yq, jq or JSONPath that is more than a path.
pub fn needs_language(typed: &str) -> bool {
    ["|", "select(", " // ", "[?", " == ", " = "]
        .iter()
        .any(|part| typed.contains(part))
}

fn as_pointer(path: &Path) -> Path {
    let pointer = |step: &Step| match step {
        Step::Key(key) | Step::Pointer(key) => Step::Pointer(key.clone()),
        Step::Index(index) => Step::Pointer(index.to_string()),
        Step::NewItem => Step::Pointer("-".into()),
    };
    path.steps().iter().map(pointer).collect()
}

/// Finds the path further down. Exact matches come first, then short paths.
fn deeper(tree: &Tree, document: usize, root: NodeId, wrong: &Path) -> Vec<Path> {
    const MOST_TRIED: usize = 200;
    let Some(wanted) = wrong.steps().first().and_then(Step::as_key) else {
        return Vec::new();
    };
    let maps = tree
        .below(root)
        .filter(|id| *id != root && tree.node(*id).kind == Kind::Map);
    let entries = maps.flat_map(|map| tree.entries(map));
    let same = entries.filter(|(key, _)| tree.node(*key).kind == Kind::Scalar && tree.value(*key) == wanted);
    let rest = wrong.steps().get(1..).unwrap_or_default();
    let repaired = same
        .take(MOST_TRIED)
        .filter_map(|(_, value)| Some((value, repair(tree, value, rest)?)));
    let mut found: Vec<(bool, Path)> = repaired
        .map(|(value, steps)| {
            let is_changed = steps != rest;
            let before = path_of(tree, value).steps().to_vec();
            (is_changed, before.into_iter().chain(steps).collect())
        })
        .filter(|(_, path)| tree.find(document, path).is_ok())
        .collect();
    found.sort_by_key(|(is_changed, path)| (*is_changed, path.steps().len()));
    found.into_iter().map(|(_, path)| path).collect()
}

pub(crate) fn path_of(tree: &Tree, mut id: NodeId) -> Path {
    let mut steps = Vec::new();
    while let Some(around) = tree.parent(id) {
        let step = match tree.entries(around).find(|(key, value)| *value == id || *key == id) {
            Some((key, _)) => Step::Key(tree.key_name(key).unwrap_or_default().into_owned()),
            None => Step::Index(tree.children(around).position(|item| item == id).unwrap_or_default()),
        };
        steps.push(step);
        id = around;
    }
    steps.into_iter().rev().collect()
}

/// Replaces each wrong step by the closest key or item.
fn repair(tree: &Tree, mut here: NodeId, wrong: &[Step]) -> Option<Vec<Step>> {
    let mut steps = Vec::new();
    for (depth, step) in wrong.iter().enumerate() {
        here = tree.resolve(here).ok()?;
        if *step == Step::NewItem && tree.node(here).kind == Kind::List {
            steps.push(step.clone());
            break;
        }
        if let Ok(found) = tree.child(here, step) {
            steps.push(step.clone());
            here = found.value;
            continue;
        }
        let closest = match (tree.node(here).kind, step) {
            (Kind::Map, Step::Index(index)) => Step::Key(index.to_string()),
            (Kind::Map, _) => {
                let keys = keys(tree, here);
                Step::Key(closest(step.as_key()?, keys.iter().map(String::as_str))?.to_string())
            }
            (Kind::List, _) => item(tree, here, wrong.get(depth..)?)?,
            _ => return None,
        };
        here = tree.child(here, &closest).ok()?.value;
        steps.push(closest);
        // the step was a key of this item
        if let Some(Step::Index(_)) = steps.last()
            && let Ok(found) = tree.child(tree.resolve(here).ok()?, step)
        {
            steps.push(step.clone());
            here = found.value;
        }
    }
    Some(steps)
}

/// Includes the keys from merge keys.
pub(crate) fn keys(tree: &Tree, map: NodeId) -> Vec<String> {
    let mut keys = Vec::new();
    let (mut open, mut visited) = (vec![map], Vec::new());
    while let Some(map) = open.pop() {
        if visited.contains(&map) || visited.len() > 100 {
            continue;
        }
        visited.push(map);
        for (key, value) in tree.entries(map) {
            if tree.is_merge_key(key) {
                open.extend(tree.merged_maps(value));
            } else if let Some(name) = tree.key_name(key) {
                keys.push(name.into_owned());
            }
        }
    }
    keys
}

/// Tries the step as an index, as a name, and last as a key of the first item where the rest of the path fits.
fn item(tree: &Tree, list: NodeId, rest: &[Step]) -> Option<Step> {
    const MOST_TRIED: usize = 100;
    let wanted = rest.first()?.as_key()?;
    if let Ok(index) = wanted.parse() {
        return Some(Step::Index(index));
    }
    let is_named = |item: &NodeId| {
        let Ok(item) = tree.resolve(*item) else { return false };
        let mut entries = tree.entries(item);
        entries.any(|(key, value)| matches!(&*tree.value(key), "name" | "id" | "key") && tree.value(value) == wanted)
    };
    let fits = |item: &NodeId| {
        let follow = |here, step| tree.child(tree.resolve(here).ok()?, step).ok().map(|found| found.value);
        rest.iter().try_fold(*item, follow).is_some()
    };
    let named = tree.children(list).position(|item| is_named(&item));
    let index = named.or_else(|| tree.children(list).take(MOST_TRIED).position(|item| fits(&item)));
    index.map(Step::Index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    #[test]
    fn the_closest_name_is_found_and_nothing_far_away() {
        let names = ["image", "images", "restartPolicy", "port", "PATH", "on", "environment"];
        for (wrong, expected) in [
            ("imgae", Some("image")),
            ("Image", Some("image")),
            ("imagess", Some("images")),
            ("restart-policy", Some("restartPolicy")),
            ("path", Some("PATH")),
            ("prot", Some("port")),
            ("envir", Some("environment")),
            ("no", None),
            ("o", None),
            ("", None),
            ("volumes", None),
        ] {
            assert_eq!(closest(wrong, names), expected, "{wrong}");
        }
    }

    #[test]
    fn only_slips_in_the_middle_of_a_word_are_typing_mistakes() {
        let names = [
            "image",
            "imagePullPolicy",
            "port",
            "ports",
            "web1",
            "cpu",
            "httpPort",
            "restart",
        ];
        for (new, expected) in [
            ("imgae", Some("image")),
            ("iamge", Some("image")),
            ("imge", Some("image")),
            ("imaage", Some("image")),
            ("imuge", Some("image")),
            ("Image", Some("image")),
            ("prot", Some("port")),
            ("httpport", Some("httpPort")),
            ("restrat", Some("restart")),
            ("image:", Some("image")),
            ("cpu =", Some("cpu")),
            (" image ", Some("image")),
            ("host:", None),
            ("image", None),
            ("images", None),
            ("web2", None),
            ("web11", None),
            ("gpu", None),
            ("part", None),
            ("host", None),
            ("imagePull", None),
            ("", None),
        ] {
            let others = names.into_iter().filter(|name| *name != new);
            assert_eq!(typing_mistake(new, others), expected, "{new}");
        }
    }

    #[test]
    fn both_versions_of_a_chart_are_no_typing_mistakes() {
        assert_eq!(typing_mistake("appVersion", ["apiVersion"]), None);
        assert_eq!(typing_mistake("apiVersion", ["appVersion"]), None);
        assert_eq!(typing_mistake("apVersion", ["apiVersion"]), Some("apiVersion"));
    }

    #[test]
    fn a_letter_too_many_at_the_end_is_a_slip() {
        let names = ["ports", "image", "web1", "env", "a"];
        for (wrong, expected) in [
            ("port", Some("ports")),
            ("images", Some("image")),
            ("imgae", Some("image")),
            ("envs", Some("env")),
            ("web12", None),
            ("web", None),
            ("portal", None),
            ("ab", None),
        ] {
            assert_eq!(slip(wrong, &names), expected, "{wrong}");
        }
    }

    #[test]
    fn a_forgotten_star_is_found() {
        let text = "services:\n  web: {image: nginx, build: {args: [{name: a}]}}\n  db:\n\
                    metadata: {name: x, labels: {app: y}}\n---\njobs: {test: {steps: [{run: x}]}}\n";
        let tree = parse(text).valid().unwrap();
        for (wrong, expected) in [
            ("services.image", Some("services[*].image")),
            ("services[*].build.args.name", Some("services[*].build.args[*].name")),
            ("[**].args.name", Some("[**].args[*].name")),
            ("jobs.steps", Some("jobs[*].steps")),
            ("services.args", None),
            ("services[*].args", None),
            ("metadata.app", None),
            ("image", None),
            ("/services/image", None),
        ] {
            let found = with_forgotten_star(&tree, &wrong.parse().unwrap());
            assert_eq!(found.map(|found| found.to_string()).as_deref(), expected, "{wrong}");
        }
    }

    #[test]
    fn distances_count_single_steps() {
        let letters = |text: &str| text.chars().collect::<Vec<_>>();
        for (one, two, expected) in [
            ("", "", Some(0)),
            ("abc", "abc", Some(0)),
            ("abc", "acb", Some(1)),
            ("abc", "ab", Some(1)),
            ("ab", "xab", Some(1)),
            ("abc", "xyz", Some(3)),
            ("kitten", "sitting", Some(3)),
            ("abcdef", "ghijkl", None),
        ] {
            assert_eq!(distance(&letters(one), &letters(two), 4), expected, "{one} {two}");
            assert_eq!(distance(&letters(two), &letters(one), 4), expected, "{two} {one}");
        }
    }

    #[test]
    fn paths_of_other_tools_are_understood() {
        for typed in [
            ".services.web.ports[0]",
            "$.services.web.ports[0]",
            "services[\"web\"].ports[0]",
            "services/web/ports/0",
            ".services.web.ports.[0]",
            ".services | .web.ports[0]",
            "$['services']['web'].ports[0]",
        ] {
            assert_eq!(from_other_tools(typed).unwrap().to_string(), "services.web.ports[0]");
        }
        for (typed, expected) in [
            (".services[].image", "services[*].image"),
            ("services[].image", "services[*].image"),
            ("services.*.image", "services[*].image"),
            ("services/*/image", "services[*].image"),
            (".services[] | .image", "services[*].image"),
            ("$.services[*].image", "services[*].image"),
            (".services.*.ports[]", "services[*].ports[*]"),
            (".[]", "[*]"),
            ("..image", "[**].image"),
            ("$..image", "[**].image"),
            (".. | .image", "[**].image"),
            (".. | .image?", "[**].image"),
            (".services[]?.image?", "services[*].image"),
            (".services?.web", "services.web"),
            ("$.spec..containers[*].image", "spec[**].containers[*].image"),
            (".spec.containers[name=web].image", "spec.containers[name=web].image"),
            ("types[\"@types/node\"]", "types.@types/node"),
            ("jobs.*.steps[uses=a/b@v1].uses", "jobs[*].steps[uses=a/b@v1].uses"),
        ] {
            let found = from_other_tools(typed).map(|address| address.to_string());
            assert_eq!(found.as_deref(), Some(expected), "{typed}");
            assert_eq!(expected.parse::<Address>().ok(), from_other_tools(typed), "{typed}");
        }
        for typed in [
            "services.web",
            "services[0]",
            "services[*].image",
            "[**].image",
            "a[name=b].c",
            ".a | keys",
            "a//b",
            "a/b[0]",
            "/a/b[0]",
            "jobs/build/steps[]/uses",
            "a.steps[]/uses",
            "services[\"side car\"]/image",
            "web-*",
            ".a.web-*",
            ".",
            "$",
            "..",
            "...a",
            ".a[-1]",
            ".a[1:2]",
            ".a[?(@.b)]",
            "a[",
            "",
        ] {
            assert_eq!(from_other_tools(typed), None, "{typed}");
        }
        for typed in [".a | keys", ".[] | select(.b)", ".a // 1", "a[?(@.b)]", ".a = 1"] {
            assert!(needs_language(typed), "{typed}");
        }
        for typed in ["a.b", "https://x.y", "a=b", "a[b=c]"] {
            assert!(!needs_language(typed), "{typed}");
        }
    }

    #[test]
    fn keys_in_an_address_are_repaired() {
        let text =
            "services:\n  web: {image: nginx, restart: always, ports: [80]}\n  db: {image: postgres}\n---\nkind: Job\n";
        let tree = parse(text).valid().unwrap();
        for (wrong, typo, close) in [
            (
                "services[*].restrat",
                Some("services[*].restart"),
                Some("services[*].restart"),
            ),
            (
                "servcies[*].imgae",
                Some("services[*].image"),
                Some("services[*].image"),
            ),
            ("services[*].port", None, Some("services[*].ports")),
            ("[**].imgae", Some("[**].image"), Some("[**].image")),
            (
                "[**].servcies.web",
                Some("[**].services.web"),
                Some("[**].services.web"),
            ),
            ("knid", Some("kind"), Some("kind")),
            ("services[*].labels", None, None),
            ("services[*].ports[*].x", None, None),
            ("services[*].image", None, None),
            ("services[name=web].imgae", None, None),
        ] {
            let wrong: Address = wrong.parse().unwrap();
            let show = |found: Option<Address>| found.map(|found| found.to_string());
            assert_eq!(
                show(address_without_typing_mistakes(&tree, &wrong)).as_deref(),
                typo,
                "{wrong}"
            );
            assert_eq!(show(closest_address(&tree, &wrong)).as_deref(), close, "{wrong}");
        }
    }

    #[test]
    fn paths_are_repaired_or_found_further_down() {
        let text = "x-base: &base {restart: always}\nservices:\n  web: {<<: *base, image: nginx, ports: [80, 443]}\n  \
                    db: {image: postgres}\nspec:\n  containers:\n    - {name: web, args: [a]}\n    - {name: side, env: {A: 1}}\n";
        let tree = parse(text).valid().unwrap();
        for (wrong, expected) in [
            ("web.image", vec!["services.web.image"]),
            ("image", vec!["services.db.image", "services.web.image"]),
            ("servces.web.imgae", vec!["services.web.image"]),
            ("web.imgae", vec!["services.web.image"]),
            ("services.web.restrat", vec!["services.web.restart"]),
            ("services.web.ports.1", vec!["services.web.ports[1]"]),
            ("spec.containers.side.env", vec!["spec.containers[1].env"]),
            ("spec.containers.env.A", vec!["spec.containers[1].env.A"]),
            ("spec.containers.args", vec!["spec.containers[0].args"]),
            ("/services/web/imgae", vec!["/services/web/image"]),
            ("/side/env", vec![]),
            ("services.web.image", vec![]),
            ("services.web.ports[7]", vec![]),
            ("nothing.like.this", vec![]),
            ("", vec![]),
        ] {
            let mut found: Vec<_> = paths(&tree, 0, &wrong.parse().unwrap())
                .iter()
                .map(Path::to_string)
                .collect();
            found.sort();
            assert_eq!(found, expected, "{wrong}");
        }
        let tree = parse("x: {y: {web: {a: 1}}}\nz: {web: {a: 1}}\nv: {web: {aa: 1}}\n");
        let found: Vec<_> = paths(&tree, 0, &"web.a".parse().unwrap())
            .iter()
            .map(Path::to_string)
            .collect();
        assert_eq!(found, ["z.web.a", "x.y.web.a"]);
        let tree = parse("v: {web: {images: 1}}\nx: {y: {web: {image: 1}}}\n");
        let found: Vec<_> = paths(&tree, 0, &"web.image".parse().unwrap())
            .iter()
            .map(Path::to_string)
            .collect();
        assert_eq!(
            found,
            ["x.y.web.image", "v.web.images"],
            "what needs no repair comes first"
        );
        assert!(paths(&tree, 7, &"a".parse().unwrap()).is_empty());
    }
}
