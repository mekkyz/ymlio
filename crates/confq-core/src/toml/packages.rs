//! What Cargo and the tools of Python mean by the entries for other packages.

use super::edit::new_text;
use super::parse_toml;
use super::rename::package_of;
use super::scalar::{NORMAL, written};
use crate::address::Address;
use crate::change::{Action, Change};
use crate::editor::ReadAs;
use crate::lines::first_break;
use crate::path::{Path, Step, Typed};
use crate::problem::Note;
use crate::rename::note_about;
use crate::text::Place;
use crate::tree::{Kind, NodeId, Tree};
use std::collections::{HashMap, HashSet};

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

/// The name at the start of a requirement and the rest of it.
fn split_name(requirement: &str) -> (&str, &str) {
    let text = requirement.trim();
    let is_part = |sign: char| sign.is_ascii_alphanumeric() || matches!(sign, '-' | '_' | '.');
    let (name, rest) = text.split_at(text.find(|sign| !is_part(sign)).unwrap_or(text.len()));
    (name, rest.trim_start())
}

/// The name in a requirement of Python, such as `click` in `click[all]>=8.1 ; python_version > "3.9"`.
pub(crate) fn name_in(requirement: &str) -> Option<&str> {
    let (name, rest) = split_name(requirement);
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

/// The parts of a requirement, each one empty if it is not there.
struct Requirement<'text> {
    name: &'text str,
    /// Such as `[all]`.
    extras: &'text str,
    /// Such as `>=8.1`, or an address behind an `@`.
    version: &'text str,
    /// Such as ` ; python_version > "3.9"`.
    marker: &'text str,
}

impl Requirement<'_> {
    fn of(text: &str) -> Requirement<'_> {
        let (name, rest) = split_name(text);
        let end = rest.find(']').filter(|_| rest.starts_with('['));
        let (extras, rest) = rest.split_at(end.map_or(0, |end| end + 1));
        let rest = rest.trim_start();
        // an address can have a ; of its own
        let start_of_marker = if rest.starts_with('@') { " ;" } else { ";" };
        let end = rest.find(start_of_marker).unwrap_or(rest.len());
        let version = rest.get(..end).unwrap_or_default().trim_end();
        Requirement {
            name,
            extras,
            version,
            marker: rest.get(version.len()..).unwrap_or_default(),
        }
    }

    /// With the extras and the marker of the old one if this one has none.
    fn after(&self, old: &Requirement, name: &str, version: &str) -> String {
        let or_old = |new, old| if str::is_empty(new) { old } else { new };
        let (extras, marker) = (or_old(self.extras, old.extras), or_old(self.marker, old.marker));
        let space = if version.starts_with('@') { " " } else { "" };
        format!("{name}{extras}{space}{version}{marker}")
    }
}

/// The whole requirement for a new text without the name. `None` if it is not clear.
fn whole_requirement(old: &str, new: &str) -> Option<String> {
    let (old, new) = (Requirement::of(old), Requirement::of(new));
    let version = if is_version_alone(new.name) && new.extras.is_empty() && new.version.is_empty() {
        let is_sign = |sign: &&str| old.version.strip_prefix(*sign).is_some_and(is_version_alone);
        let sign = [">=", "==", "~="].into_iter().find(is_sign)?;
        format!("{sign}{}", new.name)
    } else {
        let signs = ["<", ">", "==", "!=", "~=", "(", "@"];
        let has_sign = signs.iter().any(|sign| new.version.starts_with(sign));
        if !has_sign || !new.name.is_empty() {
            return None;
        }
        new.version.to_string()
    };
    Some(new.after(&old, old.name, &version))
}

/// True for `8.1`, and false for a name such as `3to2`.
fn is_version_alone(text: &str) -> bool {
    let mut parts = text.trim().split('.');
    let first = parts.next().unwrap_or_default();
    let is_number = !first.is_empty() && first.bytes().all(|digit| digit.is_ascii_digit());
    is_number && parts.all(|part| part.bytes().all(|sign| sign.is_ascii_alphanumeric()))
}

/// A new text for the item of a package that does not start with the name of the package.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LostPackage {
    /// The name as the file has it.
    pub name: String,
    /// The value that was probably meant, written as the new one.
    pub meant: Option<String>,
    /// True if the new text is about another package.
    pub is_other: bool,
}

/// An item about a package that is there already, for a new one.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SamePackage {
    /// The name as the old item has it.
    pub name: String,
    /// The place of the old item in the text before the change.
    pub place: Place,
    /// The path of the old item in the new text.
    pub old: Path,
    /// The path of the new item.
    pub new: Path,
    /// The new text for the old item, with its extras and its marker.
    pub text: String,
}

impl Tree<'_> {
    /// The first item about the package of a new one in the same list, such as `project.dependencies`.
    pub fn same_package(&self, after: &Tree, change: &Change) -> Option<SamePackage> {
        let Action::Add(added) = &change.action else {
            return None;
        };
        let (list, _) = change.path.split_last()?;
        if !self.is_toml() || !has_requirements(&list) {
            return None;
        }
        let items = |tree: &Tree| -> Option<Vec<NodeId>> {
            let list = tree.find(change.document, &list).ok()?.value;
            (tree.node(list).kind == Kind::List).then(|| tree.children(list).collect())
        };
        let (before, now) = (items(self)?, items(after)?);
        // a later step can have moved it
        let is_new = |item: &NodeId| after.raw(after.node(*item).span) == added;
        let new = now.iter().rposition(is_new)?;
        let new_text = after.value(*now.get(new)?);
        let package = name_in(&new_text)?;
        let item = *before.iter().find(|item| is_about(&self.value(**item), package))?;
        let text = self.value(item);
        let mut others = now.iter().enumerate().filter(|(number, _)| *number != new);
        let (old, _) = others.find(|(_, item)| after.value(**item) == text)?;
        let (requirement, old_one) = (Requirement::of(&new_text), Requirement::of(&text));
        Some(SamePackage {
            name: old_one.name.to_string(),
            place: self.place_of(item),
            old: list.join(Step::Index(old)),
            new: list.join(Step::Index(new)),
            text: requirement.after(&old_one, requirement.name, requirement.version),
        })
    }

    /// Looks at a new value for an item that was found by its package, as with `project.dependencies[name=click]`.
    /// `None` if it can be written.
    pub fn lost_package(&self, address: &Address, item: NodeId, value: &str, read_as: ReadAs) -> Option<LostPackage> {
        let wanted = match address.0.last()? {
            Typed::Item { key, value } if self.is_toml() && key == "name" => value,
            _ => return None,
        };
        let old = self.value(item);
        if self.node(item).is_collection() || !is_about(&old, wanted) {
            return None;
        }
        let new = new_text(self, item, value, read_as).filter(|new| !is_about(new, wanted))?;
        let meant = whole_requirement(&old, &new).map(|whole| match read_as {
            ReadAs::Yaml => written(&whole, NORMAL, first_break(self.text())),
            _ => whole,
        });
        Some(LostPackage {
            name: name_in(&old)?.to_string(),
            is_other: name_in(&new).is_some_and(|name| !is_version_alone(name)),
            meant,
        })
    }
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

/// The name in the path of a package.
pub(super) fn package_in(path: &Path) -> Option<&str> {
    path.steps().last().filter(|_| is_package(path)).and_then(Step::as_key)
}

/// What `[features]` of a `Cargo.toml` names, for packages that are gone.
pub(super) struct Features<'tree, 'text> {
    tree: &'tree Tree<'text>,
    after: Tree<'text>,
    /// The places of each name before and after the change, also of the package in `name/std`.
    names: HashMap<String, Vec<(NodeId, NodeId)>>,
    /// The packages that are still there, in any table.
    packages: HashSet<String>,
}

impl<'tree, 'text> Features<'tree, 'text> {
    /// `None` if there are none.
    pub(super) fn new(tree: &'tree Tree<'text>, after: &'text str, is_left: impl Fn(NodeId) -> bool) -> Option<Self> {
        let features = |tree: &Tree| Some(tree.entry(tree.first_root()?, "features").ok()??.1);
        let is_text = |tree: &Tree, id: &NodeId| tree.node(*id).kind == Kind::Scalar;
        let after = parse_toml(after);
        let mut packages = HashSet::new();
        for id in after.roots().flat_map(|root| after.below(root)) {
            let tables = after
                .entries(id)
                .filter(|(key, _)| is_for_dependencies(&after.value(*key)));
            for (_, table) in tables {
                packages.extend(after.entries(table).map(|(name, _)| after.value(name).into_owned()));
            }
        }
        let old = tree
            .below(features(tree)?)
            .filter(|id| is_text(tree, id) && is_left(*id));
        let new = after.below(features(&after)?).filter(|id| is_text(&after, id));
        let mut names: HashMap<String, Vec<(NodeId, NodeId)>> = HashMap::new();
        for (id, now) in old.zip(new) {
            let text = tree.value(id);
            for name in HashSet::from([&*text, package_of(&text)]) {
                names.entry(name.to_string()).or_default().push((id, now));
            }
        }
        Some(Features {
            tree,
            after,
            names,
            packages,
        })
    }

    /// Cargo refuses a file if a feature names a package that is gone.
    pub(super) fn note(&self, name: &str) -> Option<Note> {
        let places = self.names.get(name).filter(|_| !self.packages.contains(name))?;
        note_about((self.tree, &self.after), name, places.iter().copied())
    }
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
    fn a_new_version_alone_becomes_a_whole_requirement() {
        for (old, new, expected) in [
            ("click>=8.1", ">=9", Some("click>=9")),
            ("httpx[http2] >=0.27, <1", ">= 0.28", Some("httpx[http2]>= 0.28")),
            (
                "a[x]>=1 ; python_version < '3.9'",
                "==2",
                Some("a[x]==2 ; python_version < '3.9'"),
            ),
            (
                "a>=1; sys_platform == 'linux'",
                "[y]~=2.0;extra == 'z'",
                Some("a[y]~=2.0;extra == 'z'"),
            ),
            (
                "a @ https://b.c/d;e.zip ; os_name == 'nt'",
                ">2",
                Some("a>2 ; os_name == 'nt'"),
            ),
            ("a>=1", "@ https://b.c/d.zip", Some("a @ https://b.c/d.zip")),
            ("a>=1.0", "2.1rc1", Some("a>=2.1rc1")),
            ("a~=1.0 ; x", "2", Some("a~=2 ; x")),
            ("a", "2", None),
            ("a>=1, <2", "2", None),
            ("a!=1", "2", None),
            ("a>=1", "=2", None),
            ("a>=1", "b>=2", None),
            ("a>=1", "3to2", None),
            ("a>=1", "", None),
        ] {
            assert_eq!(whole_requirement(old, new).as_deref(), expected, "{old} {new}");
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
