//! Compares YAML with a JSON Schema.

mod branches;
mod checker;
mod kinds;
mod names;
mod number;
mod pattern;
mod places;
mod report;
mod rules;
mod sources;
mod uri;
mod values;
mod wanted;

pub use kinds::{Compared, Kinds, Role, defines_kinds};
pub use names::{Program, names_at, unknown_names};
pub use report::Rule;
pub use sources::Draft;
pub use wanted::{Wanted, WantedKey, can_have_more};

use crate::lint::{Finding, add_line_hashes};
use crate::path::{Path, Step};
use crate::problem::{Note, Problem, Result};
use crate::text::listed;
use crate::tree::{Kind, NodeId, Style, Tree};
use checker::{Checker, Outcome, has_code};
use rules::Rules;
use sources::{At, Sources};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use values::Values;

/// Schemas and values can lead into each other so often. This keeps the stack small.
const DEEPEST: usize = 200;

/// The file that is compared, next to the numbers of the schema files.
const INSTANCE: usize = usize::MAX;

const MOST_SHOWN: usize = 5;

/// The rules of some schema files, each read when it is needed.
#[derive(Debug)]
struct Book<'t> {
    sources: Sources<'t>,
    is_kubernetes: bool,
    /// The program is written in Go: capital letters do not matter in the keys that the schema knows, and an empty text is like null.
    is_for_go: bool,
    /// Null counts as a key that is not there.
    is_null_nothing: bool,
    /// For a `values.yaml` of Helm. More values can come from somewhere else.
    is_for_values: bool,
    /// All keys of a schema that gets new ones at any time. A key that nobody knows is no mistake there.
    all_keys: Option<HashSet<String>>,
    /// With the offset of each.
    new_keys: RefCell<BTreeSet<(String, u32)>>,
    rules: RefCell<HashMap<At, Rc<Rules>>>,
    values: RefCell<Values>,
}

impl<'t> Book<'t> {
    fn new(sources: Sources<'t>, is_kubernetes: bool) -> Book<'t> {
        Book {
            sources,
            is_kubernetes,
            is_for_go: false,
            is_null_nothing: is_kubernetes,
            is_for_values: false,
            all_keys: None,
            new_keys: RefCell::default(),
            rules: RefCell::default(),
            values: RefCell::default(),
        }
    }

    fn rules(&self, at: At) -> Rc<Rules> {
        if let Some(rules) = self.rules.borrow().get(&at) {
            return Rc::clone(rules);
        }
        let rules = Rc::new(Rules::read(&self.sources, at, &mut self.values.borrow_mut()));
        self.rules.borrow_mut().insert(at, Rc::clone(&rules));
        rules
    }

    /// True for a key that may have come after this version. Such a key is named in a note.
    fn is_new(&self, key: &str) -> bool {
        self.all_keys.as_ref().is_some_and(|known| !known.contains(key))
    }

    fn checker<'c>(&'c self, tree: &'c Tree<'c>) -> Checker<'c, 'c> {
        self.values.borrow_mut().forget(INSTANCE);
        Checker::new(self, tree)
    }

    /// What could not be checked so far, because a part of the schema cannot be read.
    fn notes(&self) -> Vec<Note> {
        let rules = self.rules.borrow();
        let missing = rules.values().filter_map(|rules| rules.missing());
        let missing: BTreeSet<&str> = missing.map(|address| self.sources.missing_part(address)).collect();
        let patterns: usize = rules.values().map(|rules| rules.unread_patterns()).sum();
        let missing = missing
            .into_iter()
            .map(|address| format!("{address} is not there, so what the schema says in it is not checked"));
        let unread = match patterns {
            0 => None,
            1 => Some("1 pattern of the schema cannot be read, so it is not checked".to_string()),
            _ => Some(format!(
                "{patterns} patterns of the schema cannot be read, so they are not checked"
            )),
        };
        let new = self.new_keys.borrow();
        let new: BTreeSet<&String> = new.iter().map(|(key, _)| key).collect();
        let new: Vec<String> = new.into_iter().map(|key| shown_key(key)).collect();
        let strange = match new.as_slice() {
            [] => None,
            [key] => Some(about_new_key(key)),
            _ => Some(format!(
                "these keys are not known in this version of ymlio, so they are not checked: {}",
                listed(&new, MOST_SHOWN)
            )),
        };
        missing.chain(unread).chain(strange).map(Note::new).collect()
    }
}

/// A JSON Schema, read from JSON or YAML.
#[derive(Debug)]
pub struct Schema<'t> {
    book: Book<'t>,
    root: At,
}

impl<'t> Schema<'t> {
    /// The first file is the schema, a `$ref` in it can lead to the other ones. Each comes with its address. `draft` counts for
    /// files without a `$schema`.
    pub fn new(files: &[(&str, &'t Tree<'t>)], draft: Draft) -> Result<Schema<'t>> {
        let mut sources = Sources::default();
        let mut root = None;
        for (address, tree) in files {
            tree.check()?;
            let start = sources.add(address, tree, draft);
            root = root.or(start.map(|start| (start, *tree)));
        }
        let (root, tree) = root.ok_or_else(|| Problem::new("no-schema", "there is no schema", "name its file"))?;
        if tree.node(root.node).kind != Kind::Map && !tree.is_tagged(root.node, "bool") {
            let hint = "a JSON Schema is a map with keys such as properties";
            return Err(Problem::new("no-schema", "this is no schema", hint));
        }
        let mut book = Book::new(sources, false);
        if book.sources.get(root, "x-grows").is_some() {
            book.all_keys = Some(files.iter().flat_map(|(_, tree)| keys_in(tree)).collect());
        }
        book.is_for_go = book.sources.get(root, "x-for-go").is_some();
        book.is_null_nothing = book.sources.get(root, "x-null-is-nothing").is_some();
        Ok(Schema { book, root })
    }

    /// The schema for a `values.yaml` of Helm. Nothing is missing there, and null is no value.
    pub fn for_values(mut self) -> Schema<'t> {
        self.book.is_for_values = true;
        self
    }

    /// The addresses of the files that a `$ref` needs and that are not there. What they say is not checked.
    pub fn missing_files(&self) -> BTreeSet<String> {
        self.book.sources.missing()
    }

    /// What could not be checked so far, because a part of the schema cannot be read.
    pub fn notes(&self) -> Vec<Note> {
        self.book.notes()
    }

    /// A note at each key of the files that may have come after the schema, if `tree` was the only file so far.
    pub fn new_keys(&self, tree: &Tree) -> Vec<Note> {
        let new = self.book.new_keys.borrow();
        let new = new.iter();
        new.map(|(key, start)| Note::new(about_new_key(&shown_key(key))).at(tree.place(*start)))
            .collect()
    }

    /// True if a document fits the schema, as far as ymlio understands both.
    pub fn fits(&self, tree: &Tree, document: usize) -> bool {
        let (_, outcome) = self.compare(tree, document);
        outcome.fits()
    }

    /// What does not fit in a document, from top to bottom. No message shows a value of the file.
    pub fn check(&self, tree: &Tree, document: usize) -> Vec<Finding<Rule>> {
        let (checker, outcome) = self.compare(tree, document);
        let mut findings = report::findings(&checker, outcome.found);
        add_line_hashes(tree, &mut findings);
        findings
    }

    fn compare<'c>(&'c self, tree: &'c Tree<'c>, document: usize) -> (Checker<'c, 'c>, Outcome) {
        let mut checker = self.book.checker(tree);
        checker.is_open |= has_code(tree, document);
        let root = tree.documents().get(document).and_then(|document| document.root);
        // nothing between two --- is no mistake
        let root = root.filter(|root| tree.node(*root).style != Style::Empty);
        let outcome = root.map(|root| checker.check(self.root, root));
        (checker, outcome.unwrap_or_default())
    }
}

fn shown_key(key: &str) -> String {
    Path::from_iter([Step::Key(key.to_string())]).to_string()
}

fn about_new_key(key: &str) -> String {
    format!("{key} is a key that this version of ymlio does not know, so it is not checked")
}

/// Every key that is written below a `properties`.
fn keys_in(tree: &Tree) -> Vec<String> {
    let mut open: Vec<NodeId> = tree.roots().collect();
    let mut keys = Vec::new();
    while let Some(node) = open.pop() {
        for (key, value) in tree.entries(node) {
            if tree.value(key) == "properties" {
                keys.extend(tree.entries(value).map(|(key, _)| tree.value(key).into_owned()));
            }
        }
        open.extend(tree.children(node));
    }
    keys
}
