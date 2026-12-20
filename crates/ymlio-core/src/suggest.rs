//! "Did you mean": names and paths that are close to a wrong one.

use crate::path::{Path, Step};
use crate::tree::{Kind, NodeId, Tree};

/// More suggestions than this do not help.
const MOST_SUGGESTIONS: usize = 3;

/// The known name that is closest to a wrong one. `None` if no name is close enough to be meant.
///
/// ```
/// use ymlio_core::suggest::closest;
///
/// assert_eq!(closest("imgae", ["name", "image", "images"]), Some("image"));
/// assert_eq!(closest("ports", ["name", "image"]), None);
/// ```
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

/// How many letters must be added, left out, replaced or swapped with their neighbour. `None` if there are more than `most`.
fn distance(one: &[char], two: &[char], most: usize) -> Option<usize> {
    if one.len().abs_diff(two.len()) > most {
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

/// Paths that exist in a document and could be meant by one that does not, the best one first and at most three.
///
/// ```
/// let tree = ymlio_core::parse("services:\n  web: {image: nginx}\n");
/// let paths = ymlio_core::suggest::paths(&tree, 0, &"web.image".parse()?);
/// assert_eq!(paths.first().map(ToString::to_string).as_deref(), Some("services.web.image"));
/// # Ok::<(), ymlio_core::Problem>(())
/// ```
pub fn paths(tree: &Tree, document: usize, wrong: &Path) -> Vec<Path> {
    let (Some(first), false) = (wrong.steps().first(), tree.find(document, wrong).is_ok()) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    if tree.find(document, &Path::from_iter([first.clone()])).is_err() {
        found = deeper(tree, document, wrong);
    }
    if let Some(path) = repair(tree, document, wrong)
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

fn as_pointer(path: &Path) -> Path {
    let pointer = |step: &Step| match step {
        Step::Key(key) | Step::Pointer(key) => Step::Pointer(key.clone()),
        Step::Index(index) => Step::Pointer(index.to_string()),
        Step::NewItem => Step::Pointer("-".into()),
    };
    path.steps().iter().map(pointer).collect()
}

/// The same path somewhere further down, with the fewest steps first.
fn deeper(tree: &Tree, document: usize, wrong: &Path) -> Vec<Path> {
    const MOST_TRIED: usize = 200;
    let root = tree.documents().get(document).and_then(|document| document.root);
    let (Some(root), Some(wanted)) = (root, wrong.steps().first().and_then(Step::as_key)) else {
        return Vec::new();
    };
    let maps = tree
        .below(root)
        .filter(|id| *id != root && tree.node(*id).kind == Kind::Map);
    let entries = maps.flat_map(|map| tree.entries(map));
    let same = entries.filter(|(key, _)| tree.node(*key).kind == Kind::Scalar && tree.value(*key) == wanted);
    let mut found: Vec<Path> = same
        .take(MOST_TRIED)
        .map(|(_, value)| {
            let rest = wrong.steps().iter().skip(1).cloned();
            path_of(tree, value).steps().iter().cloned().chain(rest).collect()
        })
        .filter(|path| tree.find(document, path).is_ok())
        .collect();
    found.sort_by_key(|path| path.steps().len());
    found
}

/// The way from the root to a value.
fn path_of(tree: &Tree, mut id: NodeId) -> Path {
    let mut steps = Vec::new();
    while let Some(around) = tree.parent(id) {
        let step = match tree.entries(around).find(|(key, value)| *value == id || *key == id) {
            Some((key, _)) => Step::Key(tree.value(key).into_owned()),
            None => Step::Index(tree.children(around).position(|item| item == id).unwrap_or_default()),
        };
        steps.push(step);
        id = around;
    }
    steps.into_iter().rev().collect()
}

/// Follows the path and puts the closest key or item in place of each step that leads nowhere.
fn repair(tree: &Tree, document: usize, wrong: &Path) -> Option<Path> {
    let mut steps = Vec::new();
    let mut here = tree.documents().get(document)?.root?;
    for (depth, step) in wrong.steps().iter().enumerate() {
        here = tree.resolve(here).ok()?;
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
            (Kind::List, _) => item(tree, here, wrong.steps().get(depth..)?)?,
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
    Some(steps.into_iter().collect())
}

/// The single keys of a map and of the maps that it takes over.
fn keys(tree: &Tree, map: NodeId) -> Vec<String> {
    let mut keys = Vec::new();
    let (mut open, mut visited) = (vec![map], Vec::new());
    while let Some(map) = open.pop() {
        if visited.contains(&map) || visited.len() > 100 {
            continue;
        }
        visited.push(map);
        for (key, value) in tree.entries(map) {
            if tree.is_merge_key(key) {
                let Ok(value) = tree.resolve(value) else { continue };
                let sources = [value].into_iter().chain(tree.children(value));
                let sources = sources.filter_map(|source| tree.resolve(source).ok());
                open.extend(sources.filter(|source| tree.node(*source).kind == Kind::Map));
            } else if tree.node(key).kind == Kind::Scalar {
                keys.push(tree.value(key).into_owned());
            }
        }
    }
    keys
}

/// The item of a list that a key could mean: its number, its name, or the first item where the whole rest of the path fits.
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
    fn paths_are_repaired_or_found_further_down() {
        let text = "x-base: &base {restart: always}\nservices:\n  web: {<<: *base, image: nginx, ports: [80, 443]}\n  \
                    db: {image: postgres}\nspec:\n  containers:\n    - {name: web, args: [a]}\n    - {name: side, env: {A: 1}}\n";
        let tree = parse(text).valid().unwrap();
        for (wrong, expected) in [
            ("web.image", vec!["services.web.image"]),
            ("image", vec!["services.db.image", "services.web.image"]),
            ("servces.web.imgae", vec!["services.web.image"]),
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
        assert!(paths(&tree, 7, &"a".parse().unwrap()).is_empty());
    }
}
