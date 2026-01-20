//! What `ymlio validate` says about an open text.

use super::message::Field;
use crate::commands::built_in::BuiltIn;
use crate::commands::judges::{File, Judges, Remarks};
use crate::commands::kustomize::{Patches, plain};
use crate::commands::schema_files::{Unread, named_in};
use crate::commands::wanted::{Texts, kinds};
use crate::files::read_content;
use crate::input::{Source, decode};
use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use ymlio_core::lint::{Finding, without_exceptions};
use ymlio_core::schema::{Rule, Wanted};
use ymlio_core::{Json, NodeId, Note, Tree, parse, parse_as};

/// A schema is read again after each change, and with this size it takes a quarter of a second.
const LARGEST: u64 = 5 << 20;

#[derive(Default)]
pub(super) struct Fit {
    pub findings: Vec<Finding<Rule>>,
    pub notes: Vec<Note>,
}

#[derive(Default)]
pub(super) struct Schemas {
    pub ignored: Vec<Rule>,
    /// The folders that the editor has open, as it names them and as they are without links.
    folders: Vec<PathBuf>,
    /// For questions about one place. A check needs new ones, because they remember what they have seen.
    known: OnceCell<Option<Judges<'static>>>,
}

fn built_in() -> &'static [(BuiltIn, Tree<'static>)] {
    static TREES: OnceLock<[(BuiltIn, Tree<'static>); 4]> = OnceLock::new();
    TREES.get_or_init(|| BuiltIn::ALL.map(|schema| (schema, parse(schema.text()))))
}

impl Schemas {
    /// Reads `initialize`.
    pub(super) fn open_folders(&mut self, message: Field) {
        let get = |name: &str| message.get(name).and_then(Field::text);
        let folders = message.get("params.workspaceFolders").map(Field::items);
        let folders = folders.unwrap_or_default().into_iter();
        let mut folders: Vec<PathBuf> = folders
            .filter_map(|folder| place_of(&folder.get("uri")?.text()?))
            .collect();
        if folders.is_empty() {
            let root = get("params.rootUri").and_then(|uri| place_of(&uri));
            folders.extend(root.or_else(|| get("params.rootPath").map(PathBuf::from)));
        }
        let real: Vec<_> = folders.iter().filter_map(|folder| folder.canonicalize().ok()).collect();
        self.folders = folders.into_iter().map(|folder| plain(&folder)).chain(real).collect();
    }

    pub(super) fn check(&self, uri: &str, text: &str, json: Json) -> Fit {
        let tree = parse_as(text, json);
        if !tree.problems().is_empty() {
            return Fit::default();
        }
        let Ok(judges) = Judges::built_in(built_in(), &[]) else {
            return Fit::default();
        };
        let place = place_of(uri).unwrap_or_default();
        let place = &place.to_string_lossy();
        let file = File {
            place,
            shown: "This file",
        };
        let mut remarks = Remarks::default();
        let mut patches = Patches::default();
        let found = judges.compare(&|place| self.read(place), file, &tree, &mut patches, &mut remarks);
        // lint names the comments that are wrong
        let (mut findings, _) = without_exceptions(&tree, found.unwrap_or_default());
        findings.retain(|finding| !self.ignored.contains(&finding.rule));
        let comment = named_in(&tree).map(|(comment, _)| tree.place(comment.start));
        let about_schemas = remarks.about_schemas().into_iter().map(|note| {
            let note = Note::new(note.as_str());
            comment.map_or(note.clone(), |comment| note.at(comment))
        });
        let about_kinds = remarks.about_kinds(&judges);
        let about_kinds = about_kinds
            .iter()
            .flat_map(|(note, places)| places.iter().map(|place| Note::new(note.as_str()).at(*place)));
        let notes = about_schemas.chain(about_kinds).chain(judges.new_keys(&tree)).collect();
        Fit { findings, notes }
    }

    /// What the schemas inside of ymlio say about a value of a text.
    pub(super) fn wanted(&self, uri: &str, tree: &Tree, value: NodeId) -> Option<(BuiltIn, Wanted)> {
        let place = place_of(uri).unwrap_or_default();
        self.judges()?.wanted(&place.to_string_lossy(), tree, value)
    }

    /// The names of a text that fit at one of its keys or values.
    pub(super) fn names_at(&self, uri: &str, tree: &Tree, node: NodeId) -> Vec<String> {
        let place = place_of(uri).unwrap_or_default();
        let judges = self.judges().into_iter();
        judges
            .flat_map(|judges| judges.names_at(&place.to_string_lossy(), tree, node))
            .collect()
    }

    fn judges(&self) -> Option<&Judges<'static>> {
        let judges = self.known.get_or_init(|| Judges::built_in(built_in(), &[]).ok());
        judges.as_ref()
    }

    /// The kind of a value and what the schema says about its key. `None` if that is nothing.
    pub(super) fn about(&self, uri: &str, tree: &Tree, value: NodeId) -> Option<String> {
        let (schema, wanted) = self.wanted(uri, tree, value)?;
        let key = wanted.key?;
        let kinds = kinds(&key);
        let text = Texts::of(schema).about(&key).shown(&wanted.words);
        let name = Some(kinds)
            .filter(|kinds| !kinds.is_empty())
            .map(|kinds| format!("{}: {kinds}", key.name));
        let parts: Vec<String> = name
            .into_iter()
            .chain(Some(text).filter(|text| !text.is_empty()))
            .collect();
        (!parts.is_empty()).then(|| parts.join("\n"))
    }

    /// A text comes from anywhere, so the schema that it names has to be in a folder that is open.
    fn read(&self, place: &str) -> Result<Source, Unread> {
        const OUTSIDE: Unread = Unread::Refused("is not in a folder that is open here, so it is not read");
        let is_open = |place: &Path| self.folders.iter().any(|folder| place.starts_with(folder));
        if !is_open(&plain(Path::new(place))) {
            return Err(OUTSIDE);
        }
        let real = Path::new(place).canonicalize().map_err(|_| Unread::Missing)?;
        if !is_open(&real) {
            return Err(OUTSIDE);
        }
        let found = std::fs::metadata(&real).ok().filter(|found| found.is_file());
        if found.ok_or(Unread::Missing)?.len() > LARGEST {
            return Err(Unread::Refused("is too large to be read while you type"));
        }
        let content = read_content(&real).map_err(|_| Unread::Refused("cannot be read"))?;
        let text = decode(place, &content).map_err(Unread::Broken)?.to_string();
        Ok(Source {
            name: place.to_string(),
            text,
        })
    }
}

/// The path behind an address such as `file:///home/a%20b/web.yml`. `None` for a text without a file, and for one on another computer.
fn place_of(uri: &str) -> Option<PathBuf> {
    let place = uri.strip_prefix("file://")?;
    let place = place.strip_prefix("localhost").unwrap_or(place).strip_prefix('/')?;
    let mut parts = place.split('%');
    let mut path = parts.next()?.as_bytes().to_vec();
    for part in parts {
        let (code, rest) = part.split_at_checked(2)?;
        path.push(u8::from_str_radix(code, 16).ok()?);
        path.extend_from_slice(rest.as_bytes());
    }
    let path = String::from_utf8(path).ok()?;
    if cfg!(windows) {
        let is_far = path.starts_with(['/', '\\']);
        return (!is_far).then(|| PathBuf::from(path));
    }
    Some(PathBuf::from(format!("/{path}")))
}
