//! What a value means, and values from JSON.

use super::reader::{DEEPEST, parse_toml};
use super::scalar::{NORMAL, Type, one_time, type_of, written, written_key};
use crate::compare::decimal;
use crate::problem::{Problem, Result};
use crate::reader::Meaning;
use crate::tree::{Kind, NodeId, Style, Tree};

impl Tree<'_> {
    /// What a single value of TOML is, a date also if it is only a time. `None` in YAML.
    pub fn meaning_in_toml(&self, id: NodeId) -> Option<Meaning> {
        if !self.is_toml() || self.node(id).kind != Kind::Scalar {
            return None;
        }
        let raw = self.raw(self.node(id).span);
        let number = raw.replace('_', "");
        Some(match type_of(raw)? {
            Type::Text => Meaning::Text,
            Type::Boolean => Meaning::Boolean(raw == "true"),
            Type::Integer => Meaning::Integer(integer(&number)),
            Type::Float => Meaning::Float(number.parse().ok()?),
            Type::Time => Meaning::Date,
        })
    }
}

impl Tree<'_> {
    /// A single value of TOML in one spelling, the same for `0xFF` and `255`. `None` in YAML.
    pub fn one_spelling_in_toml(&self, id: NodeId) -> Option<String> {
        let raw = self.raw(self.node(id).span);
        Some(match self.meaning_in_toml(id)? {
            Meaning::Boolean(value) => value.to_string(),
            Meaning::Integer(Some(number)) => number.to_string(),
            Meaning::Float(number) => decimal(raw, number),
            Meaning::Date => one_time(raw),
            _ => self.value(id).into_owned(),
        })
    }
}

fn integer(number: &str) -> Option<i128> {
    let bases = [("0x", 16), ("0o", 8), ("0b", 2)];
    let other = bases
        .iter()
        .find_map(|(start, base)| Some((number.strip_prefix(start)?, *base)));
    match other {
        Some((digits, base)) => i128::from_str_radix(digits, base).ok(),
        None => number.parse().ok(),
    }
}

/// True for the text of one value, without a comment.
pub fn is_toml_value(text: &str) -> bool {
    let whole = format!("v={}", text.trim());
    let tree = parse_toml(&whole);
    let mut entries = tree.first_root().into_iter().flat_map(|root| tree.entries(root));
    let end = entries.next().map(|(_, value)| tree.node(value).span.end as usize);
    tree.problems().is_empty() && end == Some(whole.len()) && entries.next().is_none()
}

/// Writes a JSON value on one line, apart from texts with line breaks. TOML has no null.
pub(crate) fn from_json(json: &Tree, id: NodeId) -> Result<String> {
    in_brackets(json, id, 0)
}

fn in_brackets(json: &Tree, id: NodeId, depth: u32) -> Result<String> {
    if depth > DEEPEST {
        return Err(Problem::new("too-deep", "the new value is too deep for TOML", ""));
    }
    let inside = |id| in_brackets(json, id, depth + 1);
    let node = json.node(id);
    match node.kind {
        Kind::Map => {
            let entry = |(key, value)| Ok(format!("{} = {}", written_key(&json.value(key)), inside(value)?));
            let entries: Vec<String> = json.entries(id).map(entry).collect::<Result<_>>()?;
            Ok(match entries.as_slice() {
                [] => "{}".into(),
                entries => format!("{{ {} }}", entries.join(", ")),
            })
        }
        Kind::List => {
            let items: Vec<String> = json.children(id).map(inside).collect::<Result<_>>()?;
            Ok(format!("[{}]", items.join(", ")))
        }
        _ if node.style != Style::Plain => Ok(written(&json.value(id), NORMAL, "\n")),
        _ if json.is_tagged(id, "null") => Err(Problem::new("no-null", "TOML has no null, so leave it out", "")),
        _ => Ok(json.raw(node.span).to_string()),
    }
}
