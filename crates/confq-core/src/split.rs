//! Plans a split: the files, their names and their contents.

use crate::anchors::Unreadable;
use crate::cut::{Cut, Cutter};
use crate::entries::{Entry, Places};
use crate::expected::Checked;
use crate::layout::shown_comment;
use crate::names::{PartFormat, Subject, clean, folder_of};
use crate::parser::parse;
use crate::path::{Path, Step};
use crate::plan::{Mark, Origin, Origins, Part, Plan};
use crate::problem::{Note, Problem, Result};
use crate::program::PROGRAM;
use crate::proof::Proof;
use crate::second_opinion;
use crate::second_opinion::SecondOpinion;
use crate::template;
use crate::text::{MOST_SHOWN, Place, excerpt, listed};
use crate::tree::{Comment, Kind, NodeId, Tree};
use crate::write::parse_plain;
use std::collections::{BTreeSet, HashMap};

/// What becomes a file.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SplitBy {
    /// Documents if there are several, otherwise keys.
    #[default]
    Auto,
    /// One file per key of a map or item of a list.
    Key,
    /// One file per document.
    Document,
}

/// Reads the file that an `__IMPORT` mark names.
pub type Import<'i> = &'i dyn Fn(&str) -> std::result::Result<String, String>;

/// How to split a text.
#[derive(Clone, Copy, Default)]
pub struct SplitOptions<'o> {
    /// What the files hold.
    pub format: PartFormat,
    /// What becomes a file.
    pub by: SplitBy,
    /// The map or list to split, `None` for the whole document.
    pub at: Option<&'o Path>,
    /// A pattern for file names, such as `{namespace}/{kind}-{name}.yml`.
    pub name_pattern: Option<&'o str>,
    /// Only files with these names or keys. Empty means all.
    pub only: &'o [String],
    /// Reads files for `__IMPORT`.
    pub import: Option<Import<'o>>,
}

impl std::fmt::Debug for SplitOptions<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SplitOptions")
            .field("format", &self.format)
            .field("by", &self.by)
            .field("at", &self.at)
            .field("name_pattern", &self.name_pattern)
            .field("only", &self.only)
            .finish_non_exhaustive()
    }
}

impl Tree<'_> {
    /// Plans a split without writing any file.
    pub fn plan_split(&self, options: &SplitOptions) -> Result<Plan> {
        Ok(plan(&Places::new(self), options)?.plan)
    }
}

pub(crate) struct Planned<'t> {
    pub(crate) plan: Plan,
    /// One per file, `None` for a part that is not YAML.
    pub(crate) cuts: Vec<Option<Cut<'t>>>,
}

pub(crate) fn plan<'t>(places: &Places<'t>, options: &SplitOptions) -> Result<Planned<'t>> {
    template::check_whole(places)?;
    places.tree.check()?;
    if options.format == PartFormat::Json {
        check_json(places, options)?;
    }
    let filled = filled_documents(places);
    let at = options.at.filter(|at| !at.is_empty());
    let is_by_document =
        options.by == SplitBy::Document || options.by == SplitBy::Auto && at.is_none() && filled.len() > 1;
    let original = second_opinion::ask(places.tree)?;
    let mut planner = Planner {
        places,
        options,
        cutter: Cutter::new(places),
        planned: Planned {
            plan: Plan::default(),
            cuts: Vec::new(),
        },
        original,
        unreadable: Unreadable::of(&[places.tree]),
        origins: Origins {
            format: options.format,
            is_by_document,
            pattern: options.name_pattern.map(str::to_string),
            ..Origins::default()
        },
        empty_folders: BTreeSet::new(),
        names: Vec::new(),
        lines: HashMap::new(),
    };
    if is_by_document {
        if at.is_some() {
            let message = "a split by document cannot start at a path";
            return Err(Problem::new("wrong-options", message, "use only one of them"));
        }
        planner.add_documents(&filled)?;
    } else {
        match filled.as_slice() {
            [] => return Err(nothing_to_split("the text is empty")),
            [number] => planner.add_children(*number, &at.cloned().unwrap_or_default(), "")?,
            _ => {
                let message = "the text has several documents";
                return Err(Problem::new("several-documents", message, "split it by document first"));
            }
        }
    }
    planner.finish()
}

fn check_json(places: &Places, options: &SplitOptions) -> Result<()> {
    if !places.tree.is_json() {
        let message = "this text was not read as JSON, so its parts cannot be JSON files";
        return Err(Problem::new("not-json", message, "split it into YAML files"));
    }
    if options.by == SplitBy::Document {
        let message = "a JSON file is only one document, so it cannot be split by document";
        return Err(Problem::new("wrong-options", message, "split it by key"));
    }
    Ok(())
}

impl<'text> Tree<'text> {
    /// The same text for parts that are YAML files, which cannot hold comments with `//`. `None` if this tree can be used.
    pub fn for_yaml_parts(&self) -> Result<Option<Tree<'text>>> {
        if !self.is_json() {
            return Ok(None);
        }
        self.check_single_value()?;
        if self.comments().next().is_some() {
            let message = "this is JSON with comments, and its parts would be YAML files that cannot hold them";
            return Err(Problem::new("json-comments", message, ""));
        }
        Ok(Some(parse(self.text())))
    }

    /// JSON with a value on each line cannot be taken apart.
    pub fn check_single_value(&self) -> Result<()> {
        if self.is_json_lines() && self.documents().len() > 1 {
            let message = "this file has a JSON value on each line, and only a single value can be taken apart";
            let hint = format!("write one of them to its own file with {PROGRAM} get FILE '' --document 1");
            return Err(Problem::new("several-documents", message, hint));
        }
        Ok(())
    }
}

fn nothing_to_split(reason: &str) -> Problem {
    Problem::new("nothing-to-split", format!("there is nothing to split, {reason}"), "")
}

/// A text with only comments counts as one document, although the tree has none.
pub(crate) fn filled_documents(places: &Places) -> Vec<usize> {
    let count = places.tree.documents().len();
    let is_filled = |number: &usize| {
        let region = places.region(*number).span;
        let has_value = places.root(*number).is_some_and(|root| !places.is_absent(root));
        has_value
            || !places
                .comments_between(region.start as usize, region.end as usize)
                .is_empty()
    };
    if count == 0 && !places.comments.is_empty() {
        return vec![0];
    }
    (0..count).filter(is_filled).collect()
}

struct Planner<'p, 't> {
    places: &'p Places<'t>,
    options: &'p SplitOptions<'p>,
    cutter: Cutter<'p, 't>,
    planned: Planned<'t>,
    /// What the second parser says about the whole text.
    original: SecondOpinion,
    unreadable: Unreadable<'t>,
    origins: Origins,
    empty_folders: BTreeSet<String>,
    /// What `only` can name besides the file names.
    names: Vec<String>,
    /// The line of each name, in lower case.
    lines: HashMap<String, (usize, String)>,
}

impl<'t> Planner<'_, 't> {
    fn add_documents(&mut self, filled: &[usize]) -> Result<()> {
        if filled.is_empty() {
            return Err(nothing_to_split("the text is empty"));
        }
        for (index, number) in filled.iter().enumerate() {
            let cut = self.cutter.document(*number)?;
            let value = self.places.root(*number);
            let subject = Subject {
                places: self.places,
                value,
                key: None,
                number: index + 1,
            };
            let pattern = match self.options.name_pattern {
                Some(pattern) => pattern,
                None if subject.is_kubernetes_object() => "{kind}-{name}.yml",
                None => "document-{index}.yml",
            };
            let name = subject
                .file_name(pattern)
                .map_err(|problem| problem.during(format!("document {}", number + 1)))?;
            let place = self.place_of(value, *number);
            self.add(
                *number,
                Path::default(),
                place,
                &name,
                &name,
                Content::Cut(Box::new(cut)),
            )?;
        }
        Ok(())
    }

    fn place_of(&self, value: Option<NodeId>, document: usize) -> Place {
        let region = self.places.region(document);
        let start = match value.filter(|value| !self.places.is_absent(*value)) {
            Some(value) => self.places.start(value),
            None => region.span.start as usize,
        };
        self.places.tree.place(u32::try_from(start).unwrap_or(u32::MAX))
    }

    fn add_children(&mut self, document: usize, at: &Path, folder: &str) -> Result<()> {
        let tree = self.places.tree;
        if tree.documents().is_empty() {
            return Err(nothing_to_take_apart(tree.place(0), "an empty value"));
        }
        let found = tree.find(document, at)?;
        let collection = tree.resolve(found.value)?;
        if !tree.node(collection).is_collection() {
            let place = tree.place_of(collection);
            return Err(nothing_to_take_apart(place, tree.describe(collection)));
        }
        let format = self.options.format;
        let is_yaml = format == PartFormat::Yaml;
        if !is_yaml {
            self.note_outside(collection, at);
        }
        let entries = self.places.entries(collection);
        self.cutter.check_size(&entries)?;
        let steps = entries
            .iter()
            .map(|entry| step_of(self.places, entry))
            .collect::<Result<Vec<_>>>()?;
        let keys: Vec<String> = steps
            .iter()
            .filter_map(|step| step.as_key().map(str::to_string))
            .collect();
        let origin = Origin {
            document,
            path: at.clone(),
            is_list: tree.node(collection).kind == Kind::List,
            has_routes: self.options.name_pattern.is_none() && format.are_routes(&keys),
            keys,
        };
        let has_routes = origin.has_routes;
        self.origins
            .folders
            .insert(folder.trim_end_matches('/').to_string(), origin);
        for (entry, step) in entries.iter().zip(steps) {
            let path = at.join(step.clone());
            let key = step.as_key();
            let is_folder =
                |key: &&str| is_yaml && key.ends_with('/') && self.options.name_pattern.is_none() && !has_routes;
            if let Some(key) = key.filter(is_folder) {
                self.add_folder(document, &entries, entry, &path, &format!("{folder}{key}"))?;
                continue;
            }
            let mark = if is_yaml {
                read_mark(self.places, entry.value).map_err(|problem| problem.during(&path))?
            } else {
                None
            };
            let subject = Subject {
                places: self.places,
                value: Some(entry.value),
                key,
                number: entry.index + 1,
            };
            let name = match (self.options.name_pattern, key) {
                (Some(pattern), _) => subject.file_name(pattern),
                (None, Some(key)) if has_routes => Ok(format.route_name(key)),
                (None, Some(key)) => {
                    let Some(name) = format.file_name(key, mark.is_some()) else {
                        let message = format!("the key {} gives no usable file name", excerpt(key));
                        let place = tree.place_of(entry.key.unwrap_or(entry.value));
                        return Err(Problem::new("wrong-name", message, format.hint()).at(place));
                    };
                    Ok(name)
                }
                (None, None) if subject.is_kubernetes_object() => {
                    subject.file_name(&format!("{{kind}}-{{name}}{}", format.ending()))
                }
                (None, None) => subject.file_name(&format!("item-{{index}}{}", format.ending())),
            };
            let name = name.map_err(|problem| problem.during(&path))?;
            if !is_yaml && !format.is_name(&name) {
                let message = format!("the file name {} has no ending such as .json", excerpt(&name));
                let hint = "write it at the end of the name pattern, as in {index}.json";
                return Err(Problem::new("wrong-name", message, hint));
            }
            let key = key.unwrap_or(&name);
            let (name, key) = (format!("{folder}{name}"), format!("{folder}{key}"));
            self.add_entry(document, &entries, entry, path, &name, &key, mark)?;
        }
        Ok(())
    }

    /// A key ending in `/` becomes a folder with a file per key below it.
    fn add_folder(
        &mut self,
        document: usize,
        entries: &[Entry],
        entry: &Entry,
        path: &Path,
        folder: &str,
    ) -> Result<()> {
        const DEEPEST: usize = 100;
        let tree = self.places.tree;
        if folder.matches('/').count() > DEEPEST {
            let place = tree.place_of(entry.value);
            let message = format!("the folders are more than {DEEPEST} levels deep");
            return Err(Problem::new("too-deep", message, "use shorter paths in the keys").at(place));
        }
        let target = tree.resolve(entry.value)?;
        let node = tree.node(target);
        let range = self.places.comment_range(entries, entry.index);
        if node.is_collection() && node.first.is_none() && node.kind == Kind::Map || tree.is_tagged(target, "null") {
            let name = clean(folder);
            let origin = Origin {
                document,
                path: path.clone(),
                ..Origin::default()
            };
            self.origins.folders.insert(name.clone(), origin);
            self.empty_folders.insert(name.clone());
            self.names.push(folder.to_string());
            if self.is_wanted(&name, folder) {
                // the target folder itself is there anyway
                if name != "." {
                    let place = tree.place_of(entry.key.unwrap_or(entry.value));
                    check_inside(&name, place, self.options.format)?;
                }
                self.note_comments(range.start as usize, range.end as usize, folder);
            }
            return Ok(());
        }
        if node.kind != Kind::Map {
            let message = format!("{path}: a key with a / at the end is a folder and needs a map with its files");
            return Err(
                Problem::new("wrong-folder", message, "leave the / out if it is not a folder")
                    .at(tree.place_of(target)),
            );
        }
        self.note_comments(range.start as usize, entry.mark.unwrap_or(entry.start), folder);
        self.add_children(document, path, folder)?;
        if !self.places.is_block_collection(entry.value) {
            // such as { x: 1 } # this
            let end = tree.node(entry.value).span.end;
            self.note_comments(end as usize, range.end as usize, folder);
        }
        Ok(())
    }

    #[expect(clippy::too_many_arguments, reason = "all of them describe one entry")]
    fn add_entry(
        &mut self,
        document: usize,
        entries: &[Entry],
        entry: &Entry,
        path: Path,
        name: &str,
        key: &str,
        mark: Option<(Mark, NodeId)>,
    ) -> Result<()> {
        let tree = self.places.tree;
        let place = self.place_of(Some(entry.value), document);
        let place = if self.places.is_absent(entry.value) {
            tree.place(u32::try_from(entry.start).unwrap_or(u32::MAX))
        } else {
            place
        };
        let is_wanted = self.is_wanted(name, key);
        let content = match mark {
            _ if !is_wanted => Content::LeftOut,
            None => {
                let cut = match self.options.format {
                    PartFormat::Yaml => self.cutter.entry(entries, entry.index),
                    PartFormat::Json => self.cutter.json_entry(entries, entry.index),
                };
                Content::Cut(Box::new(cut.map_err(|problem| problem.during(&path))?))
            }
            Some((Mark::Raw, text)) => Content::Text(tree.value(text).into_owned(), Mark::Raw),
            Some((Mark::Import, text)) => {
                let file = tree.value(text).into_owned();
                let Some(import) = self.options.import else {
                    let message = format!("{path}: {IMPORT_MARK} cannot be read here");
                    return Err(Problem::new("import", message, "").at(place));
                };
                let text = import(&file).map_err(|reason| {
                    let message = format!(
                        "{path}: the file {} of {IMPORT_MARK} cannot be read: {reason}",
                        excerpt(&file)
                    );
                    Problem::new("import", message, "").at(place)
                })?;
                Content::Text(text, Mark::Import)
            }
        };
        if mark.is_some() {
            self.origins.has_texts = true;
        }
        if mark.is_some() && is_wanted {
            let range = self.places.comment_range(entries, entry.index);
            self.note_comments(range.start as usize, range.end as usize, name);
        }
        self.add(document, path, place, name, key, content)
    }

    /// Comments around the brackets of a JSON text are about all of its entries.
    fn note_outside(&mut self, collection: NodeId, at: &Path) {
        let inside = self.places.node(collection).span;
        let is_outside = |comment: &&Comment| !inside.contains(comment.span);
        let mut outside = self.places.comments.iter().filter(is_outside);
        let Some(first) = outside.next().filter(|_| at.is_empty() && self.options.only.is_empty()) else {
            return;
        };
        let more = match outside.count() {
            0 => String::new(),
            count => format!(" and {count} more"),
        };
        let text = shown_comment(self.places.comment_text(first));
        let message = format!("no part has the comment {text}{more}, because it is outside of the brackets");
        let place = self.places.tree.place(first.span.start);
        self.planned.plan.add_note(Note::new(message).at(place));
    }

    fn note_comments(&mut self, start: usize, end: usize, name: &str) {
        for comment in self.places.comments_between(start, end) {
            let place = self.places.tree.place(comment.span.start);
            let text = shown_comment(self.places.comment_text(comment));
            self.planned
                .plan
                .add_note(Note::new(format!("{name} has no place for the comment {text}")).at(place));
        }
    }

    fn add(
        &mut self,
        document: usize,
        path: Path,
        place: Place,
        name: &str,
        key: &str,
        content: Content<'t>,
    ) -> Result<()> {
        self.names.push(key.to_string());
        let name = clean(name);
        let (text, mark, notes, checked, cut) = match content {
            Content::LeftOut => return Ok(()),
            Content::Text(text, mark) => (text, Some(mark), Vec::new(), Checked { nodes: 1, comments: 0 }, None),
            Content::Cut(cut) => (cut.text.clone(), None, cut.notes.clone(), cut.checked, Some(*cut)),
        };
        if !self.is_wanted(&name, key) {
            return Ok(());
        }
        self.check_name(&name, place)?;
        let proof = match mark {
            Some(_) => Proof::known(checked, self.original.clone()),
            None => {
                let tree = match self.options.format {
                    PartFormat::Yaml => parse_plain(&text),
                    PartFormat::Json => self.places.tree.read_part(&text),
                };
                Proof::known(checked, self.original.clone()).written(&self.unreadable, &tree)?
            }
        };
        let part = Part {
            document,
            path,
            place,
            text,
            notes,
            proof,
        };
        self.planned.plan.add_part(name, part, mark)?;
        self.planned.cuts.push(cut);
        Ok(())
    }

    /// Refuses names that leave the target folder or clash with another file.
    fn check_name(&mut self, name: &str, place: Place) -> Result<()> {
        let format = self.options.format;
        check_inside(name, place, format)?;
        if name.contains(char::is_control) {
            let message = format!(
                "the file name {} contains a control character such as a line break",
                excerpt(name)
            );
            let hint = format!("change the key or {}", format.hint());
            return Err(Problem::new("wrong-name", message, hint).at(place));
        }
        if let Some((line, _)) = self.lines.get(&name.to_lowercase()) {
            let message = format!("line {line} and line {} give the same file {}", place.line, named(name));
            let hint = match format {
                PartFormat::Yaml => {
                    "change one of the keys or use a name pattern with more parts, such as {namespace}/{kind}-{name}.yml"
                        .to_string()
                }
                PartFormat::Json => format!("change one of the keys or {}", format.hint()),
            };
            return Err(Problem::new("same-file", message, hint).at(place));
        }
        self.lines.insert(name.to_lowercase(), (place.line, name.to_string()));
        Ok(())
    }

    fn is_wanted(&self, name: &str, key: &str) -> bool {
        let only = self.options.only;
        only.is_empty() || only.iter().any(|wanted| matches_name(wanted, name, key))
    }

    fn finish(mut self) -> Result<Planned<'t>> {
        for wanted in self.options.only {
            let is_file = self.planned.plan.files().iter().any(|file| file.name == clean(wanted));
            if !is_file && !self.names.iter().any(|name| matches_name(wanted, name, name)) {
                let message = format!(
                    "there is no part with the name {wanted}, the names are {}",
                    listed(&self.names, MOST_SHOWN)
                );
                return Err(Problem::new("no-such-part", message, ""));
            }
        }
        self.check_folders()?;
        for folder in std::mem::take(&mut self.empty_folders) {
            if self.is_wanted(&folder, &format!("{folder}/")) {
                self.planned.plan.add_folder(folder)?;
            }
        }
        self.planned.plan.set_origins(self.origins);
        Ok(self.planned)
    }

    /// Refuses a file name that is also needed as a folder.
    fn check_folders(&self) -> Result<()> {
        for file in self.planned.plan.files() {
            let small = file.name.to_lowercase();
            let mut folder = folder_of(&small);
            while let Some(name) = folder {
                if let Some((_, other)) = self.lines.get(name) {
                    let message = format!("{} needs a folder with the name of the file {other}", file.name);
                    return Err(Problem::new("same-file", message, "change one of the keys").at(file.part.place));
                }
                folder = folder_of(name);
            }
        }
        Ok(())
    }
}

enum Content<'t> {
    /// Not selected by `only`.
    LeftOut,
    Cut(Box<Cut<'t>>),
    Text(String, Mark),
}

fn check_inside(name: &str, place: Place, format: PartFormat) -> Result<()> {
    if name == "." || name == ".." || name.starts_with('/') || name.starts_with("../") {
        let message = format!("the name {} leads out of the target folder", excerpt(name));
        let hint = match format {
            PartFormat::Yaml => "change the key or use a name pattern such as {key}.yml".to_string(),
            PartFormat::Json => format!("change the key or {}", format.hint()),
        };
        return Err(Problem::new("outside", message, hint).at(place));
    }
    Ok(())
}

fn matches_name(wanted: &str, name: &str, key: &str) -> bool {
    wanted == key || clean(wanted) == clean(name) || clean(wanted) == clean(key)
}

fn nothing_to_take_apart(place: Place, what: &str) -> Problem {
    let message = format!("there is nothing to take apart, this is {what} and not a map or a list");
    Problem::new("nothing-to-split", message, "").at(place)
}

fn step_of(places: &Places, entry: &Entry) -> Result<Step> {
    let Some(key) = entry.key else {
        return Ok(Step::Index(entry.index));
    };
    if places.node(key).kind == Kind::Scalar {
        return Ok(Step::Key(places.tree.value(key).into_owned()));
    }
    let message = format!(
        "this key is {}, only a single value can be the name of a part",
        places.tree.describe(key)
    );
    let place = places.tree.place_of(key);
    Err(Problem::new("wrong-key", message, "split the text at another place").at(place))
}

fn named(text: &str) -> String {
    if text.chars().count() > 80 {
        excerpt(text)
    } else {
        text.to_string()
    }
}

/// The only key of a map that holds the text of a file.
pub const RAW_MARK: &str = "__RAW";
/// The only key of a map that names a file to read.
pub const IMPORT_MARK: &str = "__IMPORT";

fn read_mark(places: &Places, value: NodeId) -> Result<Option<(Mark, NodeId)>> {
    let tree = places.tree;
    let value = tree.resolve(value).unwrap_or(value);
    let find = |wanted: &str| {
        tree.entries(value)
            .find(|(key, _)| tree.value(*key) == wanted && places.node(*key).kind == Kind::Scalar)
    };
    let (name, mark, (key, content)) = match (find(RAW_MARK), find(IMPORT_MARK)) {
        (Some(entry), _) => (RAW_MARK, Mark::Raw, entry),
        (None, Some(entry)) => (IMPORT_MARK, Mark::Import, entry),
        (None, None) => return Ok(None),
    };
    let place = tree.place_of(key);
    if tree.children(value).count() != 2 {
        let message = format!("{name} has to be the only key here");
        return Err(Problem::new("wrong-mark", message, "remove the other keys").at(place));
    }
    let content = tree.resolve(content)?;
    if tree.node(content).kind != Kind::Scalar {
        let message = format!("{name} needs a text, not {}", tree.describe(content));
        return Err(Problem::new("wrong-mark", message, "write the text below |").at(place));
    }
    Ok(Some((mark, content)))
}

/// Looks for a mark among all keys of the value.
pub(crate) fn mark_of(tree: &Tree, value: NodeId) -> Option<&'static str> {
    let has = |wanted: &str| tree.entries(value).any(|(key, _)| tree.value(key) == wanted);
    [RAW_MARK, IMPORT_MARK].into_iter().find(|mark| has(mark))
}

pub(crate) fn path_of_text(path: &Path, mark: Mark) -> Path {
    path.join(Step::Key(if mark == Mark::Raw { RAW_MARK } else { IMPORT_MARK }.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn plan(text: &str, options: &SplitOptions) -> Result<Plan> {
        parse(text).valid()?.plan_split(options)
    }

    fn names(plan: &Plan) -> String {
        plan.files()
            .iter()
            .map(|file| file.name.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn object(kind: &str, name: &str, more: &str) -> String {
        format!("apiVersion: v1\nkind: {kind}\nmetadata: {{name: {name}{more}}}\n")
    }

    #[test]
    fn files_get_their_names() {
        let options = SplitOptions::default();
        let path = |text: &str| Some(text.parse::<Path>().unwrap());
        let two = object("Service", "web", "") + "---\n" + &object("Deployment", "web", "") + "---\na: 1\n";
        let spaces = object("Service", "web", ", namespace: one")
            + "---\n"
            + &object("ClusterRole", "'system:x'", "")
            + "---\n"
            + &object("Service", "web", ", namespace: two");
        let list = format!(
            "kind: List\nitems:\n  - {}\n",
            object("Pod", "a", "").trim_end().replace('\n', "\n    ")
        );
        for (name, text, at, options, expected) in [
            (
                "keys",
                "a.yml: 1\nconfig: 2\n.env: 3\n./x/y: 4\nv1.10: 5\n8080: 6\na/b.json: 7\n",
                None,
                options,
                "a.yml config.yml .env.yml x/y v1.10.yml 8080.yml a/b.json.yml",
            ),
            (
                "keys with a dot",
                "example.com: 1\napi.v1beta: 2\nb.YAML: 3\nnote.txt: {__RAW: x}\n./data.json: 4\n",
                None,
                options,
                "example.com.yml api.v1beta.yml b.YAML note.txt data.json",
            ),
            (
                "routes",
                "/: 1\n/pets: 2\n/pets/{id}: 3\n/pets/: 4\n",
                None,
                options,
                "index.yml pets.yml pets/{id}.yml pets/index.yml",
            ),
            (
                "routes below a path",
                "paths:\n  /v1/a.b: 1\n",
                path("paths"),
                options,
                "v1/a.b.yml",
            ),
            (
                "folders",
                "config/:\n  a.yml: 1\n  b: 2\n  deep/:\n    c: 3\nd: 4\n",
                None,
                options,
                "config/a.yml config/b.yml config/deep/c.yml d.yml",
            ),
            (
                "documents",
                "a: 1\n---\nb: 2\n",
                None,
                options,
                "document-1.yml document-2.yml",
            ),
            (
                "empty documents do not count",
                "---\n---\na: 1\nb: 2\n---\n",
                None,
                options,
                "a.yml b.yml",
            ),
            (
                "one document",
                "a: 1\n",
                None,
                SplitOptions {
                    by: SplitBy::Document,
                    ..options
                },
                "document-1.yml",
            ),
            (
                "kubernetes",
                &two,
                None,
                options,
                "service-web.yml deployment-web.yml document-3.yml",
            ),
            (
                "pattern",
                &spaces,
                None,
                SplitOptions {
                    name_pattern: Some("{namespace}/{kind}-{name}.yml"),
                    ..options
                },
                "one/service-web.yml clusterrole-system-x.yml two/service-web.yml",
            ),
            (
                "below a path",
                "x: 1\nservices:\n  web: 1\n  db: 2\n",
                path("services"),
                options,
                "web.yml db.yml",
            ),
            (
                "list",
                "a:\n  - x\n  - y\n",
                path("a"),
                options,
                "item-1.yml item-2.yml",
            ),
            (
                "list with a pattern",
                "- name: a/b\n- name: ../c\n",
                None,
                SplitOptions {
                    name_pattern: Some("{index}-{name}.yaml"),
                    ..options
                },
                "1-a-b.yaml 2-..-c.yaml",
            ),
            (
                "other fields",
                "web:\n  build: {tag: v1}\n",
                None,
                SplitOptions {
                    name_pattern: Some("{key}-{build.tag}.yml"),
                    ..options
                },
                "web-v1.yml",
            ),
            ("kubernetes list", &list, path("items"), options, "pod-a.yml"),
            (
                "only",
                "a.yml: 1\nb: 2\nc: 3\n",
                None,
                SplitOptions {
                    only: &["b".into(), "c.yml".into()],
                    ..options
                },
                "b.yml c.yml",
            ),
            (
                "only with the key",
                "./a.yml: 1\nb: 2\n",
                None,
                SplitOptions {
                    only: &["a.yml".into()],
                    ..options
                },
                "a.yml",
            ),
        ] {
            let options = SplitOptions {
                at: at.as_ref(),
                ..options
            };
            let found = plan(text, &options).map_or_else(|problem| problem.to_string(), |plan| names(&plan));
            assert_eq!(found, expected, "{name}");
        }
    }

    #[test]
    fn marks_give_texts() {
        let import = |name: &str| {
            if name == "m1.md" {
                Ok("imported".to_string())
            } else {
                Err("gone".to_string())
            }
        };
        let options = SplitOptions {
            import: Some(&import),
            ..SplitOptions::default()
        };
        let text = "./.env:\n  __RAW: |\n    A=1\n    B=2\n./raw: {__RAW: 'x'}\n./md:\n  # lost: 1\n  __IMPORT: m1.md\na.yml:\n  b: 1\n";
        let found = plan(text, &options).unwrap();
        let files: Vec<_> = found
            .files()
            .iter()
            .map(|file| (file.name.as_str(), file.part.text.as_str(), file.mark))
            .collect();
        assert_eq!(
            files,
            [
                (".env", "A=1\nB=2\n", Some(Mark::Raw)),
                ("raw", "x", Some(Mark::Raw)),
                ("md", "imported", Some(Mark::Import)),
                ("a.yml", "b: 1\n", None),
            ]
        );
        let notes: Vec<_> = found.notes().map(|note| note.message.as_str()).collect();
        assert_eq!(notes, ["md has no place for the comment \"# lost: ...\""]);
        let only = SplitOptions {
            only: &["b".into()],
            ..SplitOptions::default()
        };
        assert_eq!(names(&plan("a:\n  __IMPORT: x\nb: 1\n", &only).unwrap()), "b.yml");
    }

    #[test]
    fn comments_without_a_place_are_named() {
        let text = "# above\nconfig/: # beside\n  # for a\n  a: 1\n# empty\nlogs/:\n# raw\nb.txt: {__RAW: x}\n";
        let found = plan(text, &SplitOptions::default()).unwrap();
        assert_eq!(found.files()[0].part.text, "# beside\n# for a\n1\n");
        let notes: Vec<_> = found.notes().map(ToString::to_string).collect();
        assert_eq!(
            notes,
            [
                "line 1, column 1: config/ has no place for the comment \"# above\"",
                "line 5, column 1: logs/ has no place for the comment \"# empty\"",
                "line 7, column 1: b.txt has no place for the comment \"# raw\"",
            ]
        );
        let text = "a/: {x: 1, b/: {y: 2} # in\n  } # behind\n  # below\nc/: &c\n  z: 3\n  # last\nd/: *c # alias\n";
        let found = plan(text, &SplitOptions::default()).unwrap();
        let notes: Vec<_> = found.notes().map(|note| note.message.as_str()).collect();
        assert_eq!(
            notes,
            [
                "a/b/ has no place for the comment \"# in\"",
                "a/ has no place for the comment \"# behind\"",
                "a/ has no place for the comment \"# below\"",
                "d/ has no place for the comment \"# alias\"",
            ]
        );
    }

    #[test]
    fn empty_folders_are_planned() {
        let found = plan(
            "logs/:\na: 1\ntemp/: ~\ncache/:\nconf/:\n  empty/: {}\n",
            &SplitOptions::default(),
        )
        .unwrap();
        assert_eq!(
            (names(&found).as_str(), found.folders()),
            ("a.yml", &["cache", "conf/empty", "logs", "temp"].map(String::from)[..])
        );
    }

    #[test]
    fn what_cannot_be_split_is_explained() {
        let at = |text: &str| Some(text.parse::<Path>().unwrap());
        let options = SplitOptions::default();
        let failing = |_: &str| Err("gone".to_string());
        let deep = format!("{}1{}", "{a/: ".repeat(50_000), "}".repeat(50_000));
        for (name, text, path, options, expected) in [
            ("nothing", "# c\n\n", None, options, "nothing to take apart"),
            ("empty", "", None, options, "the text is empty"),
            ("single value", "a\n", None, options, "nothing to take apart"),
            (
                "same name",
                "a: 1\na.yml: 2\n",
                None,
                options,
                "line 1 and line 2 give the same file a.yml",
            ),
            (
                "name with a line break",
                "a: 1\n\"b\\nc\": 2\n",
                None,
                options,
                "the file name \"b\\nc.yml\" contains a control character such as a line break",
            ),
            (
                "same name with upper case",
                "a: 1\nA: 2\n",
                None,
                options,
                "give the same file",
            ),
            (
                "file and folder",
                "./a: 1\na/b: 2\n",
                None,
                options,
                "needs a folder with the name of the file a",
            ),
            (
                "outside",
                "../a.yml: 1\n",
                None,
                options,
                "leads out of the target folder",
            ),
            (
                "folder outside",
                "a: 1\n../logs/: {}\n",
                None,
                options,
                "the name \"../logs\" leads out of the target folder",
            ),
            (
                "hidden way outside",
                "a/../../b: 1\n",
                None,
                options,
                "leads out of the target folder",
            ),
            (
                "absolute",
                "/etc/x.yml: 1\n",
                None,
                options,
                "leads out of the target folder",
            ),
            (
                "absolute between others",
                "/etc/x: 1\na: 2\n",
                None,
                options,
                "leads out of the target folder",
            ),
            (
                "route outside",
                "/../x: 1\n",
                None,
                options,
                "leads out of the target folder",
            ),
            (
                "same route twice",
                "/a/: 1\n/a/index: 2\n",
                None,
                options,
                "give the same file a/index.yml",
            ),
            (
                "unknown name",
                "a: 1\nb: 2\n",
                None,
                SplitOptions {
                    only: &["c".into()],
                    ..options
                },
                "there is no part with the name c, the names are a, b",
            ),
            (
                "folder without a map",
                "a/: 1\n",
                None,
                options,
                "needs a map with its files",
            ),
            (
                "missing field",
                "a: {x: 1}\n",
                None,
                SplitOptions {
                    name_pattern: Some("{name}.yml"),
                    ..options
                },
                "has no value for {name}",
            ),
            (
                "open pattern",
                "a: 1\n",
                None,
                SplitOptions {
                    name_pattern: Some("{key.yml"),
                    ..options
                },
                "has a { without a }",
            ),
            (
                "mark with other keys",
                "a: {__RAW: x, b: 1}\n",
                None,
                options,
                "__RAW has to be the only key",
            ),
            (
                "mark with a map",
                "a: {__RAW: {b: 1}}\n",
                None,
                options,
                "__RAW needs a text, not a map",
            ),
            (
                "import without a reader",
                "a: {__IMPORT: x}\n",
                None,
                options,
                "cannot be read here",
            ),
            (
                "import that fails",
                "a: {__IMPORT: x}\n",
                None,
                SplitOptions {
                    import: Some(&failing),
                    ..options
                },
                "the file \"x\" of __IMPORT cannot be read: gone",
            ),
            (
                "several documents by key",
                "a: 1\n---\nb: 1\n",
                None,
                SplitOptions {
                    by: SplitBy::Key,
                    ..options
                },
                "several documents",
            ),
            (
                "document below a path",
                "a: 1\n",
                at("a"),
                SplitOptions {
                    by: SplitBy::Document,
                    ..options
                },
                "cannot start at a path",
            ),
            ("key that is a list", "[a, b]: 1\n", None, options, "this key is a list"),
            (
                "template",
                "{{ if x }}\na: 1\n{{ end }}\n",
                None,
                options,
                "stays in one piece",
            ),
            (
                "folders without an end",
                &deep,
                None,
                options,
                "more than 100 levels deep",
            ),
            ("missing path", "a: 1\n", at("b"), options, "there is nothing at b"),
        ] {
            let options = SplitOptions {
                at: path.as_ref(),
                ..options
            };
            let problem = plan(text, &options).unwrap_err().to_string();
            assert!(problem.contains(expected), "{name}: {problem}");
        }
    }
}
