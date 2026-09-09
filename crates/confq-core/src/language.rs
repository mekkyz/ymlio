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

/// The other languages that a text without a name can have, such as TOML. None for a map or a list of YAML, and HCL only if no other one fits.
pub fn other_languages(text: &str) -> Vec<Language> {
    // most YAML has no such first line, and is not read again
    let first = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with(['#', ';', '/']));
    let is_possible = |line: &str| line.starts_with('[') || !line.starts_with('{') && line.contains(['=', '{']);
    if !first.is_some_and(is_possible) || is_collection(&parse(text), Dialect::Hcl(Hcl::Plain)) {
        return Vec::new();
    }
    let fits = |language: &Language| {
        let tree = match *language {
            // a log or a web page can be read as INI too
            Language::Settings(settings) if !has_only_settings(text, settings.is_env()) => return false,
            Language::Settings(settings) => parse_settings(text, settings),
            Language::Hcl(hcl) => Dialect::Hcl(hcl).parse(text),
            _ => parse_toml(text),
        };
        let is_filled = |root| tree.children(root).next().is_some();
        tree.problems().is_empty() && tree.first_root().is_some_and(is_filled)
    };
    let settings = [".env", ".ini"].into_iter().filter_map(Settings::of_name);
    let others = std::iter::once(Language::Toml).chain(settings.map(Language::Settings));
    let found: Vec<Language> = others.filter(fits).collect();
    let hcl = Language::Hcl(Hcl::Plain);
    if found.is_empty() && fits(&hcl) {
        return vec![hcl];
    }
    found
}

/// True if each line is a comment, a name with a value or, in INI, a section.
fn has_only_settings(text: &str, is_env: bool) -> bool {
    let is_word = |name: &str| {
        let is_right = |c: char| c.is_ascii_alphanumeric() || c == '_' || !is_env && matches!(c, '-' | '.');
        !name.is_empty() && name.chars().all(is_right)
    };
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with(['#', ';']));
    lines.all(|line| match line.split_once('=') {
        _ if line.starts_with('[') => !is_env && line.ends_with(']'),
        Some((name, _)) if is_env => is_word(name.trim_start_matches("export ")),
        Some((name, _)) => is_word(name.trim_end()),
        None => false,
    })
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
