//! Names that a file gives in one place and uses in another one, such as the jobs of a workflow and `needs`.

use super::kinds::Kinds;
use super::report::{Rule, finding_at, name_cure};
use crate::lint::{Cure, Finding, Meant, add_line_hashes};
use crate::suggest::{closest, path_of};
use crate::text::listed;
use crate::tree::{Kind, NodeId, Tree};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// A program that refuses a name that the file does not have. Objects of Kubernetes are compared by [`super::Kinds`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Program {
    /// The workflows of GitHub: `needs`.
    Workflow,
    /// Compose: `depends_on`, `networks`, `volumes`, `secrets`, `configs` and `models`.
    Compose,
    /// GitLab CI/CD: `stage`, `needs`, `dependencies`, `extends` and `on_stop`.
    GitLab,
}

/// The keys of a pipeline of GitLab that are no jobs.
const NO_JOBS: [&str; 12] = [
    "after_script",
    "before_script",
    "cache",
    "default",
    "image",
    "include",
    "services",
    "spec",
    "stages",
    "types",
    "variables",
    "workflow",
];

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

/// What the program refuses in a file, from top to bottom. Nothing in a template, and in a file that names another one, except for
/// GitHub.
/// If the file is perhaps not the `whole` project, a name only counts next to other ones of its kind.
pub fn unknown_names(tree: &Tree, program: Program, whole: bool) -> Vec<Finding<Rule>> {
    if tree.is_template() || names_other_files(tree, program) {
        return Vec::new();
    }
    let mut uses = uses(tree, program);
    let has_others = |used: &Use| used.known.names.iter().any(|name| Some(name) != used.own.as_ref());
    uses.retain(|used| whole || has_others(used));
    let mut found = findings(tree, &uses);
    add_line_hashes(tree, &mut found);
    found
}

/// The names of the file that fit at a key or a value.
pub fn names_at(tree: &Tree, node: NodeId, program: Program) -> Vec<String> {
    names_of(&uses(tree, program), node)
}

impl Kinds<'_> {
    /// The names of the file that fit at a key or a value: volumes, and labels in a selector.
    pub fn names_at(&self, tree: &Tree, node: NodeId) -> Vec<String> {
        let mut objects = objects(tree).into_iter();
        let way: Vec<NodeId> = std::iter::successors(Some(node), |node| tree.parent(*node)).collect();
        let Some((object, kind)) = objects.find(|(object, _)| way.contains(object)) else {
            return Vec::new();
        };
        if self.schema_of(tree, object).is_none() {
            return Vec::new();
        }
        let labels = labels_at(tree, object, &kind, node);
        if labels.is_empty() {
            names_of(&volumes(tree, object, &kind), node)
        } else {
            labels
        }
    }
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

fn names_other_files(tree: &Tree, program: Program) -> bool {
    let includes = |root| entries(tree, root).iter().any(|entry| entry.name == "include");
    match program {
        Program::Workflow => return false,
        Program::GitLab => return tree.roots().any(includes),
        Program::Compose => {}
    }
    let extends = |root: NodeId| {
        let services = get(tree, root, "services").map(|services| entries(tree, services));
        let mut services = services.into_iter().flatten().filter_map(|service| service.value);
        services.any(|service| entries(tree, service).iter().any(|entry| entry.name == "extends"))
    };
    // Compose reads several documents like several files
    tree.documents().len() > 1 || tree.roots().any(|root| includes(root) || extends(root))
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
    let similar = closest(&used.name, compared.iter().map(String::as_str));
    let fix = match similar {
        Some(name) => format!("Did you mean {name}?"),
        None if names.is_empty() => format!("Add it to {place}."),
        None => format!("{place} has {}.", listed(names, MOST_SHOWN)),
    };
    let mut finding = finding_at(tree, Rule::UnknownName, used.node, message, fix);
    let value = tree.value(used.node);
    finding.cure = similar.map(|name| {
        Cure::Name(Meant {
            name: name.into(),
            // behind the name of a volume stands its place
            text: format!("{name}{}", value.strip_prefix(&*used.name).unwrap_or_default()),
        })
    });
    finding
}

fn names_of(uses: &[Use], node: NodeId) -> Vec<String> {
    let Some(used) = uses.iter().find(|used| used.node == node) else {
        return Vec::new();
    };
    let Known { names, place, set, .. } = &*used.known;
    let has_default = *place == "networks" && !set.contains("default");
    let names = names.iter().filter(|name| Some(*name) != used.own.as_ref()).cloned();
    names.chain(has_default.then(|| "default".to_string())).collect()
}

fn uses<'t>(tree: &'t Tree, program: Program) -> Vec<Use<'t>> {
    let roots = tree.documents().iter().filter_map(|document| document.root);
    let mut found = Vec::new();
    for root in roots {
        match program {
            Program::Workflow => add_jobs(tree, root, &mut found),
            Program::Compose => add_services(tree, root, &mut found),
            Program::GitLab => add_pipeline(tree, root, &mut found),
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

fn add_pipeline<'t>(tree: &'t Tree, root: NodeId, found: &mut Vec<Use<'t>>) {
    let is_job = |entry: &Entry| !NO_JOBS.contains(&&*entry.name);
    let jobs: Vec<Entry> = entries(tree, root).into_iter().filter(is_job).collect();
    let is_hidden = |entry: &&Entry| entry.name.starts_with('.');
    let named = |wanted: &dyn Fn(&&Entry) -> bool| {
        let names = jobs.iter().filter(wanted).map(|entry| entry.name.to_string());
        Known::new("job of this file", "The file", names.collect())
    };
    let (every, started) = (named(&|_| true), named(&|entry| !is_hidden(entry)));
    let own = get(tree, root, "stages").map(|stages| texts(tree, stages));
    let is_open_list = own.iter().flatten().any(|(node, _)| is_open(tree, *node));
    let mut stages: Vec<String> = match own {
        Some(own) => own.into_iter().map(|(_, name)| name.into_owned()).collect(),
        None => ["build", "test", "deploy"].map(String::from).to_vec(),
    };
    stages.extend([".pre", ".post"].map(String::from));
    let stages = Known::new("stage of this file", "stages", stages);
    let has_open_name = jobs.iter().any(|entry| is_open(tree, entry.key));
    // a job with parallel can also be needed as `test 1/3` or `test: [a]`
    let is_one_of_several = |name: &str| {
        let mut ends = name.match_indices([':', ' ']);
        ends.any(|(end, _)| name.get(..end).is_some_and(|name| started.has(name)))
    };
    for entry in &jobs {
        let Some(job) = entry.value.filter(|job| tree.node(*job).kind == Kind::Map) else {
            continue;
        };
        let mut add = |node: NodeId, known: &Rc<Known>, is_optional: bool| {
            found.push(Use {
                node,
                name: tree.value(node),
                known: Rc::clone(known),
                own: (known.place != "stages").then(|| entry.name.to_string()),
                is_optional,
            });
        };
        let list = |key: &str| get(tree, job, key).map(|list| flat(tree, list)).unwrap_or_default();
        for node in list("extends") {
            add(node, &every, has_open_name);
        }
        // what it says counts only in the jobs that extend it
        if is_hidden(&entry) {
            continue;
        }
        if let Some(stage) = get(tree, job, "stage") {
            add(stage, &stages, is_open_list);
        }
        let environment = get(tree, job, "environment");
        let stop = environment.and_then(|environment| get(tree, environment, "on_stop"));
        let needed = list("needs").into_iter().filter_map(|need| match tree.node(need).kind {
            Kind::Map => {
                let has = |key| get(tree, need, key).is_some();
                let is_optional = get(tree, need, "optional").is_some_and(|value| tree.value(value) != "false");
                Some((
                    get(tree, need, "job")?,
                    is_optional || has("pipeline") || has("project"),
                ))
            }
            _ => Some((need, false)),
        });
        let others = list("dependencies").into_iter().chain(stop).map(|node| (node, false));
        for (node, is_optional) in others.chain(needed) {
            let can_be_missing = is_optional || has_open_name || is_one_of_several(&tree.value(node));
            add(node, &started, can_be_missing);
        }
    }
}

/// The texts in a list, also in the lists in it.
fn texts<'t>(tree: &'t Tree, list: NodeId) -> Vec<(NodeId, Cow<'t, str>)> {
    let nodes = flat(tree, list).into_iter();
    nodes.map(|node| (node, tree.value(node))).collect()
}

/// What is in a list and in the lists in it, from top to bottom, without what is empty. Another value is its own only item.
fn flat(tree: &Tree, node: NodeId) -> Vec<NodeId> {
    let (mut open, mut visited, mut found) = (vec![node], HashSet::new(), Vec::new());
    while let Some(node) = open.pop() {
        // `!reference [job, key]` is what stands there
        let is_reference = || tree.node(node).kind == Kind::List && tree.has_own_tag(node);
        if !visited.insert(node) || is_reference() {
            continue;
        }
        match tree.node(node).kind {
            Kind::List => open.extend(tree.children(node).filter_map(|item| tree.resolve(item).ok())),
            Kind::Scalar if tree.value(node).is_empty() => {}
            _ => found.push(node),
        }
    }
    found.reverse();
    found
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
            let is_there = labels.iter().any(|label| label.name == wanted.name);
            let names = labels.iter().map(|label| &*label.name);
            let similar = closest(&wanted.name, names).filter(|_| !is_there);
            let fix = match similar {
                _ if is_there => "It has another value there.".to_string(),
                Some(name) => format!("Did you mean {name}?"),
                None => "Both need the same labels.".to_string(),
            };
            let mut finding = finding_at(tree, Rule::UnknownName, wanted.key, message, fix);
            finding.cure = similar.map(name_cure);
            finding
        });
        Some(found.collect())
    };
    find().unwrap_or_default()
}

/// The labels of pods for a selector, or the values of one of them.
fn labels_at(tree: &Tree, object: NodeId, kind: &str, node: NodeId) -> Vec<String> {
    let find = || {
        let map = tree.parent(node)?;
        let (key, _) = tree.entries(map).find(|(key, value)| *key == node || *value == node)?;
        let name_of = |map: NodeId| {
            let mut entries = tree.entries(tree.parent(map)?);
            entries.find(|(_, value)| *value == map).map(|(key, _)| tree.value(key))
        };
        let around = tree.parent(map)?;
        let is_selector = match name_of(map)?.as_ref() {
            "matchLabels" => matches!(name_of(around)?.as_ref(), "selector" | "podSelector" | "labelSelector"),
            "selector" => matches!(kind, "Service" | "ReplicationController"),
            _ => false,
        };
        if !is_selector {
            return None;
        }
        let own = pod_of(tree, object, kind)
            .map(|pod| labels_of(tree, pod))
            .unwrap_or_default();
        let labels = if own.is_empty() {
            let pods = objects(tree)
                .into_iter()
                .filter_map(|(object, kind)| pod_of(tree, object, &kind));
            pods.flat_map(|pod| labels_of(tree, pod)).collect()
        } else {
            own
        };
        let wanted = tree.value(key);
        let words = labels.into_iter().filter_map(|label| match label.value {
            _ if key == node => Some(label.name.into_owned()),
            Some(value) if label.name == wanted && !is_open(tree, value) => Some(tree.value(value).into_owned()),
            _ => None,
        });
        Some(words.collect::<BTreeSet<_>>())
    };
    find().unwrap_or_default().into_iter().collect()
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

/// Each object of the file with its kind, also the ones in a `List`.
fn objects(tree: &Tree) -> Vec<(NodeId, String)> {
    let mut open: Vec<NodeId> = tree.roots().collect();
    let mut found = Vec::new();
    while let Some(object) = open.pop() {
        let Some(kind) = get(tree, object, "kind") else {
            continue;
        };
        if tree.value(kind) == "List" {
            let items = get(tree, object, "items")
                .into_iter()
                .flat_map(|items| tree.children(items));
            open.extend(items);
        } else {
            found.push((object, tree.value(kind).into_owned()));
        }
    }
    found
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
