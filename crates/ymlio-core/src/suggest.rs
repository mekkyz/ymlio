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

/// The known name that somebody probably meant with a new one: two letters are swapped, or one letter is missing, too many
/// or wrong. Names that differ in a number or in their last letter only, such as `web2` and `ports`, are often meant as
/// they are. `Image` next to `image` counts as a mistake.
///
/// ```
/// use ymlio_core::suggest::typing_mistake;
///
/// assert_eq!(typing_mistake("imgae", ["name", "image"]), Some("image"));
/// assert_eq!(typing_mistake("image", ["name", "imagePullPolicy"]), None);
/// assert_eq!(typing_mistake("web2", ["web1"]), None);
/// ```
pub fn typing_mistake<'name>(new: &str, known: impl IntoIterator<Item = &'name str>) -> Option<&'name str> {
    let letters: Vec<char> = new.chars().collect();
    let lower = new.to_lowercase();
    known.into_iter().find(|name| {
        if name.to_lowercase() == lower {
            return *name != new;
        }
        let other: Vec<char> = name.chars().collect();
        is_one_slip(&letters, &other)
    })
}

/// True if one slip of a finger in the middle of a word makes the one of the other.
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

/// The same path in the form of ymlio, if it is written as for yq, jq, JSONPath or a folder. `None` for everything else.
///
/// ```
/// use ymlio_core::suggest::from_other_tools;
///
/// for typed in [".services.web.ports[0]", "$.services.web.ports[0]", "services[\"web\"].ports[0]", "services/web/ports/0"] {
///     assert_eq!(from_other_tools(typed).unwrap().to_string(), "services.web.ports[0]");
/// }
/// assert_eq!(from_other_tools("services.web"), None);
/// ```
pub fn from_other_tools(typed: &str) -> Option<Path> {
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let step = |text: &str| match text.parse() {
        Ok(index) if is_number(text) => Step::Index(index),
        _ => Step::Key(text.to_string()),
    };
    if typed.contains('/') {
        let parts: Vec<&str> = typed.trim_end_matches('/').split('/').collect();
        let is_folder = parts.len() > 1
            && parts
                .iter()
                .all(|part| !part.is_empty() && !part.contains(['.', '[', '"']));
        return is_folder.then(|| parts.into_iter().map(step).collect());
    }
    let body = typed.strip_prefix('$').unwrap_or(typed);
    let mut rest = body;
    let (mut steps, mut is_other) = (Vec::new(), body.len() < typed.len() || body.starts_with('.'));
    while !rest.is_empty() {
        rest = rest.strip_prefix('.').unwrap_or(rest);
        if let Some(inside) = rest.strip_prefix('[') {
            let quote = inside.chars().next().filter(|quote| matches!(quote, '"' | '\''));
            let (text, after) = match quote {
                Some(quote) => inside.get(1..)?.split_once(&format!("{quote}]"))?,
                None => inside.split_once(']').filter(|(number, _)| is_number(number))?,
            };
            is_other |= quote.is_some();
            steps.push(if quote.is_some() {
                Step::Key(text.into())
            } else {
                step(text)
            });
            rest = after;
            continue;
        }
        let (key, after) = rest.split_at(rest.find(['.', '[']).unwrap_or(rest.len()));
        if key.is_empty() || key.contains(['"', '\'', '*', '|', '(']) {
            return None;
        }
        steps.push(Step::Key(key.into()));
        rest = after;
    }
    (is_other && !steps.is_empty()).then(|| steps.into_iter().collect())
}

fn as_pointer(path: &Path) -> Path {
    let pointer = |step: &Step| match step {
        Step::Key(key) | Step::Pointer(key) => Step::Pointer(key.clone()),
        Step::Index(index) => Step::Pointer(index.to_string()),
        Step::NewItem => Step::Pointer("-".into()),
    };
    path.steps().iter().map(pointer).collect()
}

/// The same path somewhere further down: first those that need no repair, then those with the fewest steps.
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

/// The way from the root to a value.
pub(crate) fn path_of(tree: &Tree, mut id: NodeId) -> Path {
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
fn repair(tree: &Tree, mut here: NodeId, wrong: &[Step]) -> Option<Vec<Step>> {
    let mut steps = Vec::new();
    for (depth, step) in wrong.iter().enumerate() {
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
