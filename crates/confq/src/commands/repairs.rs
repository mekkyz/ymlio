//! Where a finding is and what repairs it, as data for `--format json`.

use super::json_changes::object_field;
use crate::broken::safe_repair;
use crate::command_line::shell_word;
use crate::input::STANDARD_INPUT;
use crate::places::{document_names, object_name};
use confq_core::lint::{AnyRule, Cure, Finding, MissingKey, Rule};
use confq_core::preview::{Preview, Side};
use confq_core::program::PROGRAM;
use confq_core::reader::{Meaning, read};
use confq_core::{Json, Kind, NodeId, Path, Problem, Step, Tree, json};
use std::collections::HashMap;
use std::rc::Rc;

/// What `command` changes, with the words of `set --format json`.
#[derive(Clone, Default)]
struct Repair {
    changes: Vec<String>,
    command: Option<String>,
}

/// The fields for each finding of a file. `name` is the one for a command.
pub(super) fn details<R: AnyRule>(name: &str, tree: &Tree, findings: &[Finding<R>]) -> Vec<Vec<String>> {
    if findings.is_empty() {
        return Vec::new();
    }
    let names = document_names(tree);
    let objects: Vec<Option<String>> = (0..tree.documents().len())
        .map(|document| object_name(tree, document))
        .collect();
    let mut places = Places::default();
    let nodes = nodes_at(tree, findings);
    let is_readable = tree.problems().is_empty();
    let details = findings.iter().zip(nodes).map(|(finding, node)| {
        // the tree around a mistake is only a guess
        let node = node.filter(|_| finding.rule.name() != Rule::Syntax.name());
        let place = node.and_then(|node| places.place(tree, node));
        let document = place.as_ref().map(|place| place.document);
        let document = document.and_then(|document| names.get(document).filter(|_| names.len() > 1));
        let is_known = name != STANDARD_INPUT && is_readable;
        let repair = place
            .as_ref()
            .filter(|place| is_known && place.is_clear)
            .and_then(|place| {
                let object = objects.get(place.document).and_then(Option::as_deref);
                repair(name, tree, finding, place, (document, object))
            });
        let path = place.map(|place| place.path.to_string());
        fields(
            (document, path.as_deref()),
            finding.cure.as_ref(),
            &repair.unwrap_or_default(),
        )
    });
    details.collect()
}

/// The same for lint, where one repair solves all mistakes of a file that cannot be read.
pub(super) fn details_of_lint(name: &str, tree: &Tree, json: Json, findings: &[Finding]) -> Vec<Vec<String>> {
    let mut details = details(name, tree, findings);
    let best = safe_repair(tree, json).filter(|_| name != STANDARD_INPUT);
    let Some(best) = best else { return details };
    let repair = Repair {
        changes: changed_lines(tree.text(), &best.text),
        command: Some(format!("{PROGRAM} lint {} --repair", shell_word(name))),
    };
    for (finding, details) in findings.iter().zip(&mut details) {
        let is_mistake = |problem: &Problem| problem.place == Some(finding.place);
        if finding.rule == Rule::Syntax || tree.problems().iter().any(is_mistake) {
            *details = fields((None, None), None, &repair);
        }
    }
    details
}

fn fields((document, path): (Option<&String>, Option<&str>), cure: Option<&Cure>, repair: &Repair) -> Vec<String> {
    let meant = match cure {
        Some(Cure::Name(meant)) => Some(meant.name.as_str()),
        _ => None,
    };
    let missing: Vec<String> = match cure {
        Some(Cure::Keys(keys)) => keys.iter().map(|key| json::string(&key.name)).collect(),
        _ => Vec::new(),
    };
    let text = |text: Option<&str>| text.map_or("null".into(), json::string);
    let changes = match repair.changes.as_slice() {
        [] => "[]".into(),
        changes => format!("[\n      {}\n    ]", changes.join(",\n      ")),
    };
    vec![
        format!("\"document\": {}", text(document.map(String::as_str))),
        format!("\"path\": {}", text(path)),
        format!("\"meant\": {}", text(meant)),
        format!("\"missing\": [{}]", missing.join(", ")),
        format!("\"changes\": {changes}"),
        format!("\"command\": {}", text(repair.command.as_deref())),
    ]
}

/// `None` if there is no command for it, or if the command would show a value that the message does not show.
fn repair<R: AnyRule>(
    name: &str,
    tree: &Tree,
    finding: &Finding<R>,
    place: &Place,
    (document, object): (Option<&String>, Option<&str>),
) -> Option<Repair> {
    let found = tree.find(place.document, &place.path).ok()?;
    let line = tree.line_number(&found);
    let command = |words: &[&str]| {
        let mut command: Vec<String> = vec![PROGRAM.to_string()];
        command.extend(words.iter().map(|word| shell_word(word)));
        if let Some(document) = document {
            command.extend(["--document".into(), shell_word(document)]);
        }
        Some(command.join(" "))
    };
    let path = place.path.to_string();
    let object = object.map_or(String::new(), |name| format!(", {}", object_field(name)));
    let changed = |more: String| {
        let path = json::string(&path);
        // set writes a value from below its key beside it
        let new_line = found.key.map_or(line, |key| tree.line(tree.node(key).span.start));
        vec![format!(
            r#"{{"path": {path}, "change": "changed", "old_line": {line}, {more}, "new_line": {new_line}{object}}}"#
        )]
    };
    let removed = || {
        let path = json::string(&path);
        format!(r#"{{"path": {path}, "change": "removed", "old_line": {line}{object}}}"#)
    };
    let added = |path: &Path, more: String| {
        let path = json::string(&path.to_string());
        format!(r#"{{"path": {path}, "change": "added"{more}{object}}}"#)
    };
    match finding.cure.as_ref()? {
        // the rest of it is a value of the file
        Cure::Name(meant) if meant.text != meant.name => None,
        Cure::Name(meant) if place.is_key => {
            let new = meant.name.as_str();
            let (around, _) = place.path.split_last()?;
            if is_like_a_path(new, &path) || place.around.as_ref()?.count.contains_key(new) {
                return None;
            }
            let right = around.join(Step::Key(new.into()));
            Some(Repair {
                changes: vec![removed(), added(&right, format!(r#", "new_line": {line}"#))],
                command: command(&["rename", name, &path, new]),
            })
        }
        Cure::Name(meant) => {
            let new = meant.name.as_str();
            // set would write a text in place of true
            is_text(new).then(|| Repair {
                changes: changed(format!(r#""new": {}"#, json::string(new))),
                command: command(&["set", name, &path, new]),
            })
        }
        Cure::Quotes => {
            let value = tree.raw(tree.node(place.node).span);
            let is_shown = finding.message.contains(value) || finding.fix.contains(value);
            is_shown.then(|| Repair {
                changes: changed(r#""type": "str""#.into()),
                command: command(&["set", name, &path, value, "--text"]),
            })
        }
        Cure::Keys(keys) => {
            // without --text, set would read such a text as a number, and a default is only a guess
            let is_sure = |key: &MissingKey, value: &str| !key.is_default && key.is_text == is_text(value);
            let value = |key: &MissingKey| key.value.clone().filter(|value| is_sure(key, value));
            let new = |key: &MissingKey| Some((place.path.join(Step::Key(key.name.clone())), value(key)?));
            let new = keys.iter().map(new).collect::<Option<Vec<_>>>()?;
            let pairs: Vec<String> = new
                .iter()
                .flat_map(|(path, value)| [path.to_string(), value.clone()])
                .collect();
            let words: Vec<&str> = ["set", name]
                .into_iter()
                .chain(pairs.iter().map(String::as_str))
                .collect();
            let more = |value: &str| format!(r#", "new": {}"#, json::string(value));
            Some(Repair {
                changes: new.iter().map(|(path, value)| added(path, more(value))).collect(),
                command: command(&words),
            })
        }
        // move refuses a map with an action
        Cure::Around(target) if !tree.is_template() && tree.find(place.document, target).is_err() => Some(Repair {
            changes: vec![removed(), added(target, String::new())],
            command: command(&["move", name, &path, &target.to_string()]),
        }),
        Cure::Around(_) | Cure::Inside => None,
    }
}

/// True if a program with YAML 1.2 reads the word as a text.
fn is_text(word: &str) -> bool {
    read(word).yaml12 == Meaning::Text
}

/// True if rename would ask whether the whole path is meant and not only the new name.
fn is_like_a_path(name: &str, path: &str) -> bool {
    let first = |text: &str| text.split(['.', '[']).next().map(str::to_string);
    name.contains(['[', ']', '"']) || name.starts_with('/') || name.contains('.') && first(name) == first(path)
}

/// The document and the path of each finding, `None` for a place that no path can name.
pub(super) fn places_of<R: AnyRule>(tree: &Tree, findings: &[Finding<R>]) -> Vec<Option<(usize, Path)>> {
    let mut places = Places::default();
    let nodes = nodes_at(tree, findings).into_iter();
    nodes
        .map(|node| {
            let place = places.place(tree, node?)?;
            Some((place.document, place.path))
        })
        .collect()
}

/// Each line that goes, comes or changes.
fn changed_lines(old: &str, new: &str) -> Vec<String> {
    let change = |what: &str, old: Option<usize>, new: Option<usize>| {
        let line = |name: &str, line: Option<usize>| line.map(|line| format!(", \"{name}_line\": {line}"));
        let [old, new] = [line("old", old), line("new", new)].map(Option::unwrap_or_default);
        format!("{{\"path\": null, \"change\": \"{what}\"{old}{new}}}")
    };
    let mut changes = Vec::new();
    for hunk in Preview::new(old, new, 0).hunks {
        let lines = |side: Side| hunk.rows.iter().filter(move |row| row.side == side);
        let old: Vec<_> = lines(Side::Old).map(|row| row.old_line).collect();
        let new: Vec<_> = lines(Side::New).map(|row| row.new_line).collect();
        for number in 0..old.len().max(new.len()) {
            let [old, new] = [&old, &new].map(|lines| lines.get(number).copied().flatten());
            let what = match (old, new) {
                (Some(_), Some(_)) => "changed",
                (Some(_), None) => "removed",
                _ => "added",
            };
            changes.push(change(what, old, new));
        }
    }
    changes
}

struct Place {
    document: usize,
    path: Path,
    node: NodeId,
    is_key: bool,
    /// The map around a key.
    around: Option<Rc<Around>>,
    /// False if a key on the way is there twice, so a path does not say which one is meant.
    is_clear: bool,
}

/// What is in a map or a list. Looking for it at each finding would take long in a large file.
#[derive(Default)]
struct Around {
    /// The steps to the values, for a key the one to its value.
    steps: HashMap<NodeId, (Step, bool)>,
    /// How often each key is there.
    count: HashMap<String, usize>,
}

#[derive(Default)]
struct Places {
    known: HashMap<NodeId, Rc<Around>>,
}

impl Places {
    fn around(&mut self, tree: &Tree, parent: NodeId) -> Rc<Around> {
        let read = || {
            let mut around = Around::default();
            if tree.node(parent).kind == Kind::Map {
                for (key, value) in tree.entries(parent) {
                    let Some(name) = tree.key_name(key) else { continue };
                    let step = Step::Key(name.to_string());
                    around.steps.insert(key, (step.clone(), true));
                    around.steps.insert(value, (step, false));
                    *around.count.entry(name.into_owned()).or_default() += 1;
                }
            } else {
                let items = tree.children(parent).enumerate();
                around.steps = items.map(|(index, item)| (item, (Step::Index(index), false))).collect();
            }
            Rc::new(around)
        };
        Rc::clone(self.known.entry(parent).or_insert_with(read))
    }

    /// `None` for what no path can name, such as a map as a key.
    fn place(&mut self, tree: &Tree, node: NodeId) -> Option<Place> {
        let (mut steps, mut is_clear, mut is_key) = (Vec::new(), true, false);
        let (mut here, mut first) = (node, None);
        while let Some(parent) = tree.parent(here) {
            let around = self.around(tree, parent);
            let (step, is_name) = around.steps.get(&here)?.clone();
            if let Step::Key(name) = &step {
                is_clear &= around.count.get(name) == Some(&1);
            }
            is_key |= is_name;
            steps.push(step);
            first = first.or(Some(around));
            here = parent;
        }
        Some(Place {
            document: tree.node(node).document as usize,
            path: steps.into_iter().rev().collect(),
            node,
            is_key,
            around: first,
            is_clear,
        })
    }
}

/// The key or the value at each finding, in one pass through the tree.
fn nodes_at<R: AnyRule>(tree: &Tree, findings: &[Finding<R>]) -> Vec<Option<NodeId>> {
    let mut wanted: Vec<usize> = (0..findings.len()).collect();
    let start = |number: usize| findings.get(number).map_or(0, |finding| finding.place.offset);
    wanted.sort_by_key(|number| start(*number));
    let mut nodes = vec![None; findings.len()];
    let roots = tree.documents().iter().filter_map(|document| document.root);
    for id in roots.flat_map(|root| tree.below(root)) {
        let node = tree.node(id);
        let (from, to) = (node.span.start as usize, node.span.end as usize);
        let first = wanted.partition_point(|number| start(*number) < from);
        let at_node = wanted.iter().skip(first).take_while(|number| {
            let start = start(**number);
            start == from || start < to && !node.is_collection()
        });
        for number in at_node {
            let Some(finding) = findings.get(*number) else { continue };
            // a finding about a map stands where its first key does, but has no length
            let is_about_all = finding.end.offset == finding.place.offset || tree.bare_action(id).is_some();
            if let Some(found) = nodes.get_mut(*number)
                && found.is_none()
                && (is_about_all || !node.is_collection())
            {
                *found = Some(id);
            }
        }
    }
    nodes
}
