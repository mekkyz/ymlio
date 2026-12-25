//! A note for each new key that the program behind a file does not know, so that a typing mistake is seen at once.

use super::built_in::BuiltIn;
use super::judges::{File, Judges, Remarks, schema_for_values};
use super::kustomize::Patches;
use super::patched::{as_path, places_after, words_of};
use super::repairs::places_of;
use super::schema_files::{Reader, Unread, from_disk, named_in};
use super::set;
use crate::command_line::empty_call;
use crate::input::shown_name;
use crate::language::{is_markdown_name, parse_named};
use crate::output::{plural, say_note};
use crate::places::document_names;
use confq_core::lint::{Cure, Finding, without_exceptions};
use confq_core::schema::{Rule, WRONG_NAME};
use confq_core::{Action, Change, Path, Step, Tree, json};
use std::collections::{HashMap, HashSet};

/// The name of the note for programs.
const CODE: &str = "unknown-key";

const MOST_SHOWN: usize = 5;

/// A new key that `validate` finds too.
pub(crate) struct UnknownKey {
    file: String,
    /// `None` if the file has only one document.
    document: Option<String>,
    path: String,
    pub(crate) line: usize,
    meant: Option<String>,
    pub(crate) message: String,
}

/// Looks at files that a call has changed. A schema is read once, and only if there is a new key.
#[derive(Default)]
pub(crate) struct NewKeys {
    judges: HashMap<Option<BuiltIn>, Option<Judges<'static>>>,
    patches: Patches,
}

impl NewKeys {
    /// The unknown ones in one file with this place. Without `read`, a file that names its own schema is left out.
    pub(crate) fn look(
        &mut self,
        read: Option<&Reader>,
        name: &str,
        (before, after): (&str, &str),
        changes: &[Change],
    ) -> Vec<UnknownKey> {
        self.unknown(read, name, (before, after), changes).unwrap_or_default()
    }

    /// `None` wherever `validate` is silent too.
    fn unknown(
        &mut self,
        read: Option<&Reader>,
        name: &str,
        (before, after): (&str, &str),
        changes: &[Change],
    ) -> Option<Vec<UnknownKey>> {
        if !changes.iter().any(can_bring_key) || is_markdown_name(name) {
            return None;
        }
        let tree = parse_named(name, after);
        let is_other = tree.is_toml() || tree.is_hcl() || tree.is_settings();
        if is_other || !tree.problems().is_empty() {
            return None;
        }
        let named = named_in(&tree).map(|(_, named)| named);
        let known = named.as_deref().and_then(BuiltIn::of_address);
        let has_own = known.is_none() && (named.is_some() || schema_for_values(name).is_some());
        let built_in = known.or_else(|| built_in_for(name, &tree));
        if built_in.is_none() && !has_own || has_own && read.is_none() {
            return None;
        }
        let judges = self.judges.entry(built_in).or_insert_with(|| judges_for(built_in));
        let shown = shown_name(name);
        let file = File { place: name, shown };
        let mut remarks = Remarks::default();
        let found = judges.as_ref()?.compare(
            read.unwrap_or(&|_| Err(Unread::Missing)),
            file,
            &tree,
            &mut self.patches,
            &mut remarks,
        )?;
        let (mut found, wrong_comments) = without_exceptions(&tree, found);
        found.retain(|finding| finding.rule == Rule::UnknownKey);
        if found.is_empty() || !wrong_comments.is_empty() {
            return None;
        }
        let before = parse_named(name, before);
        let mut written: HashMap<usize, Written> = HashMap::new();
        let names = document_names(&tree);
        let mut unknown = Vec::new();
        for (finding, place) in found.iter().zip(places_of(&tree, &found)) {
            let Some((document, path)) = place else { continue };
            let written = written
                .entry(document)
                .or_insert_with(|| Written::of(document, changes));
            if !written.has(&before, document, &words_of(&path)) {
                continue;
            }
            let who = match (remarks.own_schema(), built_in) {
                (Some(own), _) => shown_name(own).to_string(),
                (None, Some(schema)) if schema != BuiltIn::Kubernetes => schema.program().to_string(),
                _ => kind_around(&tree, document, &path).unwrap_or_else(|| BuiltIn::Kubernetes.program().into()),
            };
            unknown.push(UnknownKey {
                file: shown.to_string(),
                document: names.get(document).filter(|_| names.len() > 1).cloned(),
                path: path.to_string(),
                line: finding.place.line,
                meant: match &finding.cure {
                    Some(Cure::Name(meant)) => Some(meant.name.clone()),
                    _ => None,
                },
                message: message(&who, &path, finding),
            });
        }
        Some(unknown)
    }
}

/// For one change in the view.
pub(crate) fn first_message(name: &str, texts: (&str, &str), changes: &[Change]) -> Option<String> {
    let call = empty_call(&set::ENTRY);
    let unknown = NewKeys::default().look(Some(&from_disk(&call)), name, texts, changes);
    unknown.into_iter().next().map(|first| first.message)
}

/// Says the first ones, after everything else.
pub(super) fn say(unknown: &[UnknownKey]) {
    for one in unknown.iter().take(MOST_SHOWN) {
        say_note(format!("{}: line {}: {}", one.file, one.line, one.message));
    }
    if unknown.len() > MOST_SHOWN {
        let more = plural(unknown.len() - MOST_SHOWN, "more new key");
        say_note(format!("{more} like this"));
    }
}

impl UnknownKey {
    /// One object for `--format json`.
    pub(super) fn as_json(&self) -> String {
        let text = |text: &Option<String>| text.as_deref().map_or("null".into(), json::string);
        format!(
            "{{\"code\": \"{CODE}\", \"file\": {}, \"document\": {}, \"path\": {}, \"line\": {}, \"meant\": {}, \
             \"message\": {}}}",
            json::string(&self.file),
            text(&self.document),
            json::string(&self.path),
            self.line,
            text(&self.meant),
            json::string(&self.message)
        )
    }
}

fn message(who: &str, path: &Path, finding: &Finding<Rule>) -> String {
    if finding.fix == WRONG_NAME {
        return format!("{who} does not allow the name {path}");
    }
    let meant = match &finding.cure {
        Some(Cure::Name(meant)) => format!(", did you mean {}", meant.name),
        Some(Cure::Around(path)) => format!(", did you mean {path}"),
        _ => String::new(),
    };
    format!("{who} does not know {path}{meant}")
}

/// False for most calls, such as one that changes an image. They need no schema.
fn can_bring_key(change: &Change) -> bool {
    // the list around a first item can be new too
    let is_later_item = || matches!(change.path.steps().last(), Some(Step::Index(1..)));
    match &change.action {
        Action::Add(value) => !is_later_item() || can_have_keys(value),
        Action::Replace(value) => can_have_keys(value),
        Action::Rename(_) | Action::Move(_) => true,
        Action::Delete | Action::Sort => false,
    }
}

/// True also for some texts, such as `"a: b"`.
fn can_have_keys(value: &str) -> bool {
    let has_colon = || [": ", ":\n", ":\r", ":\t"].iter().any(|colon| value.contains(colon));
    value.contains('{') || value.starts_with('?') || value.trim_end().ends_with(':') || has_colon()
}

/// The schema inside of confq for a file that names none, or whose own one cannot be read.
fn built_in_for(name: &str, tree: &Tree) -> Option<BuiltIn> {
    let is_object = || {
        let roots = tree.documents().iter().filter_map(|document| document.root);
        let mut keys = roots.flat_map(|root| tree.entries(root));
        keys.any(|(key, _)| matches!(&*tree.value(key), "apiVersion" | "kind"))
    };
    BuiltIn::of(name, tree).or_else(|| is_object().then_some(BuiltIn::Kubernetes))
}

/// Without a schema inside of confq, only the one that the file names counts.
fn judges_for(built_in: Option<BuiltIn>) -> Option<Judges<'static>> {
    let trees = built_in.map(BuiltIn::tree).unwrap_or_default();
    Judges::built_in(trees, &[]).ok()
}

/// The kind of the object that has this key, such as one in a `List`.
fn kind_around(tree: &Tree, document: usize, path: &Path) -> Option<String> {
    let steps = path.steps();
    let mut start = 0;
    loop {
        let object: Path = steps.get(..start)?.iter().cloned().collect();
        let kind = object.join(Step::Key("kind".into()));
        let kind = tree.value(tree.find(document, &kind).ok()?.value).into_owned();
        let is_in_list = kind == "List" && steps.len() > start + 2;
        if !is_in_list {
            return Some(kind);
        }
        start += 2;
    }
}

/// What the changes of one document have written, with the paths of the new file.
#[derive(Default)]
struct Written {
    added: HashSet<Vec<String>>,
    replaced: HashSet<Vec<String>>,
    /// Entries with a new name or a new place. What is in them is old.
    moved: HashSet<Vec<String>>,
    /// The maps and lists around all of these can be new too.
    around: HashSet<Vec<String>>,
    /// Where a patch has taken a value away. It can be in the file again, at another place.
    removed: Vec<Vec<String>>,
}

impl Written {
    fn of(document: usize, changes: &[Change]) -> Written {
        let changes: Vec<&Change> = changes.iter().filter(|change| change.document == document).collect();
        let mut written = Written::default();
        let mut names = HashMap::new();
        for (change, place) in changes.iter().zip(places_after(&changes)) {
            match &change.action {
                Action::Add(_) => written.added.extend(place),
                Action::Replace(_) => written.replaced.extend(place),
                Action::Move(to) => {
                    written.moved.insert(words_of(to));
                }
                Action::Rename(name) => {
                    names.insert(words_of(&change.path), name);
                }
                Action::Delete => written.removed.push(words_of(&change.path)),
                Action::Sort => {}
            }
        }
        // a renamed key can be inside of another one
        let renamed = |path: &Vec<String>| {
            let steps = path.iter().enumerate();
            let steps = steps.map(
                |(index, step)| match path.get(..=index).and_then(|start| names.get(start)) {
                    Some(name) => (*name).clone(),
                    None => step.clone(),
                },
            );
            steps.collect()
        };
        written.moved.extend(names.keys().map(renamed));
        let places = written.added.iter().chain(&written.replaced).chain(&written.moved);
        written.around = places.flat_map(|place| starts(place).map(<[String]>::to_vec)).collect();
        written
    }

    /// True if the key with this path has come with these changes.
    fn has(&self, before: &Tree, document: usize, path: &[String]) -> bool {
        let was_there = |path: Vec<String>| before.find(document, &as_path(path)).is_ok();
        if self.moved.contains(path) || self.added.contains(path) {
            return true;
        }
        let is_moved_by_patch = |rest: &[String]| {
            let mut removed = self.removed.iter();
            removed.any(|removed| was_there([removed, rest].concat()))
        };
        let is_added = |start: &[String]| {
            let rest = path.get(start.len()..).unwrap_or_default();
            self.added.contains(start) && !is_moved_by_patch(rest)
        };
        if starts(path).any(is_added) {
            return true;
        }
        let is_replaced = self.around.contains(path) || starts(path).any(|start| self.replaced.contains(start));
        is_replaced && !was_there(path.to_vec())
    }
}

/// The paths around a path, from the whole document on.
fn starts(path: &[String]) -> impl Iterator<Item = &[String]> {
    (0..path.len()).filter_map(|length| path.get(..length))
}
