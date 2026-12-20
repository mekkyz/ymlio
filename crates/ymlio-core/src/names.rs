//! Names of files for keys and documents, and keys for files.

use crate::entries::Places;
use crate::path::Path;
use crate::problem::{Problem, Result};
use crate::tree::{Kind, NodeId, Tree};

/// The name without needless parts such as `./` and `a/../`.
pub(crate) fn clean(name: &str) -> String {
    let is_absolute = name.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => drop(parts.pop()),
            ".." if is_absolute => {}
            part => parts.push(part),
        }
    }
    let joined = parts.join("/");
    if is_absolute {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".into()
    } else {
        joined
    }
}

/// The folder of a name, `None` for a name without a folder.
pub(crate) fn folder_of(name: &str) -> Option<&str> {
    name.rsplit_once('/').map(|(folder, _)| folder)
}

/// The ending of the last part with its dot, empty without one.
fn ending(name: &str) -> &str {
    let last = name.rsplit('/').next().unwrap_or(name);
    last.rfind('.').and_then(|dot| last.get(dot..)).unwrap_or_default()
}

/// True for a name that ends with `.yml` or `.yaml`.
pub fn is_yaml_name(name: &str) -> bool {
    matches!(ending(name).to_lowercase().as_str(), ".yml" | ".yaml")
}

/// The last part of a version such as `1.10` is no ending.
fn has_ending(name: &str) -> bool {
    let ending = ending(name);
    ending.len() > 1 && ending.contains(char::is_alphabetic)
}

/// The file name for a key. A key that starts with a dot is the name itself, and so is one that ends with `.yml` or
/// `.yaml`. The key of a text (`__RAW`, `__IMPORT`) can have any other ending. All others get `.yml` at the end.
pub fn file_name(key: &str, is_text: bool) -> String {
    let name = clean(key);
    if key.starts_with('.') || is_yaml_name(&name) || is_text && has_ending(&name) {
        name
    } else {
        name + ".yml"
    }
}

/// The key that leads back to the same file name when the text is split again.
pub fn key_for(name: &str, is_text: bool) -> String {
    if file_name(name, is_text) == clean(name) {
        name.to_string()
    } else {
        format!("./{name}")
    }
}

/// The name without `.yml` if that leads back to the same file, otherwise the key that [`key_for`] gives.
pub fn short_key(name: &str, is_text: bool) -> String {
    let short = name
        .strip_suffix(".yml")
        .filter(|short| !is_text && !short.is_empty() && !short.ends_with('/'));
    match short.filter(|short| file_name(short, false) == clean(name)) {
        Some(short) => short.to_string(),
        None => key_for(name, is_text),
    }
}

/// True for maps whose keys are addresses on a server and not files, such as the paths of an OpenAPI file.
pub(crate) fn are_routes(keys: &[String]) -> bool {
    !keys.is_empty() && keys.iter().all(|key| key.starts_with('/')) && !keys.iter().all(|key| is_yaml_name(key))
}

/// Leads from `/pets/{id}` to `pets/{id}.yml`.
pub(crate) fn route_name(route: &str) -> String {
    let name = route.strip_prefix('/').unwrap_or(route);
    if name.is_empty() || name.ends_with('/') {
        format!("{name}index.yml")
    } else {
        format!("{name}.yml")
    }
}

/// What a name pattern can ask for.
pub(crate) struct Subject<'p, 't> {
    pub(crate) places: &'p Places<'t>,
    /// `None` for a part without any value.
    pub(crate) value: Option<NodeId>,
    pub(crate) key: Option<&'p str>,
    /// The number of the part, the first one is 1.
    pub(crate) number: usize,
}

impl Subject<'_, '_> {
    fn tree(&self) -> &Tree<'_> {
        self.places.tree
    }

    /// A single value below some keys.
    pub(crate) fn field(&self, keys: &[&str]) -> Option<String> {
        let tree = self.tree();
        let mut node = tree.resolve(self.value?).ok()?;
        for key in keys {
            // a key that is there twice counts with its last value here, as in most programs
            let value = tree
                .entries(node)
                .filter(|(found, _)| tree.node(*found).kind == Kind::Scalar && tree.value(*found) == *key);
            node = tree.resolve(value.last()?.1).ok()?;
        }
        let value = tree.value(node);
        (tree.node(node).kind == Kind::Scalar && !value.is_empty()).then(|| value.into_owned())
    }

    pub(crate) fn is_kubernetes_object(&self) -> bool {
        [vec!["apiVersion"], vec!["kind"], vec!["metadata", "name"]]
            .iter()
            .all(|keys| self.field(keys).is_some())
    }

    /// Fills a pattern such as `{namespace}/{kind}-{name}.yml`.
    pub(crate) fn file_name(&self, pattern: &str) -> Result<String> {
        let mut name = String::new();
        let mut rest = pattern;
        while let Some((before, after)) = rest.split_once('{') {
            name.push_str(before);
            let Some((field, remaining)) = after.split_once('}') else {
                let message = format!("the name pattern {pattern} has a {{ without a }}");
                return Err(Problem::new("wrong-pattern", message, "add a }"));
            };
            name.push_str(&self.pattern_value(field)?);
            rest = remaining;
        }
        name.push_str(rest);
        Ok(clean(&name).trim_start_matches('/').to_string())
    }

    fn pattern_value(&self, name: &str) -> Result<String> {
        let found = match name {
            "index" => return Ok(self.number.to_string()),
            "key" => self.key.map(str::to_string),
            "kind" => self.field(&["kind"]).map(|kind| kind.to_lowercase()),
            "name" => self.field(&["metadata", "name"]).or_else(|| self.field(&["name"])),
            // objects for the whole cluster have no namespace
            "namespace" => Some(self.field(&["metadata", "namespace"]).unwrap_or_default()),
            _ => {
                let path = name.parse::<Path>().ok().filter(|path| !path.is_empty());
                let Some(path) = path else {
                    let message = format!("the name pattern has an unknown field {{{name}}}");
                    let hint = "use {key}, {index}, {kind}, {name}, {namespace} or the path of a value";
                    return Err(Problem::new("wrong-pattern", message, hint));
                };
                let keys: Vec<_> = path
                    .steps()
                    .iter()
                    .map(|step| step.as_key().unwrap_or_default())
                    .collect();
                self.field(&keys)
            }
        };
        let Some(value) = found else {
            let message = format!("the part has no value for {{{name}}} of the name pattern");
            let hint = "use {key} or {index} in the pattern, every part has them";
            let start = self.value.map_or(0, |value| self.tree().node(value).span.start);
            return Err(Problem::new("wrong-pattern", message, hint).at(self.tree().place(start)));
        };
        Ok(safe_in_name(&value))
    }
}

/// Keeps a value from making folders or names that some systems refuse.
pub(crate) fn safe_in_name(value: &str) -> String {
    let is_unsafe = |character: char| "/\\:*?\"<>|".contains(character) || character.is_control();
    value.replace(is_unsafe, "-")
}

/// Puts `document-2.yml` before `document-10.yml`: numbers count by their value, everything else by its letters.
pub fn compare_names(one: &str, two: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut one, mut two) = (one, two);
    loop {
        let digits = |text: &str| text.len() - text.trim_start_matches(|letter: char| letter.is_ascii_digit()).len();
        let (first, second) = (digits(one), digits(two));
        if first > 0 && second > 0 {
            let (left, rest_one) = one.split_at(first);
            let (right, rest_two) = two.split_at(second);
            let (left, right) = (left.trim_start_matches('0'), right.trim_start_matches('0'));
            match left.len().cmp(&right.len()).then(left.cmp(right)) {
                Ordering::Equal => (one, two) = (rest_one, rest_two),
                other => return other,
            }
            continue;
        }
        let (mut letters_one, mut letters_two) = (one.chars(), two.chars());
        match (letters_one.next(), letters_two.next()) {
            (Some(first), Some(second)) if first == second => (one, two) = (letters_one.as_str(), letters_two.as_str()),
            (first, second) => return first.cmp(&second),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cleaned() {
        for (name, expected) in [
            ("a/./b", "a/b"),
            ("./a", "a"),
            ("a/../b", "b"),
            ("../a", "../a"),
            ("a/../../b", "../b"),
            ("/a//b/", "/a/b"),
            ("", "."),
            (".", "."),
            ("/..", "/"),
        ] {
            assert_eq!(clean(name), expected, "{name}");
        }
    }

    #[test]
    fn a_name_leads_back_to_its_key() {
        for name in [
            "a.yml",
            "Makefile",
            ".env",
            "a/b.json",
            "a/LICENSE",
            "v1.10",
            "x y.yml",
            "example.com.yml",
            "a.yaml",
            "a.yml.yml",
            ".yml",
            ".a.yml",
            "a/.yml",
            "b.YML",
        ] {
            for is_text in [true, false] {
                assert_eq!(file_name(&key_for(name, is_text), is_text), name);
                let short = short_key(name, is_text);
                assert_eq!(file_name(&short, is_text), name, "{short}");
            }
        }
        assert_eq!(file_name("example.com", false), "example.com.yml");
        assert_eq!(file_name("notes.txt", true), "notes.txt");
    }

    #[test]
    fn numbers_in_names_count_by_their_value() {
        let mut names = ["b10.yml", "a", "b9.yml", "b09.yml", "b.yml", "b10a", ""];
        names.sort_by(|one, two| compare_names(one, two));
        assert_eq!(names.join(" "), " a b.yml b9.yml b09.yml b10.yml b10a");
    }
}
