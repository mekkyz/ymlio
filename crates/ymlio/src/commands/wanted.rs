//! What the schemas inside of ymlio say about one place in a file.

use super::built_in::BuiltIn;
use super::judges::Judges;
use super::names::program_of;
use super::schema_files::named_in;
use std::collections::HashMap;
use ymlio_core::schema::{Wanted, WantedKey, names_at};
use ymlio_core::{NodeId, Tree};

const MOST_SHOWN: usize = 10;

impl Judges<'_> {
    /// `None` if it is not certain that one of these schemas is for the file.
    pub(crate) fn wanted(&self, file: &str, tree: &Tree, value: NodeId) -> Option<(BuiltIn, Wanted)> {
        let Judges::BuiltIn { kinds, others } = self else {
            return None;
        };
        let wanted = schema_for(file, tree)?;
        let schema = others.iter().find(|(other, _)| *other == wanted);
        let found = match schema {
            Some((_, schema)) => schema.wanted(tree, value),
            None => kinds.wanted(tree, value),
        };
        Some((wanted, found?))
    }

    /// The names of the file that fit at a key or a value, such as the other jobs of a workflow.
    pub(crate) fn names_at(&self, file: &str, tree: &Tree, node: NodeId) -> Vec<String> {
        let Judges::BuiltIn { kinds, .. } = self else {
            return Vec::new();
        };
        match schema_for(file, tree) {
            Some(BuiltIn::Kubernetes) => kinds.names_at(tree, node),
            Some(schema) => program_of(schema).map_or(Vec::new(), |program| names_at(tree, node, program)),
            None => Vec::new(),
        }
    }
}

/// The schema for a file, Kubernetes if nothing else is said. `None` if the file names one that is not in ymlio.
fn schema_for(file: &str, tree: &Tree) -> Option<BuiltIn> {
    let has_key = |wanted: &str| {
        let roots = tree.documents().iter().filter_map(|document| document.root);
        let mut keys = roots.flat_map(|root| tree.entries(root));
        keys.any(|(key, _)| tree.value(key) == wanted)
    };
    match named_in(tree) {
        Some((_, named)) => BuiltIn::of_address(&named),
        None => Some(BuiltIn::of_file(file, has_key).unwrap_or(BuiltIn::Kubernetes)),
    }
}

/// What the makers of a schema say about its keys.
pub(crate) struct Texts {
    all: &'static str,
    /// The lines for each place in the schema that was asked for.
    places: HashMap<String, &'static str>,
}

/// What they say about one key.
#[derive(Default)]
pub(crate) struct About {
    pub(crate) text: &'static str,
    /// What the value can be, if the schema itself does not say it.
    pub(crate) words: Vec<&'static str>,
    /// Such as an experiment, and a key that newer versions do not have.
    pub(crate) is_unusual: bool,
}

impl About {
    /// `words` are the ones that the schema itself names.
    pub(crate) fn shown(&self, words: &[String]) -> String {
        let mut words: Vec<&str> = words.iter().map(String::as_str).collect();
        if words.is_empty() {
            words.clone_from(&self.words);
        }
        let words = match words.len() {
            0 => None,
            1..=MOST_SHOWN => Some(format!("Possible values: {}", words.join(", "))),
            count => {
                words.truncate(MOST_SHOWN);
                Some(format!(
                    "Possible values: {} and {} more",
                    words.join(", "),
                    count - MOST_SHOWN
                ))
            }
        };
        let text = Some(self.text.to_string()).filter(|text| !text.is_empty());
        text.into_iter().chain(words).collect::<Vec<_>>().join("\n")
    }
}

/// Such as `a list, required`.
pub(crate) fn kinds(key: &WantedKey) -> String {
    let kinds = Some(key.kinds.join(" or ")).filter(|kinds| !kinds.is_empty());
    let required = key.is_required.then(|| "required".to_string());
    kinds.into_iter().chain(required).collect::<Vec<_>>().join(", ")
}

impl Texts {
    pub(crate) fn of(schema: BuiltIn) -> Texts {
        Texts {
            all: schema.texts(),
            places: HashMap::new(),
        }
    }

    pub(crate) fn about(&mut self, key: &WantedKey) -> About {
        let (mut about, mut is_usual) = (About::default(), false);
        for owner in &key.owners {
            let all = self.all;
            let lines = self.places.entry(owner.clone()).or_insert_with(|| below(all, owner));
            let mut rows = lines.lines().filter_map(|line| line.split_at_checked(1));
            let row = rows.find_map(|(mark, row)| Some((mark, row.strip_prefix(&key.name)?.strip_prefix('\t')?)));
            let Some((mark, row)) = row else { continue };
            is_usual |= mark == " ";
            about.is_unusual |= mark == "-";
            let mut row = row.split('\t');
            let text = row.next().unwrap_or_default();
            if about.text.is_empty() {
                about.text = text;
            }
            for word in row.next().unwrap_or_default().split_whitespace() {
                if !about.words.contains(&word) {
                    about.words.push(word);
                }
            }
        }
        about.is_unusual &= !is_usual;
        about
    }
}

/// The lines about the keys of a place.
fn below(all: &'static str, place: &str) -> &'static str {
    let line = format!("{place}\n");
    let start = if all.starts_with(&line) {
        Some(line.len())
    } else {
        all.find(&format!("\n{line}")).map(|start| start + 1 + line.len())
    };
    let rest = start.and_then(|start| all.get(start..)).unwrap_or_default();
    let end = rest.find("\n/").unwrap_or(rest.len());
    rest.get(..end).unwrap_or_default()
}
