//! Shows values on one short line.

use super::data::{COMMON_TAG, Data, Value, ValueId};
use crate::find::plural;
use crate::invisible::is_unseen;
use crate::reader::read;
use crate::text::push_escape;
use crate::toml::is_bare_key;
use crate::tree::Kind;

const LONGEST: usize = 60;
const SHOWN_BEFORE: usize = 15;
const DEEPEST: usize = 3;

pub(super) fn quoted(text: &str) -> String {
    let mut shown = String::from("\"");
    for character in text.chars() {
        match character {
            '"' | '\\' => shown.extend(['\\', character]),
            '\u{7}' => shown.push_str("\\a"),
            _ if is_unseen(character) => push_escape(&mut shown, character),
            _ => shown.push(character),
        }
    }
    shown.push('"');
    shown
}

/// True if the text would be read differently without quotes or could be confused with the rest of the line.
fn needs_quotes(text: &str) -> bool {
    read(text).needs_quotes()
        || text.trim() != text
        || text.ends_with(':')
        || text.starts_with(|first| "&*!|>'\"%@`{}[]?,#".contains(first))
        || [": ", " #", " -> "].iter().any(|mark| text.contains(mark))
        || text.contains(is_unseen)
}

fn cut(text: &[char], start: usize) -> String {
    let before = if start > 0 { "…" } else { "" };
    let rest = text.get(start..).unwrap_or_default();
    let behind = if rest.len() > LONGEST { "…" } else { "" };
    let shown: String = rest.iter().take(LONGEST).collect();
    format!("{before}{shown}{behind}")
}

impl Value<'_> {
    /// The tag, if the value alone does not imply it.
    fn shown_tag(&self) -> String {
        let Some(tag) = &self.tag else {
            return String::new();
        };
        let common = tag.strip_prefix(COMMON_TAG);
        let is_known = matches!(common, Some("map" | "seq" | "str" | "null"));
        if is_known || self.kind == Kind::Scalar && read(&self.text).yaml12.tag() == tag {
            return String::new();
        }
        let shown = common.map_or_else(|| tag.clone(), |name| format!("!!{name}"));
        if shown.contains(is_unseen) {
            quoted(&shown) + " "
        } else {
            shown + " "
        }
    }

    /// Null for every program.
    fn is_null(&self) -> bool {
        self.tag
            .as_ref()
            .is_some_and(|tag| tag.strip_prefix(COMMON_TAG) == Some("null"))
            || self.is_plain && read(&self.text).yaml12.tag() == "tag:yaml.org,2002:null"
    }

    /// Text for every program.
    fn is_text(&self) -> bool {
        match &self.tag {
            Some(tag) => tag.strip_prefix(COMMON_TAG) == Some("str"),
            None => self.kind == Kind::Scalar && !(self.is_plain && read(&self.text).needs_quotes()),
        }
    }
}

impl Data<'_> {
    pub(super) fn show(&self, id: ValueId) -> String {
        cut(&self.full(id, 0).chars().collect::<Vec<_>>(), 0)
    }

    /// Text that looks like a number or a switch is quoted.
    pub(super) fn show_key(&self, id: ValueId) -> String {
        let key = self.value(id);
        if self.tree.is_toml() {
            return if is_bare_key(&key.text) {
                key.text.to_string()
            } else {
                quoted(&key.text)
            };
        }
        if key.kind != Kind::Scalar {
            return quoted(&self.show(id));
        }
        let is_simple = |letter: char| letter.is_alphanumeric() || matches!(letter, '_' | '-');
        if key.is_text() && read(&key.text).needs_quotes() && !(key.is_plain || read(&key.text).is_rare)
            || key.text.is_empty()
            || !key.text.chars().all(is_simple)
        {
            return quoted(&key.text);
        }
        key.text.to_string()
    }

    fn full(&self, id: ValueId, depth: usize) -> String {
        let value = self.value(id);
        if self.tree.is_hcl() && value.kind == Kind::Scalar {
            // the quotes are the difference between a text and an expression there
            return if value.is_plain {
                value.text.lines().map(str::trim).collect::<Vec<_>>().join(" ")
            } else {
                quoted(&value.text)
            };
        }
        let tag = value.shown_tag();
        match value.kind {
            Kind::Map => tag + &self.full_map(id, depth),
            Kind::List => tag + &self.full_list(id, depth),
            _ if self.tree.is_toml() && value.is_plain => value.text.to_string(),
            _ if self.tree.is_toml() => quoted(&value.text),
            _ if value.is_null() => "null".into(),
            // old line breaks make unquoted text ambiguous, but it still has to fit on one line
            _ if value.is_text() && needs_quotes(&value.text) || !tag.is_empty() || value.text.contains(is_unseen) => {
                tag + &quoted(&value.text)
            }
            _ => value.text.to_string(),
        }
    }

    fn full_map(&self, id: ValueId, depth: usize) -> String {
        let entries = &self.value(id).entries;
        if entries.is_empty() {
            return "{}".into();
        }
        if depth < DEEPEST && entries.len() <= LONGEST / 4 {
            let is_toml = self.tree.is_toml();
            let show = |(key, value): &(ValueId, ValueId)| {
                let value = self.full(*value, depth + 1);
                if is_toml || self.tree.is_hcl() {
                    return format!("{} = {value}", self.show_key(*key));
                }
                format!("{}: {value}", self.full(*key, depth + 1))
            };
            let text = entries.iter().map(show).collect::<Vec<_>>().join(", ");
            let text = if is_toml {
                format!("{{ {text} }}")
            } else {
                format!("{{{text}}}")
            };
            if text.chars().count() <= LONGEST {
                return text;
            }
        }
        let name = self.identity(id).map(|name| format!(" ({})", name.show()));
        format!("map with {}{}", plural(entries.len(), "key"), name.unwrap_or_default())
    }

    fn full_list(&self, id: ValueId, depth: usize) -> String {
        let items = &self.value(id).items;
        if items.is_empty() {
            return "[]".into();
        }
        if depth < DEEPEST && items.len() <= LONGEST / 3 {
            let show = |item: &ValueId| self.full(*item, depth + 1);
            let text = items.iter().map(show).collect::<Vec<_>>().join(", ");
            if text.chars().count() + 2 <= LONGEST {
                return format!("[{text}]");
            }
        }
        format!("list with {}", plural(items.len(), "item"))
    }
}

/// Shortens two long values so that their first difference stays visible.
pub(super) fn show_both(old: (&Data, ValueId), new: (&Data, ValueId)) -> (String, String) {
    let full = |(data, id): (&Data, ValueId)| data.full(id, 0).chars().collect::<Vec<_>>();
    let in_quotes = |(data, id): (&Data, ValueId)| quoted(&data.value(id).text).chars().collect::<Vec<_>>();
    let (mut old_text, mut new_text) = (full(old), full(new));
    let (old_value, new_value) = (old.0.value(old.1), new.0.value(new.1));
    let is_one_quoted = needs_quotes(&old_value.text) != needs_quotes(&new_value.text);
    let is_other = |data: &Data| data.tree.dialect().is_some();
    let is_yaml = !is_other(old.0) && !is_other(new.0);
    if is_yaml && old_value.is_text() && new_value.is_text() && old_value.text != new_value.text && is_one_quoted {
        (old_text, new_text) = (in_quotes(old), in_quotes(new));
    }
    let same = old_text
        .iter()
        .zip(&new_text)
        .take_while(|(one, two)| one == two)
        .count();
    let start = if same >= LONGEST - SHOWN_BEFORE {
        same - SHOWN_BEFORE
    } else {
        0
    };
    (cut(&old_text, start), cut(&new_text, start))
}
