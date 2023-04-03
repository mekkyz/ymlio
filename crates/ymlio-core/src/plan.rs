//! What a split would write.

use crate::path::Path;
use crate::problem::{Note, Problem, Result};
use crate::proof::Proof;
use crate::text::{Place, excerpt};
use std::collections::{BTreeMap, HashMap};

/// A part that is YAML on its own.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Part {
    /// The source document, counted from 0.
    pub document: usize,
    /// The path in the source, empty for a whole document.
    pub path: Path,
    /// The start in the source.
    pub place: Place,
    /// The text with its comments, moved to the first column.
    pub text: String,
    /// Remarks for the user.
    pub notes: Vec<Note>,
    /// The proof that data and comments are the same as in the source.
    pub proof: Proof,
}

/// How the source refers to a file that is not YAML.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    /// The text is below `__RAW`.
    Raw,
    /// `__IMPORT` names the file with the text.
    Import,
}

/// A file that would be written.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PlannedFile {
    /// The name in the target folder, always with `/`.
    pub name: String,
    /// The content.
    pub part: Part,
    /// `None` for YAML.
    pub mark: Option<Mark>,
}

/// A map or a list whose entries become files.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Origin {
    pub(crate) document: usize,
    pub(crate) path: Path,
    pub(crate) keys: Vec<String>,
    pub(crate) is_list: bool,
    pub(crate) has_routes: bool,
}

/// What putting the files back needs to know about a plan.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Origins {
    pub(crate) is_by_document: bool,
    pub(crate) pattern: Option<String>,
    /// The collection behind each folder. The empty name is the target folder itself.
    pub(crate) folders: BTreeMap<String, Origin>,
    /// Files that are not YAML are parts too.
    pub(crate) has_texts: bool,
}

/// All files of a split. Nothing has been written yet.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Plan {
    files: Vec<PlannedFile>,
    folders: Vec<String>,
    notes: Vec<Note>,
    /// All names in lower case, to find clashes.
    names: HashMap<String, String>,
    origins: Origins,
}

impl Plan {
    /// The files in source order.
    pub fn files(&self) -> &[PlannedFile] {
        &self.files
    }

    /// Folders without any file.
    pub fn folders(&self) -> &[String] {
        &self.folders
    }

    /// The notes of all files, then those about comments that belong to no file.
    pub fn notes(&self) -> impl Iterator<Item = &Note> {
        self.files.iter().flat_map(|file| &file.part.notes).chain(&self.notes)
    }

    pub(crate) fn origins(&self) -> &Origins {
        &self.origins
    }

    pub(crate) fn set_origins(&mut self, origins: Origins) {
        self.origins = origins;
    }

    pub(crate) fn add_note(&mut self, note: Note) {
        self.notes.push(note);
    }

    /// Adds a YAML file. Refuses a name that some systems take for an existing one.
    pub fn add_file(&mut self, name: impl Into<String>, part: Part) -> Result<()> {
        self.add_part(name.into(), part, None)
    }

    pub(crate) fn add_part(&mut self, name: String, part: Part, mark: Option<Mark>) -> Result<()> {
        self.add_name(&name).map_err(|problem| problem.at(part.place))?;
        self.files.push(PlannedFile { name, part, mark });
        Ok(())
    }

    /// Adds an empty folder.
    pub fn add_folder(&mut self, name: impl Into<String>) -> Result<()> {
        let name = name.into();
        self.add_name(&name)?;
        self.folders.push(name);
        Ok(())
    }

    fn add_name(&mut self, name: &str) -> Result<()> {
        let Some(other) = self.names.insert(name.to_lowercase(), name.to_string()) else {
            return Ok(());
        };
        let message = if other == name {
            format!("two parts would become the same file {}", excerpt(name))
        } else {
            let (name, other) = (excerpt(name), excerpt(&other));
            format!("{name} and {other} are the same file on Windows and macOS")
        };
        Err(Problem::new(
            "same-file",
            message,
            "rename one of the keys, or choose another pattern for the names",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(text: &str) -> Part {
        let place = Place {
            offset: 0,
            line: 4,
            column: 1,
        };
        let notes = vec![Note::new(text)];
        Part {
            document: 0,
            path: Path::default(),
            place,
            text: text.into(),
            notes,
            proof: Proof::same(&crate::parse("a"), &crate::parse("a")).unwrap(),
        }
    }

    #[test]
    fn a_plan_has_every_file_only_once() {
        let mut plan = Plan::default();
        plan.add_file("web.yml", part("a")).unwrap();
        plan.add_file("sub/web.yml", part("b")).unwrap();
        plan.add_folder("Größe").unwrap();
        let problem = plan.add_file("web.yml", part("c")).unwrap_err();
        assert_eq!(
            problem.to_string(),
            "line 4, column 1: two parts would become the same file \"web.yml\""
        );
        assert!(
            plan.add_file("WEB.yml", part("c"))
                .unwrap_err()
                .message
                .contains("on Windows and macOS")
        );
        assert_eq!(plan.add_folder("größe").unwrap_err().code, "same-file");
        assert_eq!(
            plan.files().iter().map(|file| file.name.as_str()).collect::<Vec<_>>(),
            ["web.yml", "sub/web.yml"]
        );
        assert_eq!(plan.folders(), ["Größe"]);
        assert_eq!(
            plan.notes().map(|note| note.message.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
    }
}
