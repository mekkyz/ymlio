//! What `confq validate` says about an open text.

use super::message::Field;
use crate::commands::built_in::BuiltIn;
use crate::commands::judges::{File, Judges, Remarks};
use crate::commands::kustomize::{Patches, plain};
use crate::commands::schema_files::{Unread, named_in};
use crate::commands::wanted::{Texts, kinds};
use crate::files::read_content;
use crate::input::{Source, decode};
use confq_core::lint::{Finding, without_exceptions};
use confq_core::schema::{Rule, Wanted};
use confq_core::{Json, NodeId, Note, Tree, parse, parse_as};
use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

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
    /// The folders that the editor has open, as it names them.
    open: Vec<PathBuf>,
    /// The same ones without links.
    folders: Vec<PathBuf>,
    /// All these names in small letters.
    names: Vec<PathBuf>,
    /// For questions about one place. A check needs new ones, because they remember what they have seen.
    known: OnceCell<Option<Judges<'static>>>,
}

fn built_in() -> &'static [(BuiltIn, Tree<'static>)] {
    static TREES: OnceLock<[(BuiltIn, Tree<'static>); BuiltIn::ALL.len()]> = OnceLock::new();
    TREES.get_or_init(|| BuiltIn::ALL.map(|schema| (schema, parse(schema.text()))))
}

impl Schemas {
    /// Reads `initialize`.
    pub(super) fn open_folders(&mut self, message: Field) {
        let get = |name: &str| message.get(name).and_then(Field::text);
        self.open = folders_in(message.get("params.workspaceFolders"));
        if self.open.is_empty() {
            let root = get("params.rootUri").and_then(|uri| place_of(&uri, cfg!(windows)));
            let root = root
                .or_else(|| get("params.rootPath"))
                .map(|root| plain(Path::new(&root)));
            self.open.extend(root);
        }
        self.look_at_folders();
    }

    /// Reads `workspace/didChangeWorkspaceFolders`.
    pub(super) fn change_folders(&mut self, message: Field) {
        let gone = folders_in(message.get("params.event.removed"));
        self.open.retain(|folder| !gone.contains(folder));
        self.open.extend(folders_in(message.get("params.event.added")));
        self.look_at_folders();
    }

    fn look_at_folders(&mut self) {
        // every path is in an empty one
        self.open.retain(|folder| folder.is_absolute());
        let real = self.open.iter().filter_map(|folder| folder.canonicalize().ok());
        self.folders = real.collect();
        let names = self.open.iter().chain(&self.folders);
        self.names = names.map(|name| in_small_letters(name)).collect();
    }

    pub(super) fn check(&self, uri: &str, text: &str, json: Json) -> Fit {
        let tree = parse_as(text, json);
        if !tree.problems().is_empty() {
            return Fit::default();
        }
        let Ok(judges) = Judges::built_in(built_in(), &[]) else {
            return Fit::default();
        };
        let place = &place_of(uri, cfg!(windows)).unwrap_or_default();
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

    /// What the schemas inside of confq say about a value of a text.
    pub(super) fn wanted(&self, uri: &str, tree: &Tree, value: NodeId) -> Option<(BuiltIn, Wanted)> {
        let place = place_of(uri, cfg!(windows)).unwrap_or_default();
        self.judges()?.wanted(&place, tree, value)
    }

    /// The names of a text that fit at one of its keys or values.
    pub(super) fn names_at(&self, uri: &str, tree: &Tree, node: NodeId) -> Vec<String> {
        let place = place_of(uri, cfg!(windows)).unwrap_or_default();
        let judges = self.judges().into_iter();
        judges.flat_map(|judges| judges.names_at(&place, tree, node)).collect()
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
        let is_in = |place: &Path, folders: &[PathBuf]| folders.iter().any(|folder| place.starts_with(folder));
        // only the name is looked at, because a path such as //server/share would ask another computer
        if !is_in(&in_small_letters(&plain(Path::new(place))), &self.names) {
            return Err(OUTSIDE);
        }
        let real = Path::new(place).canonicalize().map_err(|_| Unread::Missing)?;
        if !is_in(&real, &self.folders) {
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
            ..Source::default()
        })
    }
}

/// A list of `WorkspaceFolder`s.
fn folders_in(list: Option<Field>) -> Vec<PathBuf> {
    let folders = list.map(Field::items).unwrap_or_default().into_iter();
    let places = folders.filter_map(|folder| place_of(&folder.get("uri")?.text()?, cfg!(windows)));
    places.map(|place| plain(Path::new(&place))).collect()
}

/// The path behind an address such as `file:///home/a%20b/web.yml` or `file:///c%3A/web.yml`. `None` for a text without a file. A
/// file on another computer gets a path such as `//server/share/web.yml`, which only Windows can open.
pub(crate) fn place_of(uri: &str, is_windows: bool) -> Option<String> {
    let place = without_escapes(uri.strip_prefix("file://")?)?;
    let has_drive = |place: &str| matches!(place.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic());
    let (host, path) = place.split_at(place.find(['/', '\\']).unwrap_or(place.len()));
    let behind = path.trim_start_matches(['/', '\\']);
    Some(match host {
        // some programs write only two strokes
        _ if is_windows && has_drive(host) => place,
        "" | "localhost" if is_windows && has_drive(behind) => behind.to_string(),
        "" => path.to_string(),
        "localhost" if !is_windows => path.to_string(),
        _ => format!("//{host}{path}"),
    })
}

/// With the signs behind escapes such as `%20`.
fn without_escapes(text: &str) -> Option<String> {
    let mut parts = text.split('%');
    let mut found = parts.next()?.as_bytes().to_vec();
    for part in parts {
        let (code, rest) = part.split_at_checked(2)?;
        found.push(u8::from_str_radix(code, 16).ok()?);
        found.extend_from_slice(rest.as_bytes());
    }
    String::from_utf8(found).ok()
}

/// Windows and macOS find a folder with other capital letters too.
fn in_small_letters(place: &Path) -> PathBuf {
    PathBuf::from(place.to_string_lossy().to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_without_a_start_opens_no_folder() {
        for path in ["", ".", "x"] {
            let message = format!(r#"{{"params":{{"rootUri":null,"rootPath":"{path}"}}}}"#);
            let tree = super::super::message::parse(&message).unwrap();
            let mut schemas = Schemas::default();
            schemas.open_folders(Field::of(&tree).unwrap());
            assert!(schemas.folders.is_empty() && schemas.names.is_empty(), "{path}");
            let here = std::env::current_dir().unwrap().join("Cargo.toml");
            assert!(schemas.read(here.to_str().unwrap()).is_err(), "{path}");
        }
    }

    #[test]
    fn an_address_leads_to_a_path() {
        for (uri, elsewhere, on_windows) in [
            (
                "file:///c%3A/My%20files/a.yml",
                Some("/c:/My files/a.yml"),
                Some("c:/My files/a.yml"),
            ),
            ("file:///C:/a.yml", Some("/C:/a.yml"), Some("C:/a.yml")),
            ("file://localhost/C:/a.yml", Some("/C:/a.yml"), Some("C:/a.yml")),
            ("file:///C%3A%5Cx%5Ca.yml", Some("/C:\\x\\a.yml"), Some("C:\\x\\a.yml")),
            ("file://C:/a.yml", Some("//C:/a.yml"), Some("C:/a.yml")),
            (
                "file:///home/%C3%A4%23.yml",
                Some("/home/\u{e4}#.yml"),
                Some("/home/\u{e4}#.yml"),
            ),
            (
                "file://server/share/a.yml",
                Some("//server/share/a.yml"),
                Some("//server/share/a.yml"),
            ),
            (
                "file:////server/share/a.yml",
                Some("//server/share/a.yml"),
                Some("//server/share/a.yml"),
            ),
            (
                "file://localhost/c%24/a.yml",
                Some("/c$/a.yml"),
                Some("//localhost/c$/a.yml"),
            ),
            ("untitled:Untitled-1", None, None),
            ("https://x.com/a.yml", None, None),
            ("file:///%", None, None),
            ("file:///%FF", None, None),
        ] {
            assert_eq!(place_of(uri, false).as_deref(), elsewhere, "{uri}");
            assert_eq!(place_of(uri, true).as_deref(), on_windows, "{uri}");
        }
    }
}
