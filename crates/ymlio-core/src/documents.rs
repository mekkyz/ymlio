//! Selects a document of a stream.

use crate::address::Address;
use crate::entries::Places;
use crate::path::{Path, Step};
use crate::problem::{Problem, Result};
use crate::split::filled_documents;
use crate::tree::{Kind, Tree};
use std::cmp::Reverse;

/// What identifies a document. A template action is shown as written.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct DocumentTitle {
    /// The value of `kind`, or empty.
    pub kind: String,
    /// The value of `metadata.name`, or empty.
    pub name: String,
    /// The line where the document starts.
    pub line: usize,
}

impl Tree<'_> {
    /// The wanted document, or the only one that has the path. Otherwise the problem lists the candidates.
    pub fn choose_document(&self, path: &Path, wanted: Option<&str>) -> Result<usize> {
        if let Some(wanted) = wanted {
            return self.document_named(wanted);
        }
        let found = self.documents_with(path)?;
        self.only_document(found.into_iter().map(|number| (number, path.clone())).collect())
    }

    /// The only one of some documents. Otherwise the problem lists them with the lines of their values.
    pub fn only_document(&self, found: Vec<(usize, Path)>) -> Result<usize> {
        match found.as_slice() {
            [(number, _)] => Ok(*number),
            _ => {
                let line = |number: usize| {
                    let path = found.iter().find(|(other, path)| *other == number && !path.is_empty());
                    let value = path.and_then(|(_, path)| self.find(number, path).ok())?;
                    Some(match self.line_of(&value) {
                        (line, None) => line.to_string(),
                        (line, Some(column)) => format!("{line}:{column}"),
                    })
                };
                let numbers: Vec<usize> = found.iter().map(|(number, _)| *number).collect();
                let message = format!(
                    "{} documents have this path:\n{}",
                    found.len(),
                    self.list_documents(&numbers, line)
                );
                Err(Problem::new(
                    "several-documents",
                    message,
                    "choose one by its number or by its kind and name",
                ))
            }
        }
    }

    /// All documents that have the path. A single document is returned in any case.
    pub fn documents_with(&self, path: &Path) -> Result<Vec<usize>> {
        self.documents_where(&Address::from(path.clone()), |number| self.find(number, path).map(drop))
    }

    /// Fails with the problem of the document that has the most of the address if no document matches.
    pub(crate) fn documents_where(&self, address: &Address, find: impl Fn(usize) -> Result<()>) -> Result<Vec<usize>> {
        let filled = filled_documents(&Places::new(self));
        if self.documents().len() <= 1 || filled.len() == 1 {
            return Ok(vec![filled.first().copied().unwrap_or(0)]);
        }
        let candidates = if filled.is_empty() {
            (0..self.documents().len()).collect()
        } else {
            filled
        };
        let mut problems = Vec::new();
        let mut found = Vec::new();
        for number in &candidates {
            match find(*number) {
                Ok(()) => found.push(*number),
                // the path exists, even if only the running template decides which value counts
                Err(problem) if !problem.is_missing() => found.push(*number),
                Err(problem) => problems.push((*number, problem)),
            }
        }
        if !found.is_empty() {
            return Ok(found);
        }
        let closest = problems
            .into_iter()
            .min_by_key(|(number, _)| Reverse(self.depth_of(*number, address)));
        match closest {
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

    /// How many keys of the address the document has, from the left.
    fn depth_of(&self, number: usize, address: &Address) -> usize {
        let has = |count: &usize| {
            let start = Address(address.0.iter().take(*count).cloned().collect());
            let path = self.locate(number, &start);
            path.is_ok_and(|path| self.find(number, &path).is_ok())
        };
        (1..=address.0.len()).take_while(has).count()
    }

    /// The first of the documents that have the most of the address.
    pub fn closest_document(&self, address: &Address) -> usize {
        let numbers = 0..self.documents().len();
        numbers
            .min_by_key(|number| Reverse(self.depth_of(*number, address)))
            .unwrap_or_default()
    }

    /// The documents that have everything of the address but its last key.
    pub fn documents_without_last(&self, address: &Address) -> Vec<usize> {
        let before_last = address.0.len().saturating_sub(1);
        let numbers = 0..self.documents().len();
        numbers
            .filter(|number| self.depth_of(*number, address) == before_last)
            .collect()
    }

    /// Finds a document by its number, counted from 1, or by kind and name such as `Deployment/web`.
    pub(crate) fn document_named(&self, wanted: &str) -> Result<usize> {
        let count = self.documents().len();
        let all: Vec<usize> = (0..count).collect();
        let wrong = |message: String| Err(Problem::new("no-such-document", message, ""));
        if let Ok(number) = wanted.parse::<usize>() {
            return match number.checked_sub(1).filter(|number| *number < count.max(1)) {
                Some(number) => Ok(number),
                None if count == 0 => Err(self.nothing_there()),
                None => wrong(format!(
                    "there is no document {number}, the documents are:\n{}",
                    self.list_documents(&all, |_| None)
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
            [] if count == 0 => Err(self.nothing_there()),
            [] => wrong(format!(
                "there is no document {wanted}, the documents are:\n{}",
                self.list_documents(&all, |_| None)
            )),
            _ => {
                let message = format!(
                    "{wanted} appears {} times, choose by number:\n{}",
                    found.len(),
                    self.list_documents(&found, |_| None)
                );
                Err(Problem::new("several-documents", message, ""))
            }
        }
    }

    /// The title of a document.
    pub fn document_title(&self, number: usize) -> DocumentTitle {
        let single = |keys: &[&str]| {
            if self.is_settings() {
                return String::new();
            }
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

    /// With the lines where the documents start, or with other ones.
    fn list_documents(&self, numbers: &[usize], line: impl Fn(usize) -> Option<String>) -> String {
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
                let line = line(number - 1).unwrap_or_else(|| title.line.to_string());
                format!("  {number:<3} {name}line {line}")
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
            "2 documents have this path:\n  1   Deployment/web     line 5\n  2   Deployment/worker  line 11"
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
    fn the_titles_of_many_documents_are_found_quickly() {
        let start = std::time::Instant::now();
        let text = "---\n# c\n".repeat(30_000);
        let tree = parse(&text).valid().unwrap();
        for number in 0..30_000 {
            assert_eq!(tree.document_title(number).line, 2 * number + 2);
        }
        assert!(start.elapsed().as_secs() < 20);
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
