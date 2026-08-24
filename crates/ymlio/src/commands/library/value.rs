//! Writes a value of the file as JSON, as YAML 1.2 reads it.

use super::language::Language;
use super::request::parse_json;
use std::collections::HashSet;
use ymlio_core::json::string;
use ymlio_core::reader::{Meaning, read};
use ymlio_core::{JsonWriter, Kind, NodeId, Path, Problem, Result, Style, Tree};

/// JSON has no number for what stands behind it in a text, and `JSON.parse` would refuse or change it.
const MARK: &str = "\\u0000";
/// The largest whole number that JavaScript has exactly, 2 to the power of 53 without 1.
const LARGEST_EXACT: u64 = (1 << 53) - 1;
/// Each level takes a part of the stack, and Windows gives only 1 MB.
const DEEPEST: usize = 100;
/// Aliases and merge keys can make a small file endless.
const MOST_VALUES: usize = 1_000_000;

pub(super) fn value_as_json(tree: &Tree, value: NodeId, path: &Path, language: Language) -> Result<String> {
    if !tree.is_hcl() {
        return write_json(tree, value, language);
    }
    // as Terraform writes it: `${ }` around an expression, and a list for each block
    let json = JsonWriter::new(tree).write(value, path)?;
    let tree = parse_json(&json);
    let root = tree.documents().first().and_then(|document| document.root);
    root.map_or_else(|| Ok(json.clone()), |root| write_json(&tree, root, language))
}

fn write_json(tree: &Tree, value: NodeId, language: Language) -> Result<String> {
    let mut writer = Writer {
        tree,
        language,
        json: String::new(),
        count: 0,
    };
    writer.write(value, 0)?;
    Ok(writer.json)
}

/// True for a value that `get` gives now, with its keys in the same order.
pub(super) fn is_same(tree: &Tree, (old, path): (NodeId, &Path), new: &str, language: Language) -> bool {
    let Ok(old) = value_as_json(tree, old, path, Language::Python) else {
        return false;
    };
    let trees = (&parse_json(&old), &parse_json(new));
    let roots = trees.0.documents().first().zip(trees.1.documents().first());
    let roots = roots.and_then(|(old, new)| old.root.zip(new.root));
    roots.is_some_and(|roots| is_same_json(trees, roots, language))
}

fn is_same_json(trees: (&Tree, &Tree), (old, new): (NodeId, NodeId), language: Language) -> bool {
    let nodes = (trees.0.node(old), trees.1.node(new));
    let is_text = (nodes.0.style == Style::Double, nodes.1.style == Style::Double);
    match (nodes.0.kind, nodes.1.kind) {
        (Kind::Scalar, Kind::Scalar) if is_text == (true, true) => trees.0.value(old) == trees.1.value(new),
        (Kind::Scalar, Kind::Scalar) if is_text == (false, false) => {
            let old = word_as_json(&trees.0.value(old));
            old.zip(word_as_json(&trees.1.value(new))).is_some_and(|(old, new)| {
                // JavaScript cannot tell 1 from 1.0
                old == new || language == Language::JavaScript && is_same_number(&new, &old)
            })
        }
        // the keys of a map are children too
        (Kind::Map, Kind::Map) | (Kind::List, Kind::List) => {
            let (mut old, new): (Vec<_>, Vec<_>) = (trees.0.children(old).collect(), trees.1.children(new).collect());
            if nodes.0.kind == Kind::Map && language == Language::JavaScript {
                old = with_numbers_first(trees.0, &old);
            }
            let mut pairs = old.iter().copied().zip(new.iter().copied());
            old.len() == new.len() && pairs.all(|pair| is_same_json(trees, pair, language))
        }
        _ => false,
    }
}

/// The keys and values as an object in JavaScript has them. Its keys such as `80` always come first.
fn with_numbers_first(tree: &Tree, map: &[NodeId]) -> Vec<NodeId> {
    let number = |entry: &&[NodeId]| {
        let name = tree.value(*entry.first()?);
        let number = name.parse::<u32>().ok()?;
        (number < u32::MAX && number.to_string() == name).then_some(number)
    };
    let mut entries: Vec<&[NodeId]> = map.chunks(2).collect();
    entries.sort_by_key(|entry| number(entry).map_or((true, 0), |number| (false, number)));
    entries.concat()
}

/// A single value. A number has the form that Python would give it.
pub(super) fn single_as_json(tree: &Tree, value: NodeId) -> String {
    let (tag, text) = (tree.tag(value), tree.value(value));
    if let Some(meaning) = tree.meaning_in_toml(value) {
        return meaning_as_json(meaning, &text).unwrap_or_else(|| string(&text));
    }
    match tag.strip_prefix("tag:yaml.org,2002:") {
        Some("float") => word_as_json(&text).map(|word| match read(&text).yaml12 {
            Meaning::Integer(_) => word + ".0",
            _ => word,
        }),
        Some("null" | "bool" | "int") => word_as_json(&text),
        _ => None,
    }
    .unwrap_or_else(|| string(&text))
}

/// `None` for a text. Python also reads `NaN` and `Infinity`.
pub(super) fn word_as_json(word: &str) -> Option<String> {
    meaning_as_json(read(word).yaml12, word)
}

fn meaning_as_json(meaning: Meaning, word: &str) -> Option<String> {
    match meaning {
        Meaning::Null => Some("null".into()),
        Meaning::Boolean(is_true) => Some(is_true.to_string()),
        Meaning::Integer(Some(number)) => Some(number.to_string()),
        Meaning::Integer(None) => long_number(word),
        Meaning::Float(number) if number.is_nan() => Some("NaN".into()),
        Meaning::Float(number) if number.is_infinite() => {
            let sign = if number < 0.0 { "-" } else { "" };
            Some(format!("{sign}Infinity"))
        }
        Meaning::Float(number) => Some(format!("{number:?}")),
        _ => None,
    }
}

/// JSON has no plus sign and no zeros in front.
fn long_number(word: &str) -> Option<String> {
    let sign = if word.starts_with('-') { "-" } else { "" };
    let digits = word.trim_start_matches(['-', '+']).trim_start_matches('0');
    let is_decimal = digits.bytes().all(|byte| byte.is_ascii_digit());
    is_decimal.then(|| format!("{sign}{digits}"))
}

/// For JavaScript. A text that starts with the mark gets a second one.
fn marked(json: String) -> String {
    if let Some(text) = json.strip_prefix('"') {
        return if text.starts_with(MARK) {
            format!("\"{MARK}{text}")
        } else {
            json
        };
    }
    let digits = json.trim_start_matches('-');
    let is_whole = digits.bytes().all(|byte| byte.is_ascii_digit());
    let is_exact = digits.parse().is_ok_and(|number: u64| number <= LARGEST_EXACT);
    if matches!(digits, "NaN" | "Infinity") || is_whole && !is_exact {
        return format!("\"{MARK}{json}\"");
    }
    json
}

/// True for 1 and a 1.0 in the file, but not for two large whole numbers.
pub(super) fn is_same_number(new: &str, old: &str) -> bool {
    let numbers = (new.parse::<f64>(), old.parse::<f64>());
    old.contains(['.', 'e']) && matches!(numbers, (Ok(new), Ok(old)) if new == old)
}

struct Writer<'t> {
    tree: &'t Tree<'t>,
    language: Language,
    json: String,
    count: usize,
}

impl Writer<'_> {
    /// Follows an alias, and stops before there is too much.
    fn enter(&mut self, value: NodeId, depth: usize) -> Result<NodeId> {
        let value = self.tree.resolve(value)?;
        self.count += 1;
        if depth <= DEEPEST && self.count <= MOST_VALUES {
            return Ok(value);
        }
        Err(self.problem("too-large", "this value is too large or too deep to read", value))
    }

    fn write(&mut self, value: NodeId, depth: usize) -> Result<()> {
        let tree = self.tree;
        let value = self.enter(value, depth)?;
        match tree.node(value).kind {
            Kind::Map if tree.bare_action(value).is_some() => {
                let line = tree.place(tree.node(value).span.start).line;
                let message = format!(
                    "a template action on line {line} belongs to this value, so only the template decides what it is"
                );
                return Err(self.problem("template-action", message, value));
            }
            Kind::Map => {
                let entries = self.entries(value, depth)?;
                self.json.push('{');
                for (number, (key, value)) in entries.into_iter().enumerate() {
                    let comma = if number > 0 { ", " } else { "" };
                    self.json.push_str(&format!("{comma}{}: ", string(&key)));
                    self.write(value, depth + 1)?;
                }
                self.json.push('}');
            }
            Kind::List => {
                self.json.push('[');
                for (number, item) in tree.children(value).enumerate() {
                    self.json.push_str(if number > 0 { ", " } else { "" });
                    self.write(item, depth + 1)?;
                }
                self.json.push(']');
            }
            Kind::Scalar | Kind::Alias => {
                let json = single_as_json(tree, value);
                self.json.push_str(&match self.language {
                    Language::Python => json,
                    Language::JavaScript => marked(json),
                });
            }
        }
        Ok(())
    }

    /// The entries of a map. The ones behind `<<` come first and lose against its own.
    fn entries(&mut self, map: NodeId, depth: usize) -> Result<Vec<(String, NodeId)>> {
        let tree = self.tree;
        let (mut own, mut merged) = (Entries::default(), Entries::default());
        let mut merge_key = None;
        for (key, value) in tree.entries(map) {
            if tree.is_merge_key(key) {
                if merge_key.replace(key).is_some() {
                    return Err(self.problem("double-key", "the merge key << appears twice", key));
                }
                self.merge(key, value, depth + 1, &mut merged)?;
                continue;
            }
            let key = tree.resolve(key)?;
            let name = match tree.node(key).kind {
                Kind::Scalar => tree.value(key).into_owned(),
                _ => tree.raw(tree.node(key).span).to_string(),
            };
            if !own.add(name.clone(), value) {
                let message = format!("the key {} appears twice", string(&name));
                return Err(self.problem("double-key", message, key));
            }
        }
        merged.list.retain(|(name, _)| !own.names.contains(name));
        merged.list.append(&mut own.list);
        Ok(merged.list)
    }

    /// One map, or several in a list. The first one with a key wins.
    fn merge(&mut self, key: NodeId, value: NodeId, depth: usize, merged: &mut Entries) -> Result<()> {
        let source = self.enter(value, depth)?;
        let maps = match self.tree.node(source).kind {
            Kind::List => self.tree.children(source).collect(),
            _ => vec![source],
        };
        for map in maps {
            let map = self.enter(map, depth)?;
            if self.tree.node(map).kind != Kind::Map {
                return Err(self.problem("merge-without-map", "a merge key << has no map", key));
            }
            for (name, value) in self.entries(map, depth)? {
                self.enter(value, depth)?;
                merged.add(name, value);
            }
        }
        Ok(())
    }

    fn problem(&self, code: &'static str, message: impl Into<String>, at: NodeId) -> Problem {
        let place = self.tree.place(self.tree.node(at).span.start);
        Problem::new(code, message, "").at(place)
    }
}

#[derive(Default)]
struct Entries {
    names: HashSet<String>,
    list: Vec<(String, NodeId)>,
}

impl Entries {
    /// False if there is one with this name.
    fn add(&mut self, name: String, value: NodeId) -> bool {
        let is_new = self.names.insert(name.clone());
        if is_new {
            self.list.push((name, value));
        }
        is_new
    }
}
