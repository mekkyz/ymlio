//! The language of a file.

use crate::parser::{Json, parse, parse_as};
use crate::toml::{is_toml_name, parse_toml};
use crate::tree::{NodeId, Tree};

/// How a file is read, which its name tells.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Language {
    /// YAML or JSON.
    Yaml(Json),
    /// TOML, as in `Cargo.toml`. A text that only YAML can read is read as YAML, as in 1.0.
    Toml,
}

impl Default for Language {
    fn default() -> Language {
        Language::Yaml(Json::Never)
    }
}

impl Language {
    /// Knows `.toml` and the names of [`Json::of_name`].
    pub fn of_name(name: &str) -> Language {
        if is_toml_name(name) {
            Language::Toml
        } else {
            Language::Yaml(Json::of_name(name))
        }
    }

    /// When a text is JSON. Never in a TOML file.
    pub fn json(self) -> Json {
        match self {
            Language::Yaml(json) => json,
            Language::Toml => Json::Never,
        }
    }

    /// Parses a text. [`Tree::is_toml`] and [`Tree::is_json`] say what it was read as.
    pub fn parse(self, text: &str) -> Tree<'_> {
        let Language::Toml = self else {
            return parse_as(text, self.json());
        };
        let tree = parse_toml(text);
        if tree.problems().is_empty() {
            return tree;
        }
        let yaml = parse(text);
        if is_collection(&yaml) { yaml } else { tree }
    }
}

fn is_collection(yaml: &Tree) -> bool {
    // each line of a broken TOML file can look like a key, as in: a = "b: c"
    let is_line = |(key, _): (NodeId, NodeId)| yaml.raw(yaml.node(key).span).contains('=');
    yaml.problems().is_empty()
        && yaml
            .first_root()
            .is_some_and(|root| yaml.node(root).is_collection() && !yaml.entries(root).any(is_line))
}
