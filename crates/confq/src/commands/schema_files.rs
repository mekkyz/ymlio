//! Reads the files of a schema.

use crate::command_line::{Call, shell_word};
use crate::failure::{Failure, Result};
use crate::fence;
use crate::input::{STANDARD_INPUT, Source, joined, shown_name};
use crate::search::find_most_yaml;
use confq_core::program::PROGRAM;
use confq_core::schema::{Draft, Schema, defines_kinds};
use confq_core::{Path as Keys, Span, Step, Tree, parse};
use std::path::Path;

/// For a schema that does not say which draft it uses.
const DRAFT: Draft = Draft::Seven;

/// Why a schema that a file names cannot be used.
pub(crate) enum Unread {
    Missing,
    Refused(&'static str),
    Broken(Failure),
}

impl Unread {
    /// The end of a sentence about it. The file can come from a stranger, so nothing of the failure is in it.
    pub(super) fn reason(&self) -> &'static str {
        match self {
            Unread::Missing => "is not there",
            Unread::Refused(reason) => reason,
            Unread::Broken(_) => "cannot be read",
        }
    }
}

/// Reads a file that another one names.
pub(crate) type Reader<'r> = dyn Fn(&str) -> Result<Source, Unread> + 'r;

pub(super) fn from_disk(call: &Call) -> impl Fn(&str) -> Result<Source, Unread> {
    move |place| {
        if !fence::is_open(Path::new(place)) {
            return Err(Unread::Refused("is outside of the folder"));
        }
        if !Path::new(place).is_file() {
            return Err(Unread::Missing);
        }
        Source::read(call, place).map_err(Unread::Broken)
    }
}

/// A file of the schema with the address that a `$ref` can have.
pub(super) struct SchemaFile {
    source: Source,
    address: String,
}

impl SchemaFile {
    pub(super) fn tree(&self) -> Result<Tree<'_>> {
        self.source.tree()
    }
}

/// The schema, and the files next to it that it needs.
pub(super) fn read_schema(call: &Call, place: &str) -> Result<Vec<SchemaFile>> {
    let file = without_scheme(place);
    let place = file.as_deref().unwrap_or(place);
    if place.contains("://") {
        let failure = Failure::new(format!("{place} is an address, and {PROGRAM} never goes online"));
        let words = shell_word(place);
        return Err(failure.tip(format!("curl -fLO {words} downloads it")));
    }
    with_neighbours(&from_disk(call), place, Source::read(call, place)?)
}

/// A schema that was read already, and the files that it needs.
pub(super) fn with_neighbours(read: &Reader, place: &str, first: Source) -> Result<Vec<SchemaFile>> {
    let address = if place == STANDARD_INPUT {
        String::new()
    } else {
        address_of(place)
    };
    let first = SchemaFile {
        source: first,
        address: address.clone(),
    };
    let own = id_of(&first.tree()?);
    let mut files = vec![first];
    loop {
        let trees: Vec<Tree> = files.iter().map(SchemaFile::tree).collect::<Result<_>>()?;
        let named: Vec<_> = files
            .iter()
            .zip(&trees)
            .map(|(file, tree)| (file.address.as_str(), tree))
            .collect();
        let schema = Schema::new(&named, DRAFT).map_err(|problem| Failure::from(problem).in_file(shown_name(place)))?;
        let missing = schema.missing_files();
        drop(trees);
        let mut new = Vec::new();
        for wanted in missing {
            let place = place_of(&wanted, &address, own.as_deref());
            let Some(place) = place else { continue };
            match read(&place) {
                Ok(source) => new.push(SchemaFile {
                    source,
                    address: wanted,
                }),
                Err(Unread::Broken(failure)) => return Err(failure),
                // a note says that this part is not checked
                Err(_) => {}
            }
        }
        if new.is_empty() {
            return Ok(files);
        }
        files.append(&mut new);
    }
}

/// Signs that end the name of a file in an address, and `%`, which starts an escape.
const ESCAPES: [(&str, &str); 3] = [("%", "%25"), ("#", "%23"), ("?", "%3F")];

fn address_of(place: &str) -> String {
    let place = place.replace('\\', "/");
    ESCAPES
        .iter()
        .fold(place, |place, (sign, escape)| place.replace(sign, escape))
}

/// The schema of files that belong together.
pub(super) fn schema_of<'t>(place: &str, files: &'t [SchemaFile], trees: &'t [Tree<'t>]) -> Result<Schema<'t>> {
    let files = files.iter().zip(trees);
    let files: Vec<_> = files.map(|(file, tree)| (file.address.as_str(), tree)).collect();
    Schema::new(&files, DRAFT).map_err(|problem| Failure::from(problem).in_file(shown_name(place)))
}

/// All files of a folder that define kinds of Kubernetes with CustomResourceDefinitions.
pub(super) fn read_definitions(call: &Call, folder: &str) -> Result<Vec<SchemaFile>> {
    let (mut files, mut failures) = (Vec::new(), Vec::new());
    let found = find_most_yaml(call, folder, &[], false, &mut failures);
    Failure::all(failures)?;
    for found in found {
        let source = Source::read(call, &found.place)?;
        // others can be templates that only become YAML when they run
        if source.text.contains("CustomResourceDefinition") && defines_kinds(&parse(&source.text)) {
            files.push(SchemaFile {
                source,
                address: String::new(),
            });
        }
    }
    if files.is_empty() {
        let failure = Failure::new(format!("there is no CustomResourceDefinition in {folder}"));
        return Err(failure.tip("a JSON Schema has to be named as a file"));
    }
    Ok(files)
}

/// The schema that a comment at the top of a file names, for editors with the YAML language server or from JetBrains, and where the
/// comment is.
pub(crate) fn named_in(tree: &Tree) -> Option<(Span, String)> {
    let start = tree.documents().first()?.root.map(|root| tree.node(root).span.start)?;
    let comments = tree.comments().take_while(|comment| comment.span.start < start);
    let mut names = comments.filter_map(|comment| {
        let text = tree.raw(comment.span).trim_start_matches('#').trim_start();
        let name = match text.strip_prefix("yaml-language-server:") {
            Some(rest) => rest.split_once("$schema=")?.1,
            None => text.strip_prefix("$schema:")?.trim_start(),
        };
        let name = name.split_whitespace().next().filter(|name| !name.is_empty())?;
        Some((comment.span, name.to_string()))
    });
    names.next()
}

/// The path behind `file:///home/a/schema.json`. `None` for a path, and for an address on another computer.
pub(super) fn without_scheme(address: &str) -> Option<String> {
    crate::server::place_of(address, cfg!(windows)).filter(|place| !place.starts_with("//"))
}

/// The address that the schema gives itself.
fn id_of(tree: &Tree) -> Option<String> {
    let get = |key: &str| tree.get(0, &Keys::from_iter([Step::Key(key.into())])).ok();
    let id = ["$id", "id"].into_iter().find_map(get)?;
    Some(id.text.trim().trim_matches(['"', '\'']).to_string())
}

/// Where the file with this address would be. A schema with an address of its own has its neighbours next to it.
fn place_of(wanted: &str, schema: &str, own: Option<&str>) -> Option<String> {
    let place_at = |address: String| {
        let escapes = ESCAPES.iter().rev();
        escapes.fold(address, |place, (sign, escape)| place.replace(escape, sign))
    };
    if !wanted.contains("://") {
        return Some(place_at(wanted.to_string()));
    }
    let (own_folder, _) = own?.rsplit_once('/')?;
    let name = wanted.strip_prefix(own_folder)?.strip_prefix('/')?;
    let is_below = !name.split('/').any(|part| part == "..");
    let folder = schema.rsplit_once('/').map_or("", |(folder, _)| folder);
    is_below.then(|| {
        place_at(if folder.is_empty() {
            name.to_string()
        } else {
            joined(folder, name)
        })
    })
}
