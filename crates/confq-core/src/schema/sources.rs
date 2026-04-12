//! The files of a schema, and what a `$ref` in them leads to.

use super::uri::{decoded, join, split};
use crate::tree::{Kind, NodeId, Tree};
use std::collections::{BTreeSet, HashMap, HashSet};

/// A version of JSON Schema.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Draft {
    /// Draft 4.
    Four,
    /// Draft 6.
    Six,
    /// Draft 7.
    Seven,
    /// Draft 2019-09.
    Of2019,
    /// Draft 2020-12.
    Of2020,
}

impl Draft {
    /// The draft that a `$schema` names.
    fn named(address: &str) -> Option<Draft> {
        [
            ("draft-04", Draft::Four),
            ("draft-06", Draft::Six),
            ("draft-07", Draft::Seven),
            ("2019-09", Draft::Of2019),
            ("2020-12", Draft::Of2020),
        ]
        .into_iter()
        .find(|(name, _)| address.contains("json-schema.org") && address.contains(name))
        .map(|(_, draft)| draft)
    }
}

/// A place in one of the files.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct At {
    pub(super) file: usize,
    pub(super) node: NodeId,
}

/// A schema with an address of its own.
#[derive(Clone, Debug)]
struct Resource {
    address: String,
    draft: Draft,
    at: At,
    /// The schema of a CustomResourceDefinition.
    is_structural: bool,
}

#[derive(Debug, Default)]
pub(super) struct Sources<'t> {
    files: Vec<&'t Tree<'t>>,
    resources: Vec<Resource>,
    by_address: HashMap<String, usize>,
    starts: HashMap<At, usize>,
    anchors: HashMap<(usize, String), At>,
    references: Vec<At>,
}

/// Keywords with one schema, with a list of schemas, and with a schema behind each key.
const WITH_SCHEMAS: [&str; 24] = [
    "additionalItems",
    "additionalProperties",
    "allOf",
    "anyOf",
    "contains",
    "contentSchema",
    "else",
    "if",
    "items",
    "not",
    "oneOf",
    "prefixItems",
    "propertyNames",
    "then",
    "unevaluatedItems",
    "unevaluatedProperties",
    "$defs",
    "definitions",
    "dependencies",
    "dependentSchemas",
    "patternProperties",
    "properties",
    "extends",
    "disallow",
];

fn has_schema_behind_each_key(keyword: &str) -> bool {
    matches!(
        keyword,
        "$defs" | "definitions" | "dependencies" | "dependentSchemas" | "patternProperties" | "properties"
    )
}

impl<'t> Sources<'t> {
    /// `draft` counts for a file that names none.
    pub(super) fn add(&mut self, address: &str, tree: &'t Tree<'t>, draft: Draft) -> Option<At> {
        let root = tree.resolve(tree.first_root()?).ok()?;
        let at = At {
            file: self.files.len(),
            node: root,
        };
        self.files.push(tree);
        let (address, _) = split(address);
        let first = self.resources.len();
        let draft = self.named_draft(at).unwrap_or(draft);
        self.start(at, address.to_string(), draft);
        let (mut open, mut visited) = (vec![(at, first)], HashSet::new());
        while let Some((at, resource)) = open.pop() {
            // an alias comes later than the place that it leads to, and that place says which address counts
            if visited.insert(at) {
                let resource = self.enter(at, resource);
                open.extend(self.schemas_in(at).into_iter().rev().map(|at| (at, resource)));
            }
        }
        Some(at)
    }

    /// Adds the schema of a CustomResourceDefinition, which has no address.
    pub(super) fn add_structural(&mut self, tree: &'t Tree<'t>, node: NodeId) -> At {
        let at = At {
            file: self.files.len(),
            node,
        };
        self.files.push(tree);
        // OpenAPI 3.0 has the exclusiveMinimum of draft 4
        let number = self.start(at, String::new(), Draft::Four);
        if let Some(resource) = self.resources.get_mut(number) {
            resource.is_structural = true;
        }
        at
    }

    pub(super) fn is_start(&self, at: At) -> bool {
        self.starts.contains_key(&at)
    }

    pub(super) fn is_structural(&self, at: At) -> bool {
        self.resource_of(at).is_some_and(|resource| resource.is_structural)
    }

    /// True inside of `anyOf` and the like, which only add conditions to the schema of a CustomResourceDefinition.
    pub(super) fn is_condition(&self, at: At) -> bool {
        let tree = self.tree(at);
        let (mut steps, mut node) = (Vec::new(), at.node);
        while let Some(around) = tree.parent(node).filter(|_| !self.is_start(At { node, ..at })) {
            let key = tree.entries(around).find(|(_, value)| *value == node);
            steps.push(key.map(|(key, _)| tree.value(key)));
            node = around;
        }
        while let Some(step) = steps.pop() {
            match step.as_deref() {
                // the next step is the name of a key
                Some("properties") => drop(steps.pop()),
                Some("allOf" | "anyOf" | "oneOf" | "not") => return true,
                _ => {}
            }
        }
        false
    }

    /// True for the `metadata` of an object, where a CustomResourceDefinition can only limit the name.
    pub(super) fn is_metadata(&self, at: At) -> bool {
        let tree = self.tree(at);
        let below = |node: NodeId, wanted: &str| {
            let around = tree.parent(node)?;
            let (key, _) = tree.entries(around).find(|(_, value)| *value == node)?;
            (tree.value(key) == wanted).then_some(around)
        };
        let object = below(at.node, "metadata").and_then(|properties| below(properties, "properties"));
        object.is_some_and(|node| self.is_start(At { node, ..at }))
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "only Sources::add makes an At, after it has added the file"
    )]
    pub(super) fn tree(&self, at: At) -> &'t Tree<'t> {
        self.files[at.file]
    }

    fn start(&mut self, at: At, address: String, draft: Draft) -> usize {
        let number = self.resources.len();
        self.by_address.entry(address.clone()).or_insert(number);
        let is_structural = false;
        self.resources.push(Resource {
            address,
            draft,
            at,
            is_structural,
        });
        self.starts.insert(at, number);
        number
    }

    /// Remembers the address and the name of a schema. Returns the resource that it belongs to.
    fn enter(&mut self, at: At, around: usize) -> usize {
        let Some(Resource { address, draft, .. }) = self.resources.get(around).cloned() else {
            return around;
        };
        if self.text(at, "$ref").is_some() {
            self.references.push(at);
        }
        let text = |keyword| self.text(at, keyword);
        let mut resource = around;
        // up to draft 7, nothing counts next to a $ref
        let is_only_reference = draft <= Draft::Seven && text("$ref").is_some();
        let id = text(if draft == Draft::Four { "id" } else { "$id" });
        let names = [text("$anchor"), text("$dynamicAnchor")].map(|name| name.filter(|_| draft >= Draft::Of2019));
        if let Some(id) = id.filter(|_| !is_only_reference) {
            let (own, name) = split(&id);
            if !own.is_empty() {
                let draft = self.named_draft(at).unwrap_or(draft);
                let address = join(&address, own);
                resource = match self.starts.get(&at) {
                    Some(number) => {
                        let number = *number;
                        self.by_address.insert(address.clone(), number);
                        if let Some(resource) = self.resources.get_mut(number) {
                            resource.address = address;
                        }
                        number
                    }
                    None => self.start(at, address, draft),
                };
            }
            if !name.is_empty() && draft <= Draft::Seven {
                self.anchors.insert((resource, name.to_string()), at);
            }
        }
        for name in names.into_iter().flatten() {
            self.anchors.insert((resource, name), at);
        }
        resource
    }

    fn named_draft(&self, at: At) -> Option<Draft> {
        Draft::named(&self.text(at, "$schema")?)
    }

    fn text(&self, at: At, keyword: &str) -> Option<String> {
        let value = self.get(at, keyword)?;
        let tree = self.tree(value);
        tree.is_tagged(value.node, "str")
            .then(|| tree.value(value.node).into_owned())
    }

    /// What stands behind a key.
    pub(super) fn get(&self, at: At, wanted: &str) -> Option<At> {
        let tree = self.tree(at);
        let (_, value) = tree.entries(at.node).find(|(key, _)| tree.value(*key) == wanted)?;
        let node = tree.resolve(value).ok()?;
        Some(At { node, ..at })
    }

    pub(super) fn entries(&self, at: At) -> Vec<(String, At)> {
        let tree = self.tree(at);
        let entry = |(key, value): (NodeId, NodeId)| {
            let node = tree.resolve(value).ok()?;
            Some((tree.value(key).into_owned(), At { node, ..at }))
        };
        tree.entries(at.node).filter_map(entry).collect()
    }

    pub(super) fn items(&self, at: At) -> Vec<At> {
        let tree = self.tree(at);
        if tree.node(at.node).kind != Kind::List {
            return Vec::new();
        }
        let item = |node| {
            Some(At {
                node: tree.resolve(node).ok()?,
                ..at
            })
        };
        tree.children(at.node).filter_map(item).collect()
    }

    fn schemas_in(&self, at: At) -> Vec<At> {
        let entries = self.entries(at).into_iter();
        let known = entries.filter(|(keyword, _)| WITH_SCHEMAS.contains(&keyword.as_str()));
        let mut found = Vec::new();
        for (keyword, value) in known {
            if has_schema_behind_each_key(&keyword) {
                found.extend(self.entries(value).into_iter().map(|(_, schema)| schema));
            } else {
                found.push(value);
                found.extend(self.items(value));
            }
        }
        found
    }

    /// The nearest schema around a place that has an address of its own.
    fn resource_of(&self, at: At) -> Option<&Resource> {
        let tree = self.tree(at);
        let mut around = std::iter::successors(Some(at.node), |node| tree.parent(*node));
        let number = around.find_map(|node| self.starts.get(&At { node, ..at }))?;
        self.resources.get(*number)
    }

    pub(super) fn draft_of(&self, at: At) -> Draft {
        self.resource_of(at).map_or(Draft::Of2020, |resource| resource.draft)
    }

    /// The schema that a `$ref` means. The error is the address that is nowhere.
    pub(super) fn find(&self, from: At, reference: &str) -> Result<At, String> {
        let (address, fragment) = split(reference);
        let base = self.resource_of(from).map(|resource| resource.address.as_str());
        let address = join(base.unwrap_or_default(), address);
        let nowhere = || {
            if fragment.is_empty() {
                address.clone()
            } else {
                format!("{address}#{fragment}")
            }
        };
        let number = *self.by_address.get(&address).ok_or_else(nowhere)?;
        let start = self.resources.get(number).ok_or_else(nowhere)?.at;
        let fragment = decoded(fragment);
        if fragment.is_empty() {
            return Ok(start);
        }
        let found = match fragment.strip_prefix('/') {
            Some(steps) => steps.split('/').try_fold(start, |at, step| self.step(at, step)),
            None => self.anchors.get(&(number, fragment)).copied(),
        };
        found.ok_or_else(nowhere)
    }

    /// The whole file, if it is not there at all.
    pub(super) fn missing_part<'a>(&self, address: &'a str) -> &'a str {
        let (file, _) = split(address);
        if self.by_address.contains_key(file) {
            address
        } else {
            file
        }
    }

    /// The addresses of the files that a `$ref` needs and that are not there.
    pub(super) fn missing(&self) -> BTreeSet<String> {
        let address = |at: &At| {
            let reference = self.text(*at, "$ref")?;
            let base = self.resource_of(*at).map(|resource| resource.address.as_str());
            Some(join(base.unwrap_or_default(), split(&reference).0))
        };
        let addresses = self.references.iter().filter_map(address);
        addresses
            .filter(|address| !self.by_address.contains_key(address))
            .collect()
    }

    fn step(&self, at: At, step: &str) -> Option<At> {
        match self.tree(at).node(at.node).kind {
            Kind::List => self.items(at).get(step.parse::<usize>().ok()?).copied(),
            _ => self.get(at, &step.replace("~1", "/").replace("~0", "~")),
        }
    }
}
