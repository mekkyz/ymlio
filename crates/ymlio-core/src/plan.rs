//! Parts of a text, and the files that they become.

use crate::path::Path;
use crate::problem::{Note, Problem, Result};
use crate::text::{Place, excerpt};

/// A piece of a text that stands as a text of its own.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Part {
    /// The number of the document where it comes from, the first one is 0.
    pub document: usize,
    /// Where it comes from, empty for a whole document.
    pub path: Path,
    /// Where it starts in the whole text.
    pub place: Place,
    /// Its text with its comments, moved to the first column.
    pub text: String,
    /// What is worth knowing about it.
    pub notes: Vec<Note>,
}

/// One file that would be written.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PlannedFile {
    /// The name below the target folder, always with `/` between folders.
    pub name: String,
    /// What it holds.
    pub part: Part,
}

/// Everything that would be written. Nothing is written yet, so it can be shown, refused or done as a whole.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Plan {
    files: Vec<PlannedFile>,
    folders: Vec<String>,
}

impl Plan {
    /// All files in their order.
    pub fn files(&self) -> &[PlannedFile] {
        &self.files
    }

    /// Folders without a file in them.
    pub fn folders(&self) -> &[String] {
        &self.folders
    }

    /// The notes of all files.
    pub fn notes(&self) -> impl Iterator<Item = &Note> {
        self.files.iter().flat_map(|file| &file.part.notes)
    }

    /// Adds a file. Two names that some systems take for the same file are refused.
    pub fn add_file(&mut self, name: impl Into<String>, part: Part) -> Result<()> {
        let name = name.into();
        self.check_is_new(&name).map_err(|problem| problem.at(part.place))?;
        self.files.push(PlannedFile { name, part });
        Ok(())
    }

    /// Adds a folder that stays empty.
    pub fn add_folder(&mut self, name: impl Into<String>) -> Result<()> {
        let name = name.into();
        self.check_is_new(&name)?;
        self.folders.push(name);
        Ok(())
    }

    fn check_is_new(&self, name: &str) -> Result<()> {
        let small = name.to_lowercase();
        let mut names = self.files.iter().map(|file| &file.name).chain(&self.folders);
        let Some(other) = names.find(|other| other.to_lowercase() == small) else {
            return Ok(());
        };
        let message = if other == name {
            format!("two parts would become the same file {}", excerpt(name))
        } else {
            let (name, other) = (excerpt(name), excerpt(other));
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
