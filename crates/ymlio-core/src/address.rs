//! Values as people ask for them: by a path that is easy to type, or by a line of the text.

use crate::path::{Path, Step, Typed, read_steps};
use crate::problem::{Problem, Result};
use crate::suggest::path_of;
use crate::text::{break_length, excerpt};
use crate::tree::{Kind, NodeId, Tree};
use std::fmt;
use std::ops::Range;
use std::str::FromStr;

/// A path as it is typed. Next to everything that a [`Path`] knows, `ports.0` is the first item of a list, and
/// `containers[name=web]` is the item with this name.
///
/// Only a document tells what such a step means, so [`Tree::locate`] makes the exact path of it.
///
/// ```
/// use ymlio_core::{Address, parse};
///
/// let tree = parse("containers:\n  - {name: web, ports: [80, 443]}\n").valid()?;
/// let address: Address = "containers[name=web].ports.1".parse()?;
/// assert_eq!(tree.locate(0, &address)?.to_string(), "containers[0].ports[1]");
/// # Ok::<(), ymlio_core::Problem>(())
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Address(Vec<Typed>);

impl FromStr for Address {
    type Err = Problem;

    fn from_str(text: &str) -> Result<Address> {
        read_steps(text).map(Address)
    }
}

impl From<Path> for Address {
    fn from(path: Path) -> Address {
        Address(path.steps().iter().cloned().map(Typed::Step).collect())
    }
}

impl fmt::Display for Address {
    /// Writes the address so that it is read as the same address again.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut steps = Vec::new();
        let mut is_first = true;
        let mut show = |steps: &mut Vec<Step>, formatter: &mut fmt::Formatter<'_>| {
            let path = steps.drain(..).collect::<Path>().to_string();
            let dot = if is_first || path.is_empty() || path.starts_with('[') {
                ""
            } else {
                "."
            };
            is_first = false;
            write!(formatter, "{dot}{path}")
        };
        for step in &self.0 {
            match step {
                Typed::Step(step) => steps.push(step.clone()),
                Typed::Item { key, value } => {
                    show(&mut steps, formatter)?;
                    if value.contains([']', '"', '\\']) {
                        let value = value.replace('\\', "\\\\").replace('"', "\\\"");
                        write!(formatter, "[{key}=\"{value}\"]")?;
                    } else {
                        write!(formatter, "[{key}={value}]")?;
                    }
                }
            }
        }
        show(&mut steps, formatter)
    }
}

impl Address {
    /// True for a whole document.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The list that gets a new item, if the address ends with `[+]`.
    pub fn list_of_new_item(&self) -> Option<Address> {
        match self.0.split_last() {
            Some((Typed::Step(Step::NewItem), list)) => Some(Address(list.to_vec())),
            _ => None,
        }
    }
}

impl Tree<'_> {
    /// The exact path of an address in one document, the first one is 0. Only an item that is asked for by one of its
    /// values has to be there.
    pub fn locate(&self, document: usize, address: &Address) -> Result<Path> {
        let mut here = self.documents().get(document).and_then(|document| document.root);
        let mut steps: Vec<Step> = Vec::new();
        for typed in &address.0 {
            let collection = here.and_then(|id| self.resolve(id).ok());
            let step = match typed {
                Typed::Step(Step::Key(key)) if collection.is_some_and(|id| self.node(id).kind == Kind::List) => {
                    let number = key.bytes().all(|byte| byte.is_ascii_digit()).then(|| key.parse().ok());
                    number.flatten().map_or(Step::Key(key.clone()), Step::Index)
                }
                Typed::Step(step) => step.clone(),
                Typed::Item { key, value } => {
                    let around: Path = steps.iter().cloned().collect();
                    let list = self.find(document, &around)?.value;
                    Step::Index(self.item_with(&around, self.resolve(list)?, key, value)?)
                }
            };
            here = collection
                .and_then(|id| self.child(id, &step).ok())
                .map(|found| found.value);
            steps.push(step);
        }
        Ok(steps.into_iter().collect())
    }

    /// The only item of a list that is a map with this value.
    fn item_with(&self, around: &Path, list: NodeId, key: &str, wanted: &str) -> Result<usize> {
        let place = self.place(self.node(list).span.start);
        let wrong = |code, message: String| {
            Problem::new(
                code,
                format!("there is nothing at {around}[{key}={wanted}]: {message}"),
                "",
            )
            .at(place)
        };
        if self.node(list).kind != Kind::List {
            let message = format!("this is {}, not a list", self.describe(list));
            return Err(wrong("not-a-list", message));
        }
        let step = Step::Key(key.to_string());
        let value_of = |item: NodeId| {
            let map = self.resolve(item)?;
            if self.node(map).kind != Kind::Map {
                return Ok(None);
            }
            let value = match self.child(map, &step) {
                Ok(found) => self.resolve(found.value)?,
                Err(problem) if problem.is_missing() => return Ok(None),
                Err(problem) => return Err(problem),
            };
            Ok((self.node(value).kind == Kind::Scalar).then(|| self.value(value)))
        };
        let values: Vec<_> = self.children(list).map(value_of).collect::<Result<_>>()?;
        let mut found = values
            .iter()
            .enumerate()
            .filter(|(_, value)| value.as_deref() == Some(wanted))
            .map(|(number, _)| number);
        match (found.next(), found.count()) {
            (Some(number), 0) => Ok(number),
            (Some(first), others) => {
                let message = format!("{} items have this {key}, the first is [{first}]", others + 1);
                Err(wrong("several-items", message))
            }
            (None, _) => {
                const MOST_SHOWN: usize = 8;
                let known: Vec<_> = values.iter().flatten().map(|value| excerpt(value)).collect();
                let shown = known.iter().take(MOST_SHOWN).cloned().collect::<Vec<_>>().join(", ");
                let message = match known.len() {
                    0 => format!("no item of the list has the key {key}"),
                    count if count > MOST_SHOWN => {
                        format!("the items have the {key} {shown} and {} more", count - MOST_SHOWN)
                    }
                    _ => format!("the items have the {key} {shown}"),
                };
                Err(wrong("no-such-item", message))
            }
        }
    }

    /// All documents that have a value at an address, at least one, with the exact path in each of them. A text with one
    /// document gives that one, also without the value.
    pub fn locate_all(&self, address: &Address) -> Result<Vec<(usize, Path)>> {
        let numbers = self.documents_where(|number| self.find(number, &self.locate(number, address)?).map(drop))?;
        numbers
            .into_iter()
            .map(|number| Ok((number, self.locate(number, address)?)))
            .collect()
    }

    /// The document that is meant, as for [`Tree::choose_document`], and the exact path in it.
    pub fn choose(&self, address: &Address, wanted: Option<&str>) -> Result<(usize, Path)> {
        let number = match wanted {
            Some(wanted) => self.document_named(wanted)?,
            None => {
                let found = self.locate_all(address)?;
                self.only_document(found.into_iter().map(|(number, _)| number).collect())?
            }
        };
        Ok((number, self.locate(number, address)?))
    }

    /// The value in a line, with the number of its document. Both numbers are counted from 1, the column in characters.
    ///
    /// All lines of a text below `|` lead to the whole text, and a line with nothing but a key leads to everything below
    /// it. Without a column, a line with several values is an error that names them.
    ///
    /// ```
    /// let tree = ymlio_core::parse("services:\n  web: {image: nginx, port: 80}\n").valid()?;
    /// assert_eq!(tree.locate_line(2, Some(9))?.1.to_string(), "services.web.image");
    /// assert_eq!(tree.locate_line(1, None)?.1.to_string(), "services");
    /// assert_eq!(tree.locate_line(2, None).unwrap_err().code, "several-values");
    /// # Ok::<(), ymlio_core::Problem>(())
    /// ```
    pub fn locate_line(&self, line: usize, column: Option<usize>) -> Result<(usize, Path)> {
        let Some(range) = range_of_line(self.text(), line) else {
            let count = self.place(u32::try_from(self.text().len()).unwrap_or(u32::MAX)).line;
            let count = count - usize::from(count > 1 && self.text().ends_with(['\n', '\r']));
            let message = format!("there is no line {line}, the last one is {count}");
            return Err(Problem::new("no-such-line", message, ""));
        };
        let on_line = self.entries_in(&range);
        let entry = match column {
            Some(column) => {
                let content = self.text().get(range.clone()).unwrap_or_default();
                let before: usize = content.chars().take(column.saturating_sub(1)).map(char::len_utf8).sum();
                at_place(&on_line, range.start + before)
            }
            None => {
                let mut values = on_line.iter().filter(|entry| entry.is_single);
                match (values.next(), values.count()) {
                    (Some(value), 0) => Some(value),
                    (Some(_), _) => return Err(self.several_values(line, &on_line)),
                    (None, _) => on_line.iter().rev().find(|entry| entry.starts_here),
                }
            }
        };
        let Some(entry) = entry else {
            let message = format!("there is no value in line {line}");
            return Err(Problem::new("no-value", message, "name a line with a key or a value"));
        };
        if self.has_key_without_name(entry.value) {
            let message = format!("the key in line {line} is a map or a list, so no path leads there");
            return Err(Problem::new("no-value", message, ""));
        }
        Ok((self.node(entry.value).document as usize, path_of(self, entry.value)))
    }

    /// Every key with its value and every item that has something in these bytes, in their order.
    fn entries_in(&self, range: &Range<usize>) -> Vec<OnLine> {
        let mut found = Vec::new();
        for root in self.documents().iter().filter_map(|document| document.root) {
            let span = self.node(root).outer().range();
            if span.start >= range.end || span.end < range.start {
                continue;
            }
            if !self.node(root).is_collection() {
                found.extend(self.on_line(None, root, range));
            }
            let mut walk = self.walk(root);
            while let Some(visit) = walk.next() {
                let crate::tree::Visit::Enter(id) = visit else { continue };
                let node = self.node(id);
                if !node.is_collection() {
                    continue;
                }
                let span = node.outer().range();
                if span.start >= range.end || span.end < range.start {
                    walk.leave_out(id);
                    continue;
                }
                if node.kind == Kind::Map {
                    let entries = self.entries(id);
                    found.extend(entries.filter_map(|(key, value)| self.on_line(Some(key), value, range)));
                } else {
                    found.extend(self.children(id).filter_map(|item| self.on_line(None, item, range)));
                }
            }
        }
        found.sort_by_key(|entry| entry.start);
        found
    }

    fn on_line(&self, key: Option<NodeId>, value: NodeId, range: &Range<usize>) -> Option<OnLine> {
        let touches = |span: &Range<usize>| span.start < range.end && (span.end > range.start || span.is_empty());
        let node = self.node(value);
        let key = key.map(|key| self.node(key).outer().range());
        let span = node.outer().range();
        let starts_here = range.contains(&key.as_ref().map_or(span.start, |key| key.start));
        let is_single = !node.is_collection() || self.children(value).next().is_none();
        // an empty value has no place of its own, so it is where its key is
        let has_value = is_single
            && (if span.is_empty() {
                starts_here
            } else {
                touches(&span) && span.end > range.start
            });
        (starts_here || has_value).then(|| OnLine {
            value,
            start: key.as_ref().map_or(span.start, |key| key.start),
            key,
            span,
            is_single: has_value,
            starts_here,
        })
    }

    fn several_values(&self, line: usize, entries: &[OnLine]) -> Problem {
        const MOST_SHOWN: usize = 5;
        let values: Vec<_> = entries.iter().filter(|entry| entry.is_single).collect();
        let column = |entry: &OnLine| self.place(u32::try_from(entry.start).unwrap_or(u32::MAX)).column;
        let shown = values.iter().take(MOST_SHOWN);
        let shown: Vec<_> = shown
            .map(|entry| format!("{} (column {})", path_of(self, entry.value), column(entry)))
            .collect();
        let more = match values.len().saturating_sub(MOST_SHOWN) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        let message = format!("line {line} has {} values: {}{more}", values.len(), shown.join(", "));
        let first = values.first().map_or(0, |entry| entry.start);
        let first = self.place(u32::try_from(first).unwrap_or(u32::MAX));
        let hint = format!("add the column, such as :{line}:{}, or give the path", first.column);
        Problem::new("several-values", message, hint).at(first)
    }

    /// True if a map or a list is the key of the value or of something around it.
    fn has_key_without_name(&self, value: NodeId) -> bool {
        let mut ways = std::iter::successors(Some(value), |id| self.parent(*id));
        ways.any(|id| {
            let Some(around) = self.parent(id) else { return false };
            let mut entries = self.entries(around);
            entries.any(|(key, value)| (value == id || key == id) && self.node(key).kind != Kind::Scalar)
        })
    }
}

/// A key with its value or an item, seen from one line.
struct OnLine {
    value: NodeId,
    /// Where the key starts, or the value without one.
    start: usize,
    key: Option<Range<usize>>,
    span: Range<usize>,
    /// The line has a part of a value that is no map and no list with something in it.
    is_single: bool,
    starts_here: bool,
}

/// The entry whose key or value is at a place, otherwise the last one that starts before it.
fn at_place(entries: &[OnLine], at: usize) -> Option<&OnLine> {
    let exact = entries.iter().rev().find(|entry| {
        entry.key.as_ref().is_some_and(|key| key.contains(&at))
            || entry.is_single && entry.span.contains(&at)
            || entry.span.start == at && entry.key.is_some() && !entry.span.is_empty()
    });
    let before = || {
        entries
            .iter()
            .rev()
            .find(|entry| entry.starts_here && entry.start <= at)
    };
    let only = || entries.iter().find(|entry| entry.is_single);
    exact.or_else(before).or_else(only).or_else(|| entries.first())
}

/// The bytes of a line without its line break, the first one is 1.
fn range_of_line(text: &str, line: usize) -> Option<Range<usize>> {
    let mut start = 0;
    let mut number = 1;
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let length = break_length(bytes, at);
        if length == 0 {
            at += 1;
            continue;
        }
        if number == line {
            return Some(start..at);
        }
        at += length;
        start = at;
        number += 1;
    }
    (number == line && start < bytes.len()).then_some(start..bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    const DEPLOYMENT: &str = "kind: Deployment\nspec:\n  containers:\n    - name: web\n      ports: [80, 443]\n    - name: \"si]de\"\n      \
                              env: {A: 1}\n    - name: twin\n    - name: twin\n    - 5\n  '0': zero\n";

    fn locate(text: &str, address: &str) -> Result<String, String> {
        let tree = parse(text).valid().unwrap();
        let address: Address = address.parse().map_err(|problem: Problem| problem.to_string())?;
        let path = tree.locate(0, &address);
        path.map(|path| path.to_string())
            .map_err(|problem| format!("{}: {}", problem.code, problem.message))
    }

    #[test]
    fn typed_steps_become_exact_paths() {
        for (typed, expected) in [
            ("spec.containers[name=web].ports.1", "spec.containers[0].ports[1]"),
            (r#"spec.containers[name="si]de"].env.A"#, "spec.containers[1].env.A"),
            ("spec.containers.0.name", "spec.containers[0].name"),
            ("spec.containers[name=web].ports[+]", "spec.containers[0].ports[+]"),
            ("spec.0", "spec.0"),
            ("/spec/containers/0", "/spec/containers/0"),
            ("spec.new.0.deep", "spec.new.0.deep"),
            ("", ""),
        ] {
            assert_eq!(locate(DEPLOYMENT, typed).as_deref(), Ok(expected), "{typed}");
        }
        let aliases = "base: &base [{name: a, x: 1}]\nuse: *base\n";
        assert_eq!(locate(aliases, "use[name=a].x").as_deref(), Ok("use[0].x"));
    }

    #[test]
    fn items_that_are_not_clear_are_explained() {
        for (typed, expected) in [
            (
                "spec.containers[name=wbe]",
                "no-such-item: there is nothing at spec.containers[name=wbe]: the items have the name \"web\", \"si]de\", \
                 \"twin\", \"twin\"",
            ),
            (
                "spec.containers[name=twin].x",
                "several-items: there is nothing at spec.containers[name=twin]: 2 items have this name, the first is [2]",
            ),
            (
                "spec.containers[id=1]",
                "no-such-item: there is nothing at spec.containers[id=1]: no item of the list has the key id",
            ),
            (
                "spec[name=web]",
                "not-a-list: there is nothing at spec[name=web]: this is a map, not a list",
            ),
            (
                "nothing[name=web]",
                "no-such-key: there is nothing at nothing: the keys are kind, spec",
            ),
        ] {
            assert_eq!(locate(DEPLOYMENT, typed), Err(expected.to_string()), "{typed}");
        }
        assert!(locate("a: 1", "a[=web]").unwrap_err().contains("needs a number"));
        assert!(
            locate("a: 1", r#"a[name="web]"#)
                .unwrap_err()
                .contains("needs a number")
        );
    }

    #[test]
    fn addresses_are_written_as_they_are_read() {
        for text in [
            "a.b[0]",
            "a[name=web].b",
            r#"a[name="x]y"][+]"#,
            "[name=web]",
            "/a/0",
            "",
            r#""a.b"[k=v].c[0].d"#,
        ] {
            let address: Address = text.parse().unwrap();
            assert_eq!(address.to_string(), text);
        }
        let list = |text: &str| {
            text.parse::<Address>()
                .unwrap()
                .list_of_new_item()
                .map(|list| list.to_string())
        };
        assert_eq!((list("a.b[+]").as_deref(), list("a[+].b")), (Some("a.b"), None));
        assert!(Address::default().is_empty());
    }

    #[test]
    fn documents_are_chosen_by_what_they_have() {
        let text = format!("{DEPLOYMENT}---\nkind: Service\nspec: {{ports: [{{name: http}}]}}\n");
        let tree = parse(&text).valid().unwrap();
        let address = |text: &str| text.parse::<Address>().unwrap();
        let (number, path) = tree.choose(&address("spec.ports[name=http].name"), None).unwrap();
        assert_eq!((number, path.to_string().as_str()), (1, "spec.ports[0].name"));
        assert_eq!(
            tree.choose(&address("spec"), None).unwrap_err().code,
            "several-documents"
        );
        assert_eq!(tree.choose(&address("spec"), Some("2")).unwrap().0, 1);
        assert_eq!(tree.locate_all(&address("kind")).unwrap().len(), 2);
        let problem = tree.choose(&address("spec.containers[name=x]"), None).unwrap_err();
        assert!(
            problem
                .message
                .starts_with("none of the 2 documents has this path, document 1: "),
            "{problem}"
        );
    }

    #[test]
    fn lines_lead_to_values() {
        let text = "# top\r\nname: shop\r\nservices:\r\n  web:\r\n    image: nginx # x\r\n    run: |\r\n      one\r\n\r\n      two\r\n    \
                    ports: [80, 443]\r\n    empty:\r\n    none: {}\r\n  list:\r\n    - a: 1\r\n      b: 2\r\n    -\r\n      c: 3\r\n    \
                    - plain\r\n      more\r\n---\r\nkey: \u{e4}\r\n{\"a\": 1}: x\r\n";
        let text = text.replace("{\"a\": 1}: x\r\n", "");
        let tree = parse(&text).valid().unwrap();
        for (line, column, expected) in [
            (2, None, "0 name"),
            (2, Some(1), "0 name"),
            (2, Some(99), "0 name"),
            (3, None, "0 services"),
            (4, None, "0 services.web"),
            (5, None, "0 services.web.image"),
            (6, None, "0 services.web.run"),
            (7, None, "0 services.web.run"),
            (8, None, "0 services.web.run"),
            (9, Some(7), "0 services.web.run"),
            (10, Some(5), "0 services.web.ports"),
            (10, Some(12), "0 services.web.ports"),
            (10, Some(13), "0 services.web.ports[0]"),
            (10, Some(15), "0 services.web.ports[0]"),
            (10, Some(17), "0 services.web.ports[1]"),
            (11, None, "0 services.web.empty"),
            (12, None, "0 services.web.none"),
            (14, None, "0 services.list[0].a"),
            (15, None, "0 services.list[0].b"),
            (17, None, "0 services.list[1].c"),
            (18, None, "0 services.list[2]"),
            (19, None, "0 services.list[2]"),
            (21, None, "1 key"),
        ] {
            let found = tree
                .locate_line(line, column)
                .map(|(document, path)| format!("{document} {path}"));
            assert_eq!(found.as_deref(), Ok(expected), "{line} {column:?}");
        }
        for (line, code, expected) in [
            (1, "no-value", "there is no value in line 1"),
            (
                10,
                "several-values",
                "line 10 has 2 values: services.web.ports[0] (column 13), services.web.ports[1] (column 17)",
            ),
            (16, "no-value", "there is no value in line 16"),
            (20, "no-value", "there is no value in line 20"),
            (22, "no-such-line", "there is no line 22, the last one is 21"),
            (0, "no-such-line", "there is no line 0, the last one is 21"),
        ] {
            let problem = tree.locate_line(line, None).unwrap_err();
            assert_eq!((problem.code, problem.message.as_str()), (code, expected));
        }
        let tree = parse("? [a]\n: {b: 1}\n");
        assert!(
            tree.locate_line(2, None)
                .unwrap_err()
                .message
                .contains("so no path leads there")
        );
        assert_eq!(parse("only").locate_line(1, None).unwrap().1, Path::default());
        assert_eq!(parse("").locate_line(1, None).unwrap_err().code, "no-such-line");
    }
}
