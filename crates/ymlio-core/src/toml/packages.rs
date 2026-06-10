//! What Cargo and the tools of Python mean by the entries for other packages.

use super::rename::means;
use crate::path::{Path, Step};
use crate::problem::Note;
use crate::rename::note_about;
use crate::suggest::path_of;
use crate::tree::{NodeId, Tree};

/// The keys that can stand beside a `version`, in Cargo or in Poetry. `workspace` is not one of them.
const BESIDE_VERSION: [&str; 20] = [
    "features",
    "default-features",
    "optional",
    "package",
    "path",
    "git",
    "branch",
    "tag",
    "rev",
    "registry",
    "public",
    "artifact",
    "target",
    "extras",
    "markers",
    "python",
    "platform",
    "source",
    "allow-prereleases",
    "develop",
];

/// Such as `dev-dependencies`.
pub(super) fn is_for_dependencies(key: &str) -> bool {
    key.ends_with("dependencies")
}

/// True for the path of a package such as `dependencies.serde`.
pub fn is_package(path: &Path) -> bool {
    match path.steps() {
        [.., table, last] => last.as_key().is_some() && table.as_key().is_some_and(is_for_dependencies),
        _ => false,
    }
}

/// True if `serde = "1.0"` can become `serde = { version = "1.0", key = ... }`.
pub(super) fn stands_beside_version(key: &str) -> bool {
    BESIDE_VERSION.contains(&key)
}

/// True for the version of a package, alone or in its table.
fn is_version_of_package(path: &Path) -> bool {
    let table = path.split_last().filter(|(_, last)| last.as_key() == Some("version"));
    is_package(path) || table.is_some_and(|(table, _)| is_package(&table))
}

/// The new version behind the sign that the old one has, such as `=1.3.0`. `None` if there is no sign, or if the new one has its own.
pub fn with_same_sign(path: &Path, old: &str, new: &str) -> Option<String> {
    let is_version = |text: &str| {
        text.starts_with(|first: char| first.is_ascii_digit())
            && text
                .chars()
                .all(|sign| sign.is_ascii_alphanumeric() || matches!(sign, '.' | '-' | '+'))
    };
    let (sign, version) = old.split_at(old.find(|sign: char| sign.is_ascii_digit())?);
    let is_right = matches!(sign.trim(), "=" | "^" | "~" | ">=") && is_version(version) && is_version(new);
    (is_right && is_version_of_package(path)).then(|| format!("{sign}{new}"))
}

/// True for the list of requirements in a `pyproject.toml`, such as `project.dependencies` or `dependency-groups.dev`.
pub(crate) fn has_requirements(path: &Path) -> bool {
    let keys: Vec<&str> = path.steps().iter().filter_map(Step::as_key).collect();
    match keys.as_slice() {
        ["build-system", "requires"] | ["dependency-groups" | "project" | "tool", .., _] => keys
            .iter()
            .any(|key| is_for_dependencies(key) || matches!(*key, "dependency-groups" | "requires")),
        _ => false,
    }
}

/// The name in a requirement of Python, such as `click` in `click[all]>=8.1 ; python_version > "3.9"`.
pub(crate) fn name_in(requirement: &str) -> Option<&str> {
    let text = requirement.trim();
    let is_part = |sign: char| sign.is_ascii_alphanumeric() || matches!(sign, '-' | '_' | '.');
    let (name, rest) = text.split_at(text.find(|sign| !is_part(sign)).unwrap_or(text.len()));
    let rest = rest.trim_start();
    let is_requirement = rest.is_empty() || rest.starts_with(['[', '(', '<', '>', '=', '!', '~', ';', '@']);
    (is_requirement && !name.is_empty()).then_some(name)
}

/// True if a requirement is about this package. `Ruamel_YAML` and `ruamel.yaml` are the same one.
pub(crate) fn is_about(requirement: &str, package: &str) -> bool {
    let letters = |name: &str| -> Vec<String> {
        let parts = name.split(['-', '_', '.']).filter(|part| !part.is_empty());
        parts.map(str::to_ascii_lowercase).collect()
    };
    name_in(requirement).is_some_and(|name| letters(name) == letters(package))
}

/// Where a new name belongs if all names are in order, such as in a sorted `[dependencies]`.
pub(super) fn place_in_order(names: &[&str], new: &str) -> Option<usize> {
    let plain = |name: &str| name.to_string();
    let without_case = |name: &str| name.to_lowercase().replace('_', "-");
    let orders: [&dyn Fn(&str) -> String; 2] = [&plain, &without_case];
    let order = orders
        .into_iter()
        .find(|order| names.is_sorted_by_key(|name| order(name)))?;
    Some(names.partition_point(|name| order(name) <= order(new)))
}

/// Where a new requirement belongs if the list is in order. In any other list, a new item goes to the end.
pub(super) fn place_of_requirement(tree: &Tree, list: NodeId, path: &Path, new: &str) -> Option<usize> {
    let items: Vec<_> = tree.children(list).map(|item| tree.value(item)).collect();
    let names: Vec<&str> = items.iter().map(|item| name_in(item)).collect::<Option<_>>()?;
    let place = place_in_order(&names, name_in(new)?)?;
    (has_requirements(path) && names.len() > 1 && place < names.len()).then_some(place)
}

/// Cargo refuses a file if `[features]` names a package that is gone.
pub(super) fn note_about_features(tree: &Tree, path: &Path, after: &Tree) -> Option<Note> {
    let (_, last) = path.split_last().filter(|_| is_package(path))?;
    let name = last.as_key()?;
    let is_there = |id: NodeId| {
        let is_name = after.parent(id).is_some_and(|map| {
            after
                .entry(map, name)
                .is_ok_and(|entry| entry.is_some_and(|(_, value)| value == id))
        });
        is_name && is_package(&path_of(after, id))
    };
    // it can be in [dev-dependencies] too
    let mut others = after.roots().flat_map(|root| after.below(root));
    if others.any(is_there) {
        return None;
    }
    let is_in_features = |id: NodeId| {
        let path = path_of(tree, id);
        path.steps().first().and_then(Step::as_key) == Some("features")
    };
    note_about((tree, tree), name, |id| is_in_features(id) && means(tree, id, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_version_has_the_sign_of_the_old_one() {
        for (path, old, new, expected) in [
            ("dependencies.a.version", "=1.2.3", "1.3.0", Some("=1.3.0")),
            ("workspace.dependencies.a", "~ 1.2", "1.3.0-rc.1", Some("~ 1.3.0-rc.1")),
            ("dependencies.a.version", "1.2.3", "1.3.0", None),
            ("dependencies.a.version", "=1.2.3", "^1.3.0", None),
            ("dependencies.a.version", ">=1, <2", "1.3.0", None),
            ("dependencies.a.version", ">1.2", "1.3.0", None),
            ("dependencies.a.version", "=1.2.3", "a b", None),
            ("dependencies.a.version", "=", "1", None),
            ("dependencies.a.path", "=1", "2", None),
            ("package.version", "=1", "2", None),
        ] {
            let path: Path = path.parse().unwrap();
            assert_eq!(with_same_sign(&path, old, new).as_deref(), expected, "{path} {old}");
        }
    }

    #[test]
    fn a_requirement_has_the_name_of_its_package() {
        for (requirement, expected) in [
            ("click", Some("click")),
            ("click>=8.1.3", Some("click")),
            (" boto3 >=1.28.57, <2", Some("boto3")),
            ("logfire[fastapi,sqlalchemy]>=3.14.0", Some("logfire")),
            ("gha-update ; python_full_version >= '3.12'", Some("gha-update")),
            ("pip @ https://github.com/pypa/pip/archive/1.3.1.zip", Some("pip")),
            ("requests (>=2.0)", Some("requests")),
            ("Framework :: Flask", None),
            ("a web page", None),
            ("https://example.org", None),
            ("", None),
        ] {
            assert_eq!(name_in(requirement), expected, "{requirement}");
        }
        assert!(is_about("Ruamel_YAML>1", "ruamel.yaml") && is_about("a--b", "A.b"));
        assert!(!is_about("click-plugins", "click") && !is_about("click", "clic"));
    }
}
