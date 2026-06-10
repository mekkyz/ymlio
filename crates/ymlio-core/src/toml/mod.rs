//! TOML in the same tree as YAML, so paths, conditions and answers are the same.

mod data;
mod edit;
mod json;
mod packages;
mod reader;
mod rename;
mod scalar;
#[cfg(feature = "second-opinion")]
pub(crate) mod second_opinion;
mod show;
mod sort;
#[cfg(test)]
mod tests;

pub(crate) use edit::{delete, finish, set};
pub(crate) use json::from_json;
pub use json::is_toml_value;
pub(crate) use packages::{has_requirements, is_about, name_in};
pub use packages::{is_package as is_package_in_toml, with_same_sign};
pub use reader::parse_toml;
pub(crate) use rename::rename;
pub(crate) use scalar::{is_bare_key, value};
pub(crate) use show::get;
pub(crate) use sort::sort;

use crate::text::Span;
use crate::tree::{NodeId, Syntax, Tree};
use std::collections::HashMap;

/// True for a name that ends with `.toml`.
pub fn is_toml_name(name: &str) -> bool {
    let end = name.len().checked_sub(5).and_then(|start| name.get(start..));
    end.is_some_and(|end| end.eq_ignore_ascii_case(".toml"))
}

/// True for a key that needs no quotes in TOML.
pub fn is_bare_toml_key(key: &str) -> bool {
    is_bare_key(key)
}

/// A path with keys in `'` as TOML writes them, such as `target.'cfg(unix)'.dependencies`, with `"` in their place.
pub fn with_double_quotes(path: &str) -> String {
    let mut written = String::with_capacity(path.len() + 4);
    let mut rest = path;
    let mut is_key_start = true;
    while let Some(letter) = rest.chars().next() {
        let quoted = rest.strip_prefix(letter).and_then(|inside| {
            let is_end = |at: &usize| {
                let behind = inside.get(at + 1..).unwrap_or_default();
                behind.is_empty() || behind.starts_with(['.', '[', '='])
            };
            let mut ends = inside.match_indices(letter).map(|(at, _)| at);
            let end = ends
                .find(is_end)
                .filter(|_| is_key_start && matches!(letter, '\'' | '"'))?;
            Some((inside.get(..end)?, inside.get(end + 1..)?))
        });
        if let Some((key, behind)) = quoted {
            let key = match letter {
                '\'' => key.replace('\\', "\\\\").replace('"', "\\\""),
                _ => key.to_string(),
            };
            written.push_str(&format!("\"{key}\""));
            rest = behind;
            is_key_start = false;
            continue;
        }
        if letter == '=' {
            break;
        }
        written.push(letter);
        rest = rest.get(letter.len_utf8()..).unwrap_or_default();
        is_key_start = letter == '.';
    }
    written + rest
}

/// True for a file that is read as TOML. A text named `.toml` that only YAML can read stays YAML, as in 1.0.
pub fn reads_as_toml(name: &str, text: &str) -> bool {
    is_toml_name(name) && (parse_toml(text).problems().is_empty() || !is_yaml_collection(text))
}

fn is_yaml_collection(text: &str) -> bool {
    let tree = crate::parse(text);
    // each line of a broken TOML file can look like a key, as in: a = "b: c"
    let is_line = |(key, _): (NodeId, NodeId)| tree.raw(tree.node(key).span).contains('=');
    tree.problems().is_empty()
        && tree
            .first_root()
            .is_some_and(|root| tree.node(root).is_collection() && !tree.entries(root).any(is_line))
}

/// How a map or a list came into the file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Origin {
    /// Only a part of a longer header, such as `a` in `[a.b]`.
    Implied,
    /// `[a]`, or one item of `[[a]]`.
    Header,
    /// All items of `[[a]]`.
    Tables,
    /// Only a part of a longer key, such as `a` in `a.b = 1`.
    Dotted,
    /// Written in brackets as a value.
    Inline,
}

/// A header or a key with its value, both start on a line of their own.
#[derive(Clone, Debug)]
pub(crate) struct Statement {
    pub(crate) is_header: bool,
    /// Without the comment behind it.
    pub(crate) span: Span,
    /// The single keys between the dots.
    pub(crate) keys: Vec<Span>,
    /// The table of a header, or the value of a key.
    pub(crate) node: NodeId,
}

/// Where the parts of the tables are, in the order of the text.
#[derive(Clone, Debug, Default)]
pub(crate) struct Layout {
    pub(crate) statements: Vec<Statement>,
    /// The keys with their values inside of `{ }`.
    pub(crate) in_brackets: Vec<Statement>,
    pub(crate) origins: HashMap<NodeId, Origin>,
}

impl Tree<'_> {
    /// True if the text was read as TOML.
    pub fn is_toml(&self) -> bool {
        self.syntax == Syntax::Toml
    }

    pub(crate) fn statements(&self) -> &[Statement] {
        self.toml.as_ref().map_or(&[], |layout| &layout.statements)
    }

    pub(crate) fn pairs_in_brackets(&self) -> &[Statement] {
        self.toml.as_ref().map_or(&[], |layout| &layout.in_brackets)
    }

    pub(crate) fn origin(&self, id: NodeId) -> Option<Origin> {
        self.toml.as_ref()?.origins.get(&id).copied()
    }

    /// The lines of each table and of each list of tables, from its first header or key to the last one that follows
    /// without another table between them. Empty in YAML.
    pub fn table_spans(&self) -> HashMap<NodeId, Span> {
        let mut found: HashMap<NodeId, (Span, usize)> = HashMap::new();
        for (number, statement) in self.statements().iter().enumerate() {
            let around = std::iter::successors(Some(statement.node), |id| self.parent(*id));
            let is_table = |id: &NodeId| !matches!(self.origin(*id), None | Some(Origin::Inline));
            for id in around.filter(|id| is_table(id) && self.parent(*id).is_some()) {
                let (span, last) = found.entry(id).or_insert((statement.span, number));
                if *last + 1 == number {
                    (span.end, *last) = (statement.span.end, number);
                }
            }
        }
        found.into_iter().map(|(id, (span, _))| (id, span)).collect()
    }

    /// True if `id` is `around` or something in it.
    pub(crate) fn is_within(&self, id: NodeId, around: NodeId) -> bool {
        std::iter::successors(Some(id), |id| self.parent(*id)).any(|id| id == around)
    }

    /// How many keys lead to a node. Items of a list have none.
    pub(crate) fn key_depth(&self, id: NodeId) -> usize {
        std::iter::successors(self.parent(id), |id| self.parent(*id))
            .filter(|around| self.node(*around).kind == crate::Kind::Map)
            .count()
    }
}
