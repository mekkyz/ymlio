//! Choosing a document of a stream.

use crate::entries::Places;
use crate::path::{Path, Step};
use crate::problem::{Problem, Result};
use crate::split::filled_documents;
use crate::tree::{Kind, Tree};

/// What a document says about itself. An action of a template is shown as it is written.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct DocumentTitle {
    /// The value of `kind`, empty without one.
    pub kind: String,
    /// The value of `metadata.name`, empty without one.
    pub name: String,
    /// The line where the document starts.
    pub line: usize,
}

impl Tree<'_> {
    /// The document that is meant: the wanted one, the only one, or the only one that has the path. If it is not clear, the
    /// problem shows all of them.
    ///
    /// ```
    /// let tree = ymlio_core::parse("kind: A\na: 1\n---\nkind: B\nb: 2\n").valid()?;
    /// assert_eq!(tree.choose_document(&"b".parse()?, None)?, 1);
    /// assert_eq!(tree.choose_document(&"kind".parse()?, Some("2"))?, 1);
    /// assert!(tree.choose_document(&"kind".parse()?, None).is_err());
    /// # Ok::<(), ymlio_core::Problem>(())
    /// ```
    pub fn choose_document(&self, path: &Path, wanted: Option<&str>) -> Result<usize> {
        if let Some(wanted) = wanted {
            return self.document_named(wanted);
        }
        self.only_document(self.documents_with(path)?)
    }

    /// The only one of some documents, or a problem that shows all of them.
    pub(crate) fn only_document(&self, found: Vec<usize>) -> Result<usize> {
        match found.as_slice() {
            [number] => Ok(*number),
            _ => {
                let message = format!(
                    "{} documents have this path:\n{}",
                    found.len(),
                    self.list_documents(&found)
                );
                Err(Problem::new(
                    "several-documents",
                    message,
                    "choose one by its number or by its kind and name",
                ))
            }
        }
    }

    /// All documents that have a path, at least one. A text with one document gives that one, also without the path.
    pub fn documents_with(&self, path: &Path) -> Result<Vec<usize>> {
        self.documents_where(|number| self.find(number, path).map(drop))
    }

    /// The documents where something can be found, at least one, or the first problem.
    pub(crate) fn documents_where(&self, find: impl Fn(usize) -> Result<()>) -> Result<Vec<usize>> {
        let filled = filled_documents(&Places::new(self));
        if self.documents().len() <= 1 || filled.len() == 1 {
            return Ok(vec![filled.first().copied().unwrap_or(0)]);
        }
        let candidates = if filled.is_empty() {
            (0..self.documents().len()).collect()
        } else {
            filled
        };
        let mut first_problem = None;
        let mut found = Vec::new();
        for number in &candidates {
            match find(*number) {
                Ok(()) => found.push(*number),
                // it is there, even if only the template decides which one counts
                Err(problem) if problem.code == "double-key" => found.push(*number),
                Err(problem) => first_problem = first_problem.or(Some((*number, problem))),
            }
        }
        match first_problem.filter(|_| found.is_empty()) {
            Some((number, problem)) => {
                let message = format!(
                    "none of the {} documents has this path, document {}: {}",
                    candidates.len(),
                    number + 1,
                    problem.message
                );
                Err(Problem { message, ..problem })
            }
            None => Ok(found),
        }
    }

    /// Finds a document by its number, which counts from 1, or by its kind and name such as `Deployment/web`.
    pub fn document_named(&self, wanted: &str) -> Result<usize> {
        let count = self.documents().len();
        let all: Vec<usize> = (0..count).collect();
        let wrong = |message: String| Err(Problem::new("no-such-document", message, ""));
        if let Ok(number) = wanted.parse::<usize>() {
            return match number.checked_sub(1).filter(|number| *number < count.max(1)) {
                Some(number) => Ok(number),
                None => wrong(format!(
                    "there is no document {number}, the documents are:\n{}",
                    self.list_documents(&all)
                )),
            };
        }
        let Some((kind, name)) = wanted
            .split_once('/')
            .filter(|(kind, name)| !kind.is_empty() && !name.is_empty())
        else {
            return wrong(format!(
                "a document is a number or kind/name such as Deployment/web, not {wanted}"
            ));
        };
        let is_wanted = |number: &usize| {
            let title = self.document_title(*number);
            title.kind.to_lowercase() == kind.to_lowercase() && title.name == name
        };
        let found: Vec<usize> = all.iter().copied().filter(is_wanted).collect();
        match found.as_slice() {
            [number] => Ok(*number),
            [] => wrong(format!(
                "there is no document {wanted}, the documents are:\n{}",
                self.list_documents(&all)
            )),
            _ => {
                let message = format!(
                    "{wanted} is there {} times, choose by number:\n{}",
                    found.len(),
                    self.list_documents(&found)
                );
                Err(Problem::new("several-documents", message, ""))
            }
        }
    }

    /// What a document says about itself.
    pub fn document_title(&self, number: usize) -> DocumentTitle {
        let single = |keys: &[&str]| {
            let path: Path = keys.iter().map(|key| Step::Key((*key).into())).collect();
            let found = self.find(number, &path).and_then(|found| self.resolve(found.value));
            let value = found.ok().filter(|value| self.node(*value).kind == Kind::Scalar);
            let text = value.map(|value| self.value(value).into_owned()).unwrap_or_default();
            if text.contains(['\n', '\r']) {
                String::new()
            } else {
                text
            }
        };
        let places = Places::new(self);
        let root = places.root(number).filter(|root| !places.is_absent(*root));
        let region = places.region(number).span;
        let comment = places
            .comments_between(region.start as usize, region.end as usize)
            .first();
        let start = root
            .map(|root| self.node(root).outer_start)
            .or(comment.map(|comment| comment.span.start));
        DocumentTitle {
            kind: single(&["kind"]),
            name: single(&["metadata", "name"]),
            line: self.place(start.unwrap_or(region.start)).line,
        }
    }

    /// One line for each document, with its number, its kind and name, and where it starts.
    fn list_documents(&self, numbers: &[usize]) -> String {
        const MOST_SHOWN: usize = 20;
        let titles: Vec<_> = numbers
            .iter()
            .take(MOST_SHOWN)
            .map(|number| (number + 1, self.document_title(*number)))
            .collect();
        let name = |title: &DocumentTitle| {
            let name = format!("{}/{}", title.kind, title.name);
            let name = name.trim_matches('/').split_whitespace().collect::<Vec<_>>().join(" ");
            name.chars().take(60).collect::<String>()
        };
        let width = titles
            .iter()
            .map(|(_, title)| name(title).chars().count())
            .max()
            .unwrap_or(0);
        let mut lines: Vec<String> = titles
            .iter()
            .map(|(number, title)| {
                let name = if width > 0 {
                    format!("{:width$}  ", name(title))
                } else {
                    String::new()
                };
                format!("  {number:<3} {name}line {}", title.line)
            })
            .collect();
        if numbers.len() > MOST_SHOWN {
            lines.push(format!("  and {} more", numbers.len() - MOST_SHOWN));
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use crate::{Editor, Path, SetOptions, parse};

    const STREAM: &str = "kind: Deployment\nmetadata:\n  name: web\nspec:\n  replicas: 1\n---\nkind: Deployment\nmetadata:\n  name: worker\nspec:\n  replicas: 2\n---\nkind: Service\nmetadata:\n  name: web\nspec:\n  type: ClusterIP\n";

    #[test]
    fn a_document_is_chosen_by_its_path_number_or_name() {
        let tree = parse(STREAM).valid().unwrap();
        let choose = |path: &str, wanted| tree.choose_document(&path.parse::<Path>().unwrap(), wanted);
        assert_eq!(choose("spec.type", None).unwrap(), 2);
        assert_eq!(choose("spec.replicas", Some("2")).unwrap(), 1);
        assert_eq!(choose("spec.replicas", Some("deployment/web")).unwrap(), 0);
        let problem = choose("spec.replicas", None).unwrap_err();
        assert_eq!(
            problem.message,
            "2 documents have this path:\n  1   Deployment/web     line 1\n  2   Deployment/worker  line 7"
        );
        for (path, wanted, expected) in [
            (
                "spec.replicas",
                Some("4"),
                "there is no document 4, the documents are:\n  1   Deployment/web",
            ),
            ("spec.replicas", Some("0"), "there is no document 0"),
            ("spec.replicas", Some("Pod/web"), "there is no document Pod/web"),
            ("spec.replicas", Some("web"), "a document is a number or kind/name"),
            (
                "nothing",
                None,
                "none of the 3 documents has this path, document 1: there is nothing at nothing",
            ),
        ] {
            assert!(
                choose(path, wanted).unwrap_err().message.starts_with(expected),
                "{path} {wanted:?}"
            );
        }
        assert_eq!(tree.documents_with(&"kind".parse().unwrap()).unwrap(), [0, 1, 2]);
    }

    #[test]
    fn empty_documents_do_not_count() {
        for text in ["---\n---\na: 1\n---\n", "a: 1\n", "", "# only a comment\n"] {
            let tree = parse(text).valid().unwrap();
            let number = tree.choose_document(&"b".parse().unwrap(), None).unwrap();
            assert_eq!(number, usize::from(text.starts_with("---")), "{text:?}");
        }
    }

    #[test]
    fn all_documents_can_be_changed_at_once() {
        let text = "\u{FEFF}# first\na: 1 # one\nb: |+\n  x\n\n---\n# second\na: &x 1\nc: *x\n...\n# between\n%YAML 1.2\n---\na: 3\n--- {a: 4, d: 'e'}\n---\n# only a comment\n---\na: 5";
        for (value, expected) in [
            ("9", ["a: 9 # one", "a: &x 9", "a: 9\n---", "{a: 9,", "a: 9"]),
            (
                "x: 1\ny: 2",
                [
                    "a: # one\n  x: 1\n  y: 2",
                    "a: &x\n  x: 1",
                    "a:\n  x: 1",
                    "{a: {x: 1, y: 2},",
                    "a:\n  x: 1",
                ],
            ),
        ] {
            let tree = parse(text).valid().unwrap();
            let path: Path = "a".parse().unwrap();
            let numbers = tree.documents_with(&path).unwrap();
            assert_eq!(numbers, [0, 1, 2, 3, 5]);
            let mut editor = Editor::new(&tree).unwrap();
            for number in numbers {
                editor.set(number, &path, value, SetOptions::default()).unwrap();
            }
            let changed = editor.finish().unwrap().text;
            for expected in expected {
                assert!(changed.contains(expected), "{expected:?} is missing in {changed}");
            }
            assert!(
                changed.contains("b: |+\n  x\n\n---\n# second\n")
                    && changed.contains("...\n# between\n%YAML 1.2\n---\n")
            );
        }
    }

    #[test]
    fn templates_show_their_actions_as_names() {
        let tree = parse("kind: {{ .x }}\nmetadata:\n  name: \"{{ .y }}-z\"\n{{- if a }}{{ end }}\n")
            .valid()
            .unwrap();
        let title = tree.document_title(0);
        assert_eq!(
            (title.kind.as_str(), title.name.as_str(), title.line),
            ("{{ .x }}", "{{ .y }}-z", 1)
        );
    }
}
