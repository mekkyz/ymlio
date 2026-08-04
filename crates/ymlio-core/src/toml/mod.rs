//! TOML in the same tree as YAML, so paths, conditions and answers are the same.

mod data;
mod edit;
mod hcl;
mod hcl_add;
mod hcl_replace;
#[cfg(feature = "second-opinion")]
pub(crate) mod hcl_second;
#[cfg(test)]
mod hcl_tests;
mod reader;
mod scalar;
#[cfg(feature = "second-opinion")]
pub(crate) mod second_opinion;
mod show;
#[cfg(test)]
mod tests;

pub(crate) use edit::{delete, finish, set};
pub use hcl::{is_hcl_name, parse_hcl};
pub use reader::parse_toml;
pub(crate) use show::get;

use crate::path::Path;
use crate::text::Span;
use crate::tree::{Node, NodeId, Tree};
use std::borrow::Cow;
use std::collections::HashMap;

/// True for a name that ends with `.toml`.
pub fn is_toml_name(name: &str) -> bool {
    let end = name.len().checked_sub(5).and_then(|start| name.get(start..));
    end.is_some_and(|end| end.eq_ignore_ascii_case(".toml"))
}

/// True for a file that is read as TOML.
pub fn reads_as_toml(name: &str, text: &str) -> bool {
    Language::of(name, text) == Some(Language::Toml)
}

/// True for a text of HCL that can be neither TOML nor a map or a list of YAML.
pub fn is_only_hcl(text: &str) -> bool {
    let tree = Language::Hcl.parse(text);
    let is_filled = tree
        .first_root()
        .is_some_and(|root| tree.children(root).next().is_some());
    is_filled
        && tree.problems().is_empty()
        && !Language::Toml.parse(text).problems().is_empty()
        && !is_yaml_collection(text)
}

fn is_yaml_collection(text: &str) -> bool {
    let tree = crate::parse(text);
    // each line of a broken file can look like a key, as in: a = "b: c"
    let is_line = |(key, _): (NodeId, NodeId)| tree.raw(tree.node(key).span).contains(['=', '{']);
    tree.problems().is_empty()
        && tree
            .first_root()
            .is_some_and(|root| tree.node(root).is_collection() && !tree.entries(root).any(is_line))
}

/// A language that is read into the same tree as YAML.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Language {
    /// `.toml`
    #[default]
    Toml,
    /// `.hcl` and `.nomad`, as in Terragrunt, Packer, Nomad and Docker Bake.
    Hcl,
    /// `.tf`, which has only blocks at the top.
    Terraform,
    /// `.tfvars` and `.pkrvars.hcl`, which have only values at the top.
    TerraformVariables,
}

impl Language {
    /// The language of a file by its name, `None` for YAML. A text that only YAML can read stays YAML, as in 1.0.
    pub fn of(name: &str, text: &str) -> Option<Language> {
        let language = match () {
            () if is_toml_name(name) => Language::Toml,
            () => hcl::language_of(name)?,
        };
        let is_other = language.parse(text).problems().is_empty() || !is_yaml_collection(text);
        is_other.then_some(language)
    }

    /// Reads a text in this language.
    pub fn parse(self, text: &str) -> Tree<'_> {
        reader::parse_as(text, self)
    }

    /// Its name, for messages.
    pub fn name(self) -> &'static str {
        match self {
            Language::Toml => "TOML",
            _ => "HCL",
        }
    }

    /// True for Terraform and all others with the same form.
    pub fn is_hcl(self) -> bool {
        self != Language::Toml
    }
}

/// The text of a scalar.
pub(crate) fn value<'text>(language: Language, node: &Node, raw: &'text str) -> Cow<'text, str> {
    match language {
        Language::Toml => scalar::value(node, raw),
        _ => hcl::value(node, raw),
    }
}

/// What a scalar is, for people and for the proof. Empty for something unknown.
fn kind_of(language: Language, raw: &str) -> &'static str {
    match language {
        Language::Toml => scalar::type_of(raw).map_or("", scalar::Type::name),
        _ => hcl::kind_of(raw),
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
    pub(crate) language: Language,
    pub(crate) statements: Vec<Statement>,
    pub(crate) origins: HashMap<NodeId, Origin>,
}

impl Tree<'_> {
    /// True if the text was read as TOML.
    pub fn is_toml(&self) -> bool {
        self.toml.is_some()
    }

    /// `None` for YAML.
    pub fn language(&self) -> Option<Language> {
        self.toml.as_ref().map(|layout| layout.language)
    }

    pub(crate) fn is_hcl(&self) -> bool {
        self.language().is_some_and(Language::is_hcl)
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

    pub(crate) fn origin(&self, id: NodeId) -> Option<Origin> {
        self.toml.as_ref()?.origins.get(&id).copied()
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
