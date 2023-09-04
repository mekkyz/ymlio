//! The same step in many documents, without reading the whole text again for each of them.

use super::{Done, Editor, SetOptions, read_again, set};
use crate::delete;
use crate::entries::Places;
use crate::expected::{Checked, Expected, Item};
use crate::lines::slice;
use crate::path::Path;
use crate::problem::Problem;
use crate::tree::Tree;
use std::collections::BTreeMap;

/// A problem comes with the number of its document.
type Result<T> = std::result::Result<T, (usize, Problem)>;

impl Editor<'_> {
    /// Like [`Editor::set`] in several documents, in all of them or in none.
    pub fn set_in_documents(
        &mut self,
        places: &[(usize, Path)],
        value: &str,
        options: SetOptions,
    ) -> Result<&mut Self> {
        self.step_in_documents(places, |text, document, path| set(text, document, path, value, options))
    }

    /// Like [`Editor::delete`] in several documents, in all of them or in none.
    pub fn delete_in_documents(&mut self, places: &[(usize, Path)]) -> Result<&mut Self> {
        self.step_in_documents(places, delete::delete)
    }

    fn step_in_documents(
        &mut self,
        targets: &[(usize, Path)],
        change: impl Fn(&Places, usize, &Path) -> crate::Result<Done>,
    ) -> Result<&mut Self> {
        if targets.len() > 1
            && !self.is_template
            && let Some(done) = self.together(targets, &change)?
        {
            self.take(done);
            return Ok(self);
        }
        let before = self.clone();
        for (document, path) in targets {
            if let Err(problem) = self.step(|places| change(places, *document, path)) {
                *self = before;
                return Err((*document, problem));
            }
        }
        Ok(self)
    }

    /// Proves each document alone and the whole text at the end. `None` if that is not possible.
    fn together(
        &self,
        targets: &[(usize, Path)],
        change: impl Fn(&Places, usize, &Path) -> crate::Result<Done>,
    ) -> Result<Option<Done>> {
        let tree = read_again(&self.text, self.is_template);
        let mut places = Places::new(&tree);
        let mut new_texts = BTreeMap::new();
        let (mut changes, mut notes) = (Vec::new(), Vec::new());
        for (document, path) in targets {
            places.only = Some(*document);
            let Ok(done) = change(&places, *document, path) else {
                places.only = None;
                let whole = change(&places, *document, path);
                return whole.map(|_| None).map_err(|problem| (*document, problem));
            };
            if new_texts.insert(*document, done.text).is_some() {
                return Ok(None);
            }
            changes.extend(done.changes);
            notes.extend(done.notes);
        }
        places.only = None;
        let mut text = String::with_capacity(self.text.len());
        let mut at = 0;
        for (document, new) in &new_texts {
            let span = places.region(*document).span;
            text.push_str(slice(&self.text, at, span.start as usize));
            text.push_str(new);
            at = span.end as usize;
        }
        text.push_str(slice(&self.text, at, self.text.len()));
        let checked = prove_all(&places, &new_texts, &text);
        Ok(checked.map(|checked| Done {
            text,
            checked,
            changes,
            notes,
        }))
    }
}

/// The new text has the new documents and all others as they were.
fn prove_all(places: &Places, new_texts: &BTreeMap<usize, String>, text: &str) -> Option<Checked> {
    let new_trees: BTreeMap<usize, Tree> = new_texts
        .iter()
        .map(|(document, text)| (*document, read_again(text, false)))
        .collect();
    let mut expected = Expected::like(places);
    if expected.documents.len() != places.tree.documents().len() {
        return None;
    }
    expected.comments.clear();
    for (document, item) in expected.documents.iter_mut().enumerate() {
        if let Some(tree) = new_trees.get(&document) {
            *item = Item::whole(tree);
            expected.comments.extend(tree.comment_texts());
        } else {
            expected.comments.extend(places.comments_in(document));
        }
    }
    expected.check(&read_again(text, false)).ok()
}

#[cfg(test)]
mod tests {
    use crate::{Editor, Path, SetOptions, parse};

    const OPTIONS: SetOptions = SetOptions {
        read_as: crate::ReadAs::LikeBefore,
        creates_path: true,
    };

    fn targets(path: &str, documents: impl IntoIterator<Item = usize>) -> Vec<(usize, Path)> {
        let path: Path = path.parse().unwrap();
        documents.into_iter().map(|document| (document, path.clone())).collect()
    }

    #[test]
    fn many_documents_get_the_same_text_as_one_after_the_other() {
        let text = "\u{FEFF}# first\na: 1 # one\nb: |+\n  x\n\n---\n# second\na: &x 1\nc: *x\n...\n# between\n%YAML 1.2\n---\na: 3\n--- {a: 4, d: 'e'}\n---\n# only a comment\n---\na: 5 # last";
        let tree = parse(text).valid().unwrap();
        let documents = [0, 1, 2, 3, 5];
        for (path, value) in [
            ("a", "9"),
            ("a", "[1, 2]"),
            ("a", "x: |+\n  1\n\ny: 2"),
            ("new", "|+\n  1\n\n"),
            ("new.b", "{x: 1}"),
        ] {
            let (mut one, mut other) = (Editor::new(&tree).unwrap(), Editor::new(&tree).unwrap());
            let targets = targets(path, documents);
            assert!(
                one.together(&targets, |text, document, path| super::set(
                    text, document, path, value, OPTIONS
                ))
                .unwrap()
                .is_some()
            );
            one.set_in_documents(&targets, value, OPTIONS).unwrap();
            for (document, path) in &targets {
                other.set(*document, path, value, OPTIONS).unwrap();
            }
            assert_eq!(one.text(), other.text(), "{path} {value}");
            assert_eq!(one.finish().unwrap().changes, other.finish().unwrap().changes);
        }
        let (mut one, mut other) = (Editor::new(&tree).unwrap(), Editor::new(&tree).unwrap());
        let targets = targets("a", [5, 3, 2, 0]);
        one.delete_in_documents(&targets).unwrap();
        for (document, path) in &targets {
            other.delete(*document, path).unwrap();
        }
        assert_eq!(one.text(), other.text());
    }

    #[test]
    fn a_problem_names_its_document_and_changes_nothing() {
        let text = "a: 1\n---\na: &x 1\nb: *x\n---\na: 1\n";
        let tree = parse(text).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        let (document, problem) = editor.delete_in_documents(&targets("a", 0..3)).unwrap_err();
        assert_eq!((document, problem.code, editor.text()), (1, "lost-anchor", text));
        assert_eq!(problem.place.unwrap().line, 4);
        let twice = [targets("a", [0]), targets("b", [0])].concat();
        editor.set_in_documents(&twice, "2", OPTIONS).unwrap();
        assert!(editor.text().starts_with("a: 2\nb: 2\n---\n"));
    }

    #[test]
    fn many_documents_are_changed_quickly() {
        let start = std::time::Instant::now();
        let text = "---\nkind: A\nmetadata: {name: x}\n# c\nv: 1\n".repeat(3_000);
        let tree = parse(&text).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        editor.set_in_documents(&targets("v", 0..3_000), "2", OPTIONS).unwrap();
        editor.delete_in_documents(&targets("kind", 0..3_000)).unwrap();
        assert_eq!(
            editor.finish().unwrap().text,
            "---\nmetadata: {name: x}\n# c\nv: 2\n".repeat(3_000)
        );
        assert!(start.elapsed().as_secs() < 20);
    }
}
