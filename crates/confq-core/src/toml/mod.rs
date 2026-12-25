//! TOML in the same tree as YAML, so paths, conditions and answers are the same.

mod data;
mod delete;
mod edit;
mod form;
mod hcl;
mod hcl_add;
mod hcl_list;
mod hcl_replace;
#[cfg(feature = "second-opinion")]
pub(crate) mod hcl_second;
#[cfg(test)]
mod hcl_tests;
mod json;
mod packages;
mod reader;
mod rename;
mod replace;
mod scalar;
#[cfg(feature = "second-opinion")]
pub(crate) mod second_opinion;
mod show;
mod sort;
#[cfg(test)]
mod tests;

pub(crate) use delete::delete;
pub(crate) use edit::{Round, Target, finish, set, set_typed_in_hcl};
pub use hcl::Hcl;
pub(crate) use hcl::parse_hcl;
pub use hcl_replace::is_hcl_value;
pub(crate) use hcl_replace::of_json as json_as_hcl;
pub(crate) use json::from_json;
pub use json::is_toml_value;
pub use packages::{LostPackage, SamePackage, is_package as is_package_in_toml, with_same_sign};
pub(crate) use packages::{has_requirements, is_about, name_in};
pub(crate) use reader::parse_toml;
pub(crate) use rename::rename;
pub(crate) use scalar::is_bare_key;
pub(crate) use show::get;
pub(crate) use sort::sort;

use crate::path::Path;
use crate::text::Span;
use crate::tree::{Node, NodeId, Syntax, Tree};
use std::borrow::Cow;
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

/// What one reader and one editor know, because both have keys with `=` and names for whole tables.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Dialect {
    #[default]
    Toml,
    Hcl(Hcl),
}

impl Dialect {
    pub(crate) fn parse(self, text: &str) -> Tree<'_> {
        reader::parse_as(text, self)
    }

    /// For messages.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Dialect::Toml => "TOML",
            Dialect::Hcl(_) => "HCL",
        }
    }
}

/// The text of a scalar.
pub(crate) fn value<'text>(dialect: Dialect, node: &Node, raw: &'text str) -> Cow<'text, str> {
    match dialect {
        Dialect::Toml => scalar::value(node, raw),
        Dialect::Hcl(_) => hcl::value(node, raw),
    }
}

/// What a scalar is, for people and for the proof. Empty for something unknown.
fn kind_of(dialect: Dialect, raw: &str) -> &'static str {
    match dialect {
        Dialect::Toml => scalar::type_of(raw).map_or("", scalar::Type::name),
        Dialect::Hcl(_) => hcl::kind_of(raw),
    }
}

/// An expression of HCL as Terraform writes it in JSON.
pub(crate) fn expression_in_json(expression: &str) -> String {
    hcl::in_braces(expression)
}

/// The expression in a text such as `${var.x}` in the JSON of Terraform.
pub(crate) fn only_expression(text: &str) -> Option<&str> {
    hcl::only_expression(text)
}

/// What a text in the JSON of Terraform means if it has an expression in it, as [`Tree::meaning_of_expression`].
pub(crate) fn meaning_in_json(text: &str) -> Option<String> {
    hcl::meaning("\"\"", text)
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

    /// True if the text was read as HCL.
    pub fn is_hcl(&self) -> bool {
        matches!(self.syntax, Syntax::Hcl(_))
    }

    /// `None` for all languages with a reader of their own.
    pub(crate) fn dialect(&self) -> Option<Dialect> {
        match self.syntax {
            Syntax::Toml => Some(Dialect::Toml),
            Syntax::Hcl(hcl) => Some(Dialect::Hcl(hcl)),
            _ => None,
        }
    }

    /// What a value of HCL with an expression such as `var.x` in it means, without its layout. `None` for any other value.
    pub fn meaning_of_expression(&self, id: NodeId) -> Option<String> {
        let node = self.node(id);
        let is_single = self.is_hcl() && node.kind == crate::Kind::Scalar;
        is_single
            .then(|| hcl::meaning(self.raw(node.span), &self.value(id)))
            .flatten()
    }

    /// True for `name { }` in HCL.
    pub fn is_block(&self, id: NodeId) -> bool {
        self.is_hcl() && self.origin(id) == Some(Origin::Header) && self.parent(id).is_some()
    }

    /// True for the only block of its name in HCL. It is still a list of blocks, so that nothing changes if a second one comes.
    /// With a number at its end, the path leads to the block itself.
    pub fn is_only_block(&self, id: NodeId, path: &Path) -> bool {
        self.is_single_block(id) && !path.steps().last().is_some_and(|step| step.as_position().is_some())
    }

    pub(crate) fn is_single_block(&self, id: NodeId) -> bool {
        self.is_block(id) && !self.parent(id).is_some_and(|around| self.is_list_of_blocks(around))
    }

    /// True for several blocks of the same name in HCL.
    pub fn is_list_of_blocks(&self, id: NodeId) -> bool {
        self.is_hcl() && self.origin(id) == Some(Origin::Tables)
    }

    /// What a key of HCL with an expression in it means, as [`Tree::meaning_of_expression`].
    pub(crate) fn meaning_of_key(&self, key: NodeId) -> Option<String> {
        if self.is_expression_key(key) {
            return hcl::meaning(self.raw(self.node(key).span), "");
        }
        self.is_hcl().then(|| meaning_in_json(&self.value(key))).flatten()
    }

    /// True for a key such as `(var.name)` or `format("%s", var.name)` in a map of HCL.
    pub(crate) fn is_expression_key(&self, key: NodeId) -> bool {
        let node = self.node(key);
        let raw = self.raw(node.span);
        self.is_hcl() && node.is_plain() && !hcl::is_reference(raw) && hcl::kind_of(raw) == "an expression"
    }

    /// The type of a scalar of HCL, with the names of YAML and `expression` for something such as `var.x`.
    pub(crate) fn type_in_hcl(&self, id: NodeId) -> Option<&'static str> {
        let node = self.node(id);
        let raw = self.raw(node.span);
        (self.is_hcl() && node.kind == crate::Kind::Scalar).then(|| match hcl::kind_of(raw) {
            "a text" => "tag:yaml.org,2002:str",
            "true or false" => "tag:yaml.org,2002:bool",
            "null" => "tag:yaml.org,2002:null",
            "a number" if raw.contains(['.', 'e', 'E']) => "tag:yaml.org,2002:float",
            "a number" => "tag:yaml.org,2002:int",
            _ => "expression",
        })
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
    /// without another table between them. Empty in all other languages, where a map is one part of the text.
    pub fn table_spans(&self) -> HashMap<NodeId, Span> {
        let mut found: HashMap<NodeId, (Span, usize)> = HashMap::new();
        let statements = self.statements().iter().filter(|_| self.is_toml());
        for (number, statement) in statements.enumerate() {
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
