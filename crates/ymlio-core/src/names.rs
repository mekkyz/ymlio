//! File names for keys and documents, and back.

use crate::entries::Places;
use crate::path::Path;
use crate::problem::{Problem, Result};
use crate::tree::{Kind, NodeId, Tree};

/// Resolves `./` and `a/../`.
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

pub(crate) fn folder_of(name: &str) -> Option<&str> {
    name.rsplit_once('/').map(|(folder, _)| folder)
}

/// Includes the dot.
fn ending(name: &str) -> &str {
    let last = name.rsplit('/').next().unwrap_or(name);
    last.rfind('.').and_then(|dot| last.get(dot..)).unwrap_or_default()
}

/// True for names ending in `.yml` or `.yaml`.
pub fn is_yaml_name(name: &str) -> bool {
    matches!(ending(name).to_lowercase().as_str(), ".yml" | ".yaml")
}

/// True for names ending in `.md`, `.markdown` or `.mdx`.
pub fn is_markdown_name(name: &str) -> bool {
    matches!(ending(name).to_lowercase().as_str(), ".md" | ".markdown" | ".mdx")
}

/// The file name for a key: `.yml` is added unless the key has that ending, holds text or starts with `./`.
pub fn file_name(key: &str, is_text: bool) -> String {
    let name = clean(key);
    let is_exact = key.starts_with("./") || matches!(key, "." | "..");
    if is_exact || is_text || is_yaml_name(&name) {
        name
    } else {
        name + ".yml"
    }
}

/// The key that gives this file name again in a split.
pub(crate) fn key_for(name: &str, is_text: bool) -> String {
    if file_name(name, is_text) == clean(name) {
        name.to_string()
    } else {
        format!("./{name}")
    }
}

/// The name without `.yml` if a split gives the same file again, otherwise with `./` in front.
pub fn short_key(name: &str, is_text: bool) -> String {
    let short = name
        .strip_suffix(".yml")
        .filter(|short| !is_text && !short.is_empty() && !short.ends_with('/'));
    match short.filter(|short| file_name(short, false) == clean(name)) {
        Some(short) => short.to_string(),
        None => key_for(name, is_text),
    }
}

/// Such as the paths of an OpenAPI file.
pub(crate) fn are_routes(keys: &[String]) -> bool {
    !keys.is_empty() && keys.iter().all(|key| key.starts_with('/')) && !keys.iter().all(|key| is_yaml_name(key))
}

/// `/pets/{id}` becomes `pets/{id}.yml`.
pub(crate) fn route_name(route: &str) -> String {
    let name = route.strip_prefix('/').unwrap_or(route);
    if name.is_empty() || name.ends_with('/') {
        format!("{name}index.yml")
    } else {
        format!("{name}.yml")
    }
}

/// The values that a name pattern can use.
pub(crate) struct Subject<'p, 't> {
    pub(crate) places: &'p Places<'t>,
    /// `None` for an empty part.
    pub(crate) value: Option<NodeId>,
    pub(crate) key: Option<&'p str>,
    /// Counted from 1.
    pub(crate) number: usize,
}

impl Subject<'_, '_> {
    fn tree(&self) -> &Tree<'_> {
        self.places.tree
    }

    pub(crate) fn field(&self, keys: &[&str]) -> Option<String> {
        let tree = self.tree();
        let mut node = tree.resolve(self.value?).ok()?;
        for key in keys {
            // for a duplicate key the last value counts here, as in most programs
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
            // cluster-wide objects have no namespace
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

/// Replaces what would create folders or is not allowed in file names.
pub(crate) fn safe_in_name(value: &str) -> String {
    let is_unsafe = |character: char| "/\\:*?\"<>|".contains(character) || character.is_control();
    value.replace(is_unsafe, "-")
}

/// Natural order: `document-2.yml` before `document-10.yml`.
pub(crate) fn compare_names(one: &str, two: &str) -> std::cmp::Ordering {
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
            "a/.b.yml",
            "..a.yml",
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
        assert_eq!(file_name(".base", false), ".base.yml");
        assert_eq!(short_key(".base.yml", false), ".base");
        for name in ["notes.txt", "Dockerfile", "1.10", ".env"] {
            assert_eq!((file_name(name, true), key_for(name, true)), (name.into(), name.into()));
        }
    }

    #[test]
    fn markdown_files_are_known_by_their_ending() {
        for name in ["a.md", "README.MD", "a/b.markdown", "a.b.mdx", "post.en.md", ".md"] {
            assert!(is_markdown_name(name), "{name}");
        }
        for name in ["md", "a.yml", "a.md/b", "a.mdown", "a.md.yml", "a.md ", "-", ""] {
            assert!(!is_markdown_name(name), "{name}");
        }
    }

    #[test]
    fn numbers_in_names_count_by_their_value() {
        let mut names = ["b10.yml", "a", "b9.yml", "b09.yml", "b.yml", "b10a", ""];
        names.sort_by(|one, two| compare_names(one, two));
        assert_eq!(names.join(" "), " a b.yml b9.yml b09.yml b10.yml b10a");
    }
}
