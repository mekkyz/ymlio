//! The language of a file.

use crate::parser::{Json, parse, parse_as};
use crate::settings::{Settings, parse_settings};
use crate::toml::{Dialect, Hcl, is_toml_name, parse_toml};
use crate::tree::{NodeId, Tree};

/// How a file is read, which its name tells.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Language {
    /// YAML or JSON.
    Yaml(Json),
    /// TOML, as in `Cargo.toml`. A text that only YAML can read is read as YAML, as in 1.0.
    Toml,
    /// HCL, as in Terraform. A map or a list of YAML is read as YAML, as in 1.0.
    Hcl(Hcl),
    /// `.env`, INI and the files of git. A map or a list of YAML is read as YAML, as in 1.0.
    Settings(Settings),
}

impl Default for Language {
    fn default() -> Language {
        Language::Yaml(Json::Never)
    }
}

impl Language {
    /// Knows `.toml` and the names of [`Hcl::of_name`], [`Settings::of_name`] and [`Json::of_name`].
    pub fn of_name(name: &str) -> Language {
        if is_toml_name(name) {
            Language::Toml
        } else if let Some(hcl) = Hcl::of_name(name) {
            Language::Hcl(hcl)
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

    /// For a message, such as `TOML` or `an INI file`.
    pub fn word(self) -> &'static str {
        match self {
            Language::Yaml(json) if json.is_named() => "JSON",
            Language::Yaml(_) => "YAML",
            Language::Toml => "TOML",
            Language::Hcl(_) => "HCL",
            Language::Settings(settings) => settings.language(),
        }
    }

    /// When a text is JSON. Never in a file of another language.
    pub fn json(self) -> Json {
        match self {
            Language::Yaml(json) => json,
            Language::Toml | Language::Hcl(_) | Language::Settings(_) => Json::Never,
        }
    }

    /// True if no message shows a value of such a file, because it can be a password.
    pub fn has_passwords(self) -> bool {
        matches!(self, Language::Settings(settings) if settings.has_passwords())
    }

    /// Parses a text. [`Tree::is_toml`], [`Tree::is_hcl`], [`Tree::is_settings`] and [`Tree::is_json`] say what it was read as.
    pub fn parse(self, text: &str) -> Tree<'_> {
        match self {
            Language::Toml => or_yaml(text, Dialect::Toml),
            Language::Hcl(hcl) => or_yaml(text, Dialect::Hcl(hcl)),
            Language::Settings(settings) if settings.can_read(text) => parse_settings(text, settings),
            _ => parse_as(text, self.json()),
        }
    }
}

/// True for a text of HCL that can be neither TOML nor a map or a list of YAML.
pub fn is_only_hcl(text: &str) -> bool {
    let tree = or_yaml(text, Dialect::Hcl(Hcl::Plain));
    let is_filled = tree
        .first_root()
        .is_some_and(|root| tree.children(root).next().is_some());
    let is_right = tree.is_hcl() && tree.problems().is_empty() && is_filled;
    is_right && !parse_toml(text).problems().is_empty() && !is_collection(&parse(text), Dialect::Hcl(Hcl::Plain))
}

fn or_yaml(text: &str, dialect: Dialect) -> Tree<'_> {
    let tree = dialect.parse(text);
    if tree.problems().is_empty() {
        return tree;
    }
    let yaml = parse(text);
    if is_collection(&yaml, dialect) { yaml } else { tree }
}

fn is_collection(yaml: &Tree, dialect: Dialect) -> bool {
    // each line of a broken file can look like a key, as in: a = "b: c"
    let signs: &[char] = if dialect == Dialect::Toml { &['='] } else { &['=', '{'] };
    let is_line = |(key, _): (NodeId, NodeId)| yaml.raw(yaml.node(key).span).contains(signs);
    yaml.problems().is_empty()
        && yaml
            .first_root()
            .is_some_and(|root| yaml.node(root).is_collection() && !yaml.entries(root).any(is_line))
}
