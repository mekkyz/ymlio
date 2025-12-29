//! Names that a file gives in one place and uses in another one, such as the jobs of a workflow and `needs`.

use super::report::{Rule, finding_at};
use crate::lint::{Finding, add_line_hashes};
use crate::suggest::{closest, path_of};
use crate::text::listed;
use crate::tree::{Kind, NodeId, Tree};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// A program that refuses a name that the file does not have. Objects of Kubernetes are compared by [`super::Kinds`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Program {
    /// The workflows of GitHub: `needs`.
    Workflow,
    /// Compose: `depends_on`, `networks`, `volumes`, `secrets`, `configs` and `models`.
    Compose,
}

/// The names that belong to a place.
#[derive(Debug, Default)]
struct Known {
    /// Such as `job of this workflow`.
    what: &'static str,
    /// The key that has them.
    place: &'static str,
    names: Vec<String>,
    /// The same ones, to find them quickly.
    set: HashSet<String>,
}

impl Known {
    fn new(what: &'static str, place: &'static str, names: Vec<String>) -> Rc<Known> {
        let set = names.iter().cloned().collect();
        Rc::new(Known {
            what,
            place,
            names,
            set,
        })
    }

    fn has(&self, name: &str) -> bool {
        // Compose has this network without being told
        self.set.contains(name) || self.place == "networks" && name == "default"
    }
}

/// A place where such a name is used.
#[derive(Debug)]
struct Use<'t> {
    /// A key or a value.
    node: NodeId,
    name: Cow<'t, str>,
    known: Rc<Known>,
    /// The job or service around it, if it cannot name itself.
    own: Option<String>,
    /// The program goes on without it.
    is_optional: bool,
}

/// What the program refuses in a file, from top to bottom. Nothing in a template, and in a Compose file that names another one.
/// If the file is perhaps not the `whole` project, a name only counts next to other ones of its kind.
pub fn unknown_names(tree: &Tree, program: Program, whole: bool) -> Vec<Finding<Rule>> {
    if tree.is_template() || program == Program::Compose && names_other_files(tree) {
        return Vec::new();
    }
    let mut uses = uses(tree, program);
    let has_others = |used: &Use| used.known.names.iter().any(|name| Some(name) != used.own.as_ref());
    uses.retain(|used| whole || has_others(used));
    let mut found = findings(tree, &uses);
    add_line_hashes(tree.text(), &mut found);
    found
}

/// What the API server refuses in an object that is complete.
pub(super) fn unknown_in_object(tree: &Tree, object: NodeId, kind: &str) -> Vec<Finding<Rule>> {
    if tree.is_template() {
        return Vec::new();
    }
    let mut found = findings(tree, &volumes(tree, object, kind));
    found.extend(other_labels(tree, object, kind));
    // a patch for something that has the names
    let is_patch = || tree.below(object).any(|id| tree.value(id).starts_with("$patch"));
    if !found.is_empty() && is_patch() {
        found.clear();
    }
    found
}

fn names_other_files(tree: &Tree) -> bool {
    let extends = |root: NodeId| {
        let services = get(tree, root, "services").map(|services| entries(tree, services));
        let mut services = services.into_iter().flatten().filter_map(|service| service.value);
        services.any(|service| entries(tree, service).iter().any(|entry| entry.name == "extends"))
    };
    let is_open = |root| entries(tree, root).iter().any(|entry| entry.name == "include") || extends(root);
    // Compose reads several documents like several files
    tree.documents().len() > 1 || tree.roots().any(is_open)
}

fn findings(tree: &Tree, uses: &[Use]) -> Vec<Finding<Rule>> {
    let mut seen = HashSet::new();
    let is_wrong = |used: &&Use| {
        let is_known = used.known.has(&used.name) || used.is_optional || is_open(tree, used.node);
        !is_known && seen.insert(used.node)
    };
    let wrong = uses.iter().filter(is_wrong);
    let mut found: Vec<_> = wrong.map(|used| finding(tree, used)).collect();
    found.sort_by_key(|finding| finding.place.offset);
    found
}

fn finding(tree: &Tree, used: &Use) -> Finding<Rule> {
    const MOST_SHOWN: usize = 5;
    const MOST_COMPARED: usize = 200;
    let Known { what, place, names, .. } = &*used.known;
    let message = format!("{} is no {what}.", path_of(tree, used.node));
    let compared = if names.len() > MOST_COMPARED {
        &[]
    } else {
        names.as_slice()
    };
    let fix = match closest(&used.name, compared.iter().map(String::as_str)) {
        Some(name) => format!("Did you mean {name}?"),
        None if names.is_empty() => format!("Add it to {place}."),
        None => format!("{place} has {}.", listed(names, MOST_SHOWN)),
    };
    finding_at(tree, Rule::UnknownName, used.node, message, fix)
}

fn uses<'t>(tree: &'t Tree, program: Program) -> Vec<Use<'t>> {
    let roots = tree.documents().iter().filter_map(|document| document.root);
    let mut found = Vec::new();
    for root in roots {
        match program {
            Program::Workflow => add_jobs(tree, root, &mut found),
            Program::Compose => add_services(tree, root, &mut found),
        }
    }
    found
}

fn add_jobs<'t>(tree: &'t Tree, root: NodeId, found: &mut Vec<Use<'t>>) {
    let Some(jobs) = get(tree, root, "jobs") else { return };
    let jobs = entries(tree, jobs);
    let known = Known::new(
        "job of this workflow",
        "jobs",
        jobs.iter().map(|entry| entry.name.to_string()).collect(),
    );
    let same: HashMap<String, &str> = known
        .names
        .iter()
        .map(|name| (name.to_lowercase(), name.as_str()))
        .collect();
    for job in &jobs {
        let Some(needs) = job.value.and_then(|job| get(tree, job, "needs")) else {
            continue;
        };
        let needed = match tree.node(needs).kind {
            Kind::List => named(tree, needs),
            Kind::Scalar => vec![(needs, tree.value(needs))],
            _ => Vec::new(),
        };
        for (node, name) in needed {
            // GitHub does not look at capital letters
            let same = same.get(&name.to_lowercase());
            found.push(Use {
                node,
                name: same.map_or(name, |same| same.to_string().into()),
                known: Rc::clone(&known),
                own: Some(job.name.to_string()),
                is_optional: false,
            });
        }
    }
}

fn add_services<'t>(tree: &'t Tree, root: NodeId, found: &mut Vec<Use<'t>>) {
    let names = |place: &str| -> Vec<String> {
        let entries = get(tree, root, place).map(|map| entries(tree, map)).unwrap_or_default();
        entries.into_iter().map(|entry| entry.name.into_owned()).collect()
    };
    let known = |what, place, more: Vec<String>| {
        let mut names = names(place);
        names.extend(more);
        Known::new(what, place, names)
    };
    let services = known("service of this file", "services", Vec::new());
    let both = known("service or job of this file", "services", names("jobs"));
    let volumes = known("volume of this file", "volumes", Vec::new());
    let others = [
        ("secrets", known("secret of this file", "secrets", Vec::new())),
        ("configs", known("config of this file", "configs", Vec::new())),
        ("models", known("model of this file", "models", Vec::new())),
        ("networks", known("network of this file", "networks", Vec::new())),
    ];
    for (place, depends) in [("services", &services), ("jobs", &both)] {
        let around = get(tree, root, place).map(|map| entries(tree, map)).unwrap_or_default();
        for entry in around {
            let Some(service) = entry.value else { continue };
            let mut add = |(node, name), known: &Rc<Known>, own: Option<String>, is_optional| {
                found.push(Use {
                    node,
                    name,
                    known: Rc::clone(known),
                    own,
                    is_optional,
                });
            };
            if let Some(needed) = get(tree, service, "depends_on") {
                let is_optional = |node: NodeId| {
                    let mut entries = tree.entries(needed);
                    let value = entries.find(|(key, _)| *key == node).map(|(_, value)| value);
                    let required = value.and_then(|value| get(tree, value, "required"));
                    required.is_some_and(|required| tree.value(required) != "true")
                };
                named(tree, needed).into_iter().for_each(|(node, name)| {
                    add((node, name), depends, Some(entry.name.to_string()), is_optional(node))
                });
            }
            for (key, known) in &others {
                let used = get(tree, service, key)
                    .map(|used| named(tree, used))
                    .unwrap_or_default();
                used.into_iter().for_each(|used| add(used, known, None, false));
            }
            let used = get(tree, service, "volumes")
                .map(|used| named_volumes(tree, used))
                .unwrap_or_default();
            used.into_iter()
                .for_each(|(node, name, is_unfinished)| add((node, name), &volumes, None, is_unfinished));
        }
    }
}

/// The items of a list or the keys of a map. An item can also have the name as its `source`.
fn named<'t>(tree: &'t Tree, value: NodeId) -> Vec<(NodeId, Cow<'t, str>)> {
    if tree.node(value).kind == Kind::Map {
        let entries = entries(tree, value).into_iter();
        return entries.map(|entry| (entry.key, entry.name)).collect();
    }
    let items = tree.children(value).filter_map(|item| tree.resolve(item).ok());
    let items = items.filter_map(|item| match tree.node(item).kind {
        Kind::Map => get(tree, item, "source"),
        _ => Some(item),
    });
    let single = items.filter(|item| tree.node(*item).kind == Kind::Scalar);
    single.map(|item| (item, tree.value(item))).collect()
}

/// The items that name a volume, and not a folder. True for one that names none yet, because the part behind the colon is missing.
fn named_volumes<'t>(tree: &'t Tree, list: NodeId) -> Vec<(NodeId, Cow<'t, str>, bool)> {
    let items = tree.children(list).filter_map(|item| tree.resolve(item).ok());
    let names = items.filter_map(|item| {
        if tree.node(item).kind == Kind::Map {
            let kind = get(tree, item, "type")?;
            let source = get(tree, item, "source").filter(|_| tree.value(kind) == "volume")?;
            return Some((source, tree.value(source), false));
        }
        let text = tree.value(item);
        let (source, is_whole) = match text.split_once(':') {
            Some((source, _)) => (source, true),
            None => (&*text, false),
        };
        let is_drive = source.len() == 1;
        let is_place = source.starts_with(['.', '/', '~', '\\']) || is_drive;
        (!is_place && !source.is_empty()).then(|| (item, Cow::Owned(source.to_string()), !is_whole))
    });
    names.collect()
}

/// The volumes of the pod in an object, wherever a container mounts one.
fn volumes<'t>(tree: &'t Tree, object: NodeId, kind: &str) -> Vec<Use<'t>> {
    let Some(pod) = pod_of(tree, object, kind).and_then(|pod| get(tree, pod, "spec")) else {
        return Vec::new();
    };
    let items = |map: NodeId, key: &str| -> Vec<NodeId> {
        let list = get(tree, map, key).filter(|list| tree.node(*list).kind == Kind::List);
        let items = list.into_iter().flat_map(|list| tree.children(list));
        items.filter_map(|item| tree.resolve(item).ok()).collect()
    };
    let own = items(pod, "volumes")
        .into_iter()
        .map(|volume| get(tree, volume, "name"));
    let claims = get(tree, object, "spec").map(|spec| items(spec, "volumeClaimTemplates"));
    let claims = claims.unwrap_or_default().into_iter();
    let claims = claims.map(|claim| get(tree, get(tree, claim, "metadata")?, "name"));
    let all: Vec<Option<NodeId>> = own.chain(claims).collect();
    let is_complete = all.iter().all(|name| name.is_some_and(|name| !is_open(tree, name)));
    let known = Known::new(
        "volume of this pod",
        "volumes",
        all.into_iter()
            .flatten()
            .map(|name| tree.value(name).into_owned())
            .collect(),
    );
    let containers = ["containers", "initContainers", "ephemeralContainers"];
    let containers = containers.into_iter().flat_map(|key| items(pod, key));
    let mounts = containers.flat_map(|container| {
        ["volumeMounts", "volumeDevices"]
            .into_iter()
            .flat_map(move |key| items(container, key))
    });
    let names = mounts.filter_map(|mount| get(tree, mount, "name"));
    let uses = names.map(|node| Use {
        node,
        name: tree.value(node),
        known: Rc::clone(&known),
        own: None,
        is_optional: !is_complete,
    });
    uses.collect()
}

/// The labels that a selector asks for and that the pods do not get.
fn other_labels(tree: &Tree, object: NodeId, kind: &str) -> Vec<Finding<Rule>> {
    let find = || {
        let labels = labels_of(tree, pod_of(tree, object, kind)?);
        let selector = get(tree, get(tree, object, "spec")?, "selector")?;
        let selector = match kind {
            "ReplicationController" => selector,
            "Deployment" | "StatefulSet" | "DaemonSet" | "ReplicaSet" => get(tree, selector, "matchLabels")?,
            _ => return None,
        };
        let is_open = |entry: &Entry| is_open(tree, entry.key) || entry.value.is_none_or(|value| is_open(tree, value));
        // something else adds the labels
        if labels.is_empty() || labels.iter().any(is_open) {
            return None;
        }
        let has = |wanted: &Entry| {
            let value = |entry: &Entry| entry.value.map(|value| tree.value(value).into_owned());
            labels
                .iter()
                .any(|label| label.name == wanted.name && value(label) == value(wanted))
        };
        let wrong = entries(tree, selector)
            .into_iter()
            .filter(|wanted| !is_open(wanted) && !has(wanted));
        let found = wrong.map(|wanted| {
            let message = format!("{} is no label of the template.", path_of(tree, wanted.key));
            let fix = match labels.iter().find(|label| label.name == wanted.name) {
                Some(_) => "It has another value there.".to_string(),
                None => match closest(&wanted.name, labels.iter().map(|label| &*label.name)) {
                    Some(name) => format!("Did you mean {name}?"),
                    None => "Both need the same labels.".to_string(),
                },
            };
            finding_at(tree, Rule::UnknownName, wanted.key, message, fix)
        });
        Some(found.collect())
    };
    find().unwrap_or_default()
}

fn labels_of<'t>(tree: &'t Tree, pod: NodeId) -> Vec<Entry<'t>> {
    let labels = get(tree, pod, "metadata").and_then(|metadata| get(tree, metadata, "labels"));
    labels.map(|labels| entries(tree, labels)).unwrap_or_default()
}

/// The map with the `metadata` and the `spec` of the pods that an object makes.
fn pod_of(tree: &Tree, object: NodeId, kind: &str) -> Option<NodeId> {
    let steps: &[&str] = match kind {
        "Pod" => &[],
        "PodTemplate" => &["template"],
        "CronJob" => &["spec", "jobTemplate", "spec", "template"],
        "Deployment" | "StatefulSet" | "DaemonSet" | "ReplicaSet" | "ReplicationController" | "Job" => {
            &["spec", "template"]
        }
        _ => return None,
    };
    steps.iter().try_fold(object, |map, key| get(tree, map, key))
}

struct Entry<'t> {
    name: Cow<'t, str>,
    key: NodeId,
    /// `None` for an alias that leads nowhere.
    value: Option<NodeId>,
}

/// Also what a merge key brings along. The keys of the map itself come first.
fn entries<'t>(tree: &'t Tree, map: NodeId) -> Vec<Entry<'t>> {
    let (mut found, mut names) = (Vec::new(), HashSet::new());
    let (mut open, mut visited) = (vec![map], HashSet::new());
    while let Some(map) = open.pop() {
        if !visited.insert(map) {
            continue;
        }
        for (key, value) in tree.entries(map) {
            if tree.is_merge_key(key) {
                open.extend(tree.merged_maps(value));
            } else if names.insert(tree.value(key)) {
                found.push(Entry {
                    name: tree.value(key),
                    key,
                    value: tree.resolve(value).ok(),
                });
            }
        }
    }
    found
}

fn get(tree: &Tree, map: NodeId, wanted: &str) -> Option<NodeId> {
    let entries = entries(tree, map).into_iter();
    entries
        .filter(|entry| entry.name == wanted)
        .find_map(|entry| entry.value)
}

/// True if only another program knows the value.
fn is_open(tree: &Tree, node: NodeId) -> bool {
    let own = tree.node(node);
    // a volume such as $PWD/data is a folder
    let is_marked = || tree.raw(own.span).contains("{{") || tree.value(node).contains('$');
    own.kind != Kind::Scalar || own.has_action || tree.has_own_tag(node) || is_marked()
}
