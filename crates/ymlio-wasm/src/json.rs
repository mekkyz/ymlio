//! Writes JSON.

use ymlio_core::json::string;
use ymlio_core::text::visible;

pub(crate) fn object(fields: &[(&str, String)]) -> String {
    let fields: Vec<String> = fields
        .iter()
        .map(|(name, value)| format!("{}:{value}", string(name)))
        .collect();
    format!("{{{}}}", fields.join(","))
}

pub(crate) fn list(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(","))
}

/// Keeps invisible characters.
pub(crate) fn raw(text: &str) -> String {
    string(text)
}

/// Shows invisible characters as `\u202e`.
pub(crate) fn shown(text: &str) -> String {
    string(&visible(text))
}

pub(crate) fn optional(value: Option<String>) -> String {
    value.unwrap_or_else(|| "null".into())
}
