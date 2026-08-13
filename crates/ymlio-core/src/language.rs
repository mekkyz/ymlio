//! The language of a file.

use crate::parser::{Json, parse, parse_as};
use crate::settings::{Settings, parse_settings};
use crate::toml::{is_toml_name, parse_toml};
use crate::tree::{NodeId, Tree};

/// How a file is read, which its name tells.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Language {
    /// YAML or JSON.
    Yaml(Json),
    /// TOML, as in `Cargo.toml`. A text that only YAML can read is read as YAML, as in 1.0.
    Toml,
    /// `.env`, INI and the files of git. A map or a list of YAML is read as YAML, as in 1.0.
    Settings(Settings),
}

impl Default for Language {
    fn default() -> Language {
        Language::Yaml(Json::Never)
    }
}

impl Language {
    /// Knows `.toml` and the names of [`Settings::of_name`] and [`Json::of_name`].
    pub fn of_name(name: &str) -> Language {
        if is_toml_name(name) {
            Language::Toml
        } else if let Some(settings) = Settings::of_name(name) {
            Language::Settings(settings)
        } else {
            Language::Yaml(Json::of_name(name))
        }
    }

    /// True for YAML and JSON, which every command can read.
    pub fn is_yaml(self) -> bool {
        matches!(self, Language::Yaml(_))
    }

    /// When a text is JSON. Never in a file of another language.
    pub fn json(self) -> Json {
        match self {
            Language::Yaml(json) => json,
            Language::Toml | Language::Settings(_) => Json::Never,
        }
    }

    /// True if no message shows a value of such a file, because it can be a password.
    pub fn has_passwords(self) -> bool {
        matches!(self, Language::Settings(settings) if settings.has_passwords())
    }

    /// Parses a text. [`Tree::is_toml`], [`Tree::is_settings`] and [`Tree::is_json`] say what it was read as.
    pub fn parse(self, text: &str) -> Tree<'_> {
        match self {
            Language::Toml => toml_or_yaml(text),
            Language::Settings(settings) if settings.can_read(text) => parse_settings(text, settings),
            _ => parse_as(text, self.json()),
        }
    }
}

fn toml_or_yaml(text: &str) -> Tree<'_> {
    let tree = parse_toml(text);
    if tree.problems().is_empty() {
        return tree;
    }
    let yaml = parse(text);
    if is_collection(&yaml) { yaml } else { tree }
}

fn is_collection(yaml: &Tree) -> bool {
    // each line of a broken TOML file can look like a key, as in: a = "b: c"
    let is_line = |(key, _): (NodeId, NodeId)| yaml.raw(yaml.node(key).span).contains('=');
    yaml.problems().is_empty()
        && yaml
            .first_root()
            .is_some_and(|root| yaml.node(root).is_collection() && !yaml.entries(root).any(is_line))
}
