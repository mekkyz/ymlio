//! Addresses: paths the way people type them, and `line:column`.

use crate::entries::is_gap;
use crate::find::Found;
use crate::path::{Path, Step, Typed, read_steps, split_value};
use crate::problem::{Problem, Result};
use crate::suggest::path_of;
use crate::text::{BYTE_ORDER_MARK, MOST_SHOWN, break_length, excerpt, listed};
use crate::toml::{Origin, has_requirements, is_about, name_in};
use crate::tree::{Kind, NodeId, Style, Token, TokenKind, Tree, Visit};
use std::fmt;
use std::ops::Range;
use std::str::FromStr;

/// A path as typed: also `ports.0` for a list item, `containers[name=web]`, and `env[PORT=]` for a text such as `PORT=80`.
/// [`Tree::locate`] makes a [`Path`] of it. With `[*]` or `[**]` it leads to several places, see [`Tree::matches`].
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Address(pub(crate) Vec<Typed>);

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
    /// The output parses back to the same address.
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
                    formatter.write_str(&item(key, value))?;
                }
                Typed::Every | Typed::Anywhere => {
                    show(&mut steps, formatter)?;
                    formatter.write_str(if *step == Typed::Every { "[*]" } else { "[**]" })?;
                }
            }
        }
        show(&mut steps, formatter)
    }
}

fn item(key: &str, value: &str) -> String {
    let quoted = |text: &str| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""));
    let key = if key.contains([']', '[', '=', '"', '\\']) {
        quoted(key)
    } else {
        key.to_string()
    };
    let value = if value.contains([']', '"', '\\']) {
        quoted(value)
    } else {
        value.to_string()
    };
    format!("[{key}={value}]")
}

/// True if a message can show the values of this key. Any other value could be a password in a public log.
fn has_open_values(key: &str) -> bool {
    matches!(key, "kind" | "name" | "id")
}

impl Address {
    /// True if a message can show the values that are there, because the last key is `kind`, `name` or `id`.
    pub fn has_open_values(&self) -> bool {
        let last = self.0.last();
        last.is_some_and(|last| matches!(last, Typed::Step(step) if step.as_key().is_some_and(has_open_values)))
    }

    /// Splits a condition such as `kind=Deployment` into its path and its value. `None` if there is only a path.
    pub fn split_value(text: &str) -> Option<(&str, &str)> {
        split_value(text)
    }

    #[cfg(feature = "second-opinion")]
    pub(crate) fn from_steps(steps: Vec<Typed>) -> Address {
        Address(steps)
    }

    /// True for a whole document.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// True for the same address, and for one below the other.
    pub fn is_in(&self, around: &Address) -> bool {
        self.0.starts_with(&around.0)
    }

    /// The last key, if the steps in front of it are the ones of the other address: `front` in `services.front` for `services.web`.
    pub fn key_beside(&self, other: &Address) -> Option<&str> {
        let is_same = |(one, two): (&Typed, &Typed)| match (one, two) {
            (Typed::Every | Typed::Anywhere, _) | (_, Typed::Every | Typed::Anywhere) => true,
            _ => one == two,
        };
        let ((last, around), (_, other)) = (self.0.split_last()?, other.0.split_last()?);
        let is_beside = around.len() == other.len() && around.iter().zip(other).all(is_same);
        // [**].old is no reason to refuse a.b
        let has_same = around.iter().zip(other).any(|(one, two)| one == two);
        match last {
            Typed::Step(step) if is_beside && has_same => step.as_key(),
            _ => None,
        }
    }

    /// This address with the entries of a path in place of each `[*]`. The path is one that `pattern` finds.
    pub fn with_entries_of(&self, pattern: &Address, path: &Path) -> Address {
        let steps = pattern.0.iter().zip(path.steps());
        let mut entries = steps
            .filter(|(typed, _)| matches!(typed, Typed::Every))
            .map(|(_, step)| step);
        let filled = self.0.iter().map(|typed| match typed {
            Typed::Every => entries.next().cloned().map_or(Typed::Every, Typed::Step),
            other => other.clone(),
        });
        Address(filled.collect())
    }

    /// The same address with another key at its end.
    pub fn with_last_key(&self, key: &str) -> Address {
        let around = self.0.split_last().map_or(&[][..], |(_, around)| around);
        Address([around, &[Typed::Step(Step::Key(key.into()))]].concat())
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
    /// Turns an address into an exact path. Documents count from 0.
    pub fn locate(&self, document: usize, address: &Address) -> Result<Path> {
        let steps = address.0.iter().map(|typed| match typed {
            Typed::Step(step) => Some(step),
            _ => None,
        });
        let steps = steps.collect::<Option<Vec<_>>>().filter(|_| self.is_settings());
        if let Some(path) = steps.and_then(|steps| self.path_in_settings(&steps)) {
            return Ok(path);
        }
        let mut here = self.documents().get(document).and_then(|document| document.root);
        let mut steps: Vec<Step> = Vec::new();
        for typed in &address.0 {
            let collection = here.and_then(|id| self.resolve(id).ok());
            let around = || steps.iter().cloned().collect();
            let step = match (collection, typed) {
                (Some(collection), _) => self.exact_step(collection, typed, around)?,
                (None, Typed::Step(step)) => step.clone(),
                (None, _) => {
                    let found = self.find(document, &around())?;
                    self.exact_step(self.resolve(found.value)?, typed, around)?
                }
            };
            here = collection
                .and_then(|id| self.child(id, &step).ok())
                .map(|found| found.value);
            steps.push(step);
        }
        Ok(steps.into_iter().collect())
    }

    /// `around` is the path of the collection.
    pub(crate) fn exact_step(&self, collection: NodeId, typed: &Typed, around: impl Fn() -> Path) -> Result<Step> {
        match typed {
            Typed::Step(Step::Key(key))
                if self.node(collection).kind == Kind::List
                    || self.is_single_block(collection) && self.is_only_block(collection, &around()) =>
            {
                let number = key.bytes().all(|byte| byte.is_ascii_digit()).then(|| key.parse().ok());
                Ok(number.flatten().map_or(Step::Key(key.clone()), Step::Index))
            }
            Typed::Step(step) => Ok(step.clone()),
            Typed::Item { key, value } => self.item_with(&around(), collection, key, value).map(Step::Index),
            Typed::Every | Typed::Anywhere => {
                let star = Address(vec![typed.clone()]);
                let message = format!("{}{star} means several values, and here only one is possible", around());
                Err(Problem::new("several-places", message, "name one of them"))
            }
        }
    }

    fn item_with(&self, around: &Path, list: NodeId, key: &str, wanted: &str) -> Result<usize> {
        let place = self.place_of(list);
        let wrong = |code, message: String| {
            Problem::new(
                code,
                format!("there is nothing at {around}{}: {message}", item(key, wanted)),
                "",
            )
            .at(place)
        };
        let items: Vec<NodeId> = if self.is_only_block(list, around) {
            vec![list]
        } else if self.node(list).kind == Kind::List {
            self.children(list).collect()
        } else {
            let message = format!("this is {}, not a list", self.describe(list));
            return Err(wrong("not-a-list", message));
        };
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
        let is_text_of = |item: NodeId| {
            let text = self.resolve(item).ok().filter(|id| self.node(*id).kind == Kind::Scalar);
            text.is_some_and(|id| self.value(id).split('=').next() == Some(key))
        };
        // the requirements in a pyproject.toml are texts such as "click>=8.1"
        let is_package = |item: NodeId| {
            let is_text = self.node(item).kind == Kind::Scalar;
            self.is_toml() && key == "name" && is_text && is_about(&self.value(item), wanted)
        };
        let values: Vec<_> = items.iter().copied().map(value_of).collect::<Result<_>>()?;
        let mut found = values
            .iter()
            .zip(items)
            .enumerate()
            .filter(|(_, (value, item))| {
                let is_text = || wanted.is_empty() && is_text_of(*item) || is_package(*item);
                value.as_deref() == Some(wanted) || is_text()
            })
            .map(|(number, _)| number);
        match (found.next(), found.count()) {
            (Some(number), 0) => Ok(number),
            (Some(first), others) => {
                let verb = if wanted.is_empty() {
                    "fit".into()
                } else {
                    format!("have this {key}")
                };
                let message = format!("{} items {verb}, the first is [{first}]", others + 1);
                Err(wrong("several-items", message))
            }
            (None, _) => {
                let mut known: Vec<_> = values.iter().flatten().map(|value| excerpt(value)).collect();
                if self.is_toml() && key == "name" && has_requirements(around) {
                    let texts = self.children(list).map(|item| self.value(item));
                    known.extend(texts.filter_map(|text| name_in(&text).map(String::from)));
                }
                let message = if !known.is_empty() && has_open_values(key) {
                    format!("the items have the {key} {}", listed(&known, MOST_SHOWN))
                } else if !known.is_empty() {
                    format!("no item of the list has this {key}")
                } else if wanted.is_empty() {
                    format!("no item of the list is the text {key} or starts with {key}=")
                } else {
                    format!("no item of the list has the key {key}")
                };
                Err(wrong("no-such-item", message))
            }
        }
    }

    /// Every document in which the address exists, with its path there. A single document is returned in any case.
    pub fn locate_all(&self, address: &Address) -> Result<Vec<(usize, Path)>> {
        let numbers = self.documents_where(address, |number| {
            self.find(number, &self.locate(number, address)?).map(drop)
        })?;
        numbers
            .into_iter()
            .map(|number| Ok((number, self.locate(number, address)?)))
            .collect()
    }

    /// Like [`Tree::choose_document`], but for an address.
    pub fn choose(&self, address: &Address, wanted: Option<&str>) -> Result<(usize, Path)> {
        let number = match wanted {
            Some(wanted) => self.document_named(wanted)?,
            None => {
                let found = self.locate_all(address)?;
                self.only_document(found)?
            }
        };
        Ok((number, self.locate(number, address)?))
    }

    /// The document and path of the value at a line and column, both counted from 1.
    pub fn locate_line(&self, line: usize, column: Option<usize>) -> Result<(usize, Path)> {
        Ok(self.locate_value(self.value_on_line(line, column)?))
    }

    /// Like [`Tree::locate_line`], but for a key on the line, whatever its value is.
    pub fn locate_key(&self, line: usize, column: Option<usize>) -> Result<(usize, Path)> {
        Ok(self.locate_value(self.value_of_key(line, column)?))
    }

    /// The value of the key on a line. An item without a key is returned too.
    pub(crate) fn value_of_key(&self, line: usize, column: Option<usize>) -> Result<NodeId> {
        if self.is_toml() {
            let range = self.range_of_line(line)?;
            let at = column.map(|column| self.offset_in(&range, column));
            if let Some(value) = self.value_of_key_in_toml(&range, at) {
                return Ok(value);
            }
        }
        if column.is_none() {
            let range = self.range_of_line(line)?;
            let on_line = self.entries_in(&range);
            let has_key = |entry: &&OnLine| entry.key.as_ref().is_some_and(|key| range.contains(&key.start));
            let keys: Vec<_> = on_line.iter().filter(has_key).collect();
            match keys.as_slice() {
                [] => {}
                [key] => return self.with_name(line, key.value),
                _ => return Err(self.several_on_line(line, "keys", &keys)),
            }
        }
        let value = self.value_on_line(line, column)?;
        let map = self.parent(value);
        let key = map.and_then(|map| self.entries(map).find(|(_, other)| *other == value));
        let place = key.map(|(key, _)| self.place(self.node(key).outer_start));
        if let Some(place) = place.filter(|place| place.line != line) {
            // such as a line of a text below |
            let message = format!("there is no key on line {line}, it belongs to {}", path_of(self, value));
            let hint = format!("the key is on line {}", place.line);
            return Err(Problem::new("wrong-key", message, hint));
        }
        Ok(value)
    }

    fn offset_in(&self, line: &Range<usize>, column: usize) -> usize {
        let content = self.text().get(line.clone()).unwrap_or_default();
        // it is no column, see Lines::place
        let content = content.strip_prefix(BYTE_ORDER_MARK).unwrap_or(content);
        let before: usize = content.chars().take(column.saturating_sub(1)).map(char::len_utf8).sum();
        line.end - content.len() + before
    }

    fn range_of_line(&self, line: usize) -> Result<Range<usize>> {
        range_of_line(self.text(), line).ok_or_else(|| {
            let count = self.place(u32::try_from(self.text().len()).unwrap_or(u32::MAX)).line;
            let count = count - usize::from(count > 1 && self.text().ends_with(['\n', '\r']));
            let message = format!("there is no line {line}, the last one is {count}");
            Problem::new("no-such-line", message, "")
        })
    }

    pub(crate) fn value_on_line(&self, line: usize, column: Option<usize>) -> Result<NodeId> {
        let range = self.range_of_line(line)?;
        let mut headers = self.statements().iter().filter(|statement| statement.is_header);
        if let Some(header) = headers.find(|header| range.contains(&(header.span.start as usize))) {
            // [[name]] is its own item, also the first one, and never the whole list
            return Ok(header.node);
        }
        let on_line = self.entries_in(&range);
        let entry = match column {
            Some(column) => at_place(&on_line, self.offset_in(&range, column)),
            None => {
                let mut values = on_line.iter().filter(|entry| entry.is_single);
                match (values.next(), values.count()) {
                    (Some(value), 0) => Some(value),
                    (Some(_), _) => {
                        let values: Vec<_> = on_line.iter().filter(|entry| entry.is_single).collect();
                        return Err(self.several_on_line(line, "values", &values));
                    }
                    // a dash alone on its line counts only if nothing else starts there
                    (None, _) => {
                        let mut from_last = on_line.iter().rev();
                        let content = from_last.clone().find(|entry| entry.has_content_here);
                        content.or_else(|| from_last.find(|entry| entry.starts_here))
                    }
                }
            }
        };
        let Some(entry) = entry else {
            let message = format!("there is no value on line {line}");
            return Err(Problem::new("no-value", message, "name a line with a key or a value"));
        };
        self.with_name(line, entry.value)
    }

    /// A value that a path can name.
    fn with_name(&self, line: usize, value: NodeId) -> Result<NodeId> {
        if self.has_key_without_name(value) {
            let message = format!("the key on line {line} is a map or a list, so no path leads there");
            return Err(Problem::new("no-value", message, ""));
        }
        Ok(value)
    }

    /// The line of a value alone, which is faster. A map or a list is where its key or its dash is.
    pub fn first_line_of(&self, found: &Found) -> usize {
        let value = self.node(found.value);
        let is_single = !value.is_collection() || self.children(found.value).next().is_none();
        self.line(match found.key {
            _ if is_single || self.parent(found.value).is_none() => value.outer_start,
            Some(key) => self.node(key).outer_start,
            None => self.start_of_item(found.value),
        })
    }

    /// The line of a value, and its column if the line alone leads to another one. [`Tree::locate_line`] finds it again there.
    /// A map or a list is where its key or its dash is.
    pub fn line_of(&self, found: &Found) -> (usize, Option<usize>) {
        let value = self.node(found.value);
        if self.has_header(found.value) {
            return (self.place(value.outer_start).line, None);
        }
        if self.is_on_own_line(found.value) {
            let place = self.place(value.outer_start);
            let key = found.key.map(|key| self.place(self.node(key).outer_start));
            let start = key.filter(|key| key.line == place.line).unwrap_or(place);
            return (place.line, self.has_neighbour(found.value).then_some(start.column));
        }
        let start = self.place(self.start_of(found));
        let is_dash_of_two = found.key.is_none() && {
            let list = self.parent(found.value);
            let is_item = list
                .and_then(|list| self.parent(list))
                .is_some_and(|around| self.node(around).kind == Kind::List);
            is_item && list.is_some_and(|list| self.place_of(list) == start)
        };
        let needs_column = is_dash_of_two || self.place(value.span.start).line == start.line;
        (start.line, needs_column.then_some(start.column))
    }

    /// The line of [`Tree::line_of`]. Without the column, it is quick for a file on one line too.
    pub fn line_number(&self, found: &Found) -> usize {
        self.line(self.start_of(found))
    }

    /// True for a single value, which can be below its key, and for a whole document.
    fn is_on_own_line(&self, value: NodeId) -> bool {
        self.children(value).next().is_none() || self.parent(value).is_none()
    }

    /// True for a table or a list of tables in TOML with a header, which can be far away from the first use of its name.
    pub(crate) fn has_header(&self, value: NodeId) -> bool {
        matches!(self.origin(value), Some(Origin::Header | Origin::Tables)) && self.parent(value).is_some()
    }

    pub(crate) fn start_of(&self, found: &Found) -> u32 {
        match found.key {
            _ if self.has_header(found.value) => self.node(found.value).outer_start,
            _ if self.is_on_own_line(found.value) => self.node(found.value).outer_start,
            Some(key) => self.node(key).outer_start,
            None => self.start_of_item(found.value),
        }
    }

    /// True if a comma divides this value from another one on its line.
    fn has_neighbour(&self, value: NodeId) -> bool {
        let is_in_brackets = |around| self.node(around).style == Style::Flow;
        if !self.parent(value).is_some_and(is_in_brackets) {
            return false;
        }
        let start = self.node(value).outer_start;
        let at = self.tokens().partition_point(|token| token.span.start < start);
        let (before, after) = self.tokens().split_at(at);
        let is_on_line = |token: &&Token| token.kind != TokenKind::Break;
        let mut behind_comma = after.iter().take_while(is_on_line);
        behind_comma.any(|token| token.kind == TokenKind::Comma) && behind_comma.any(|token| !is_gap(token.kind))
            || before
                .iter()
                .rev()
                .take_while(is_on_line)
                .any(|token| token.kind == TokenKind::Comma)
    }

    /// The dash of an item, or its own start in brackets.
    fn start_of_item(&self, item: NodeId) -> u32 {
        let start = self.node(item).outer_start;
        let tokens = self.tokens();
        let before = tokens.partition_point(|token| token.span.start < start);
        let mut before = tokens.get(..before).unwrap_or_default().iter().rev();
        let mark = before.find(|token| !is_gap(token.kind));
        mark.filter(|token| token.kind == TokenKind::Dash)
            .map_or(start, |dash| dash.span.start)
    }

    /// The document and the own path of a value, also if it was found through an alias.
    pub fn locate_value(&self, value: NodeId) -> (usize, Path) {
        (self.node(value).document as usize, path_of(self, value))
    }

    fn entries_in(&self, range: &Range<usize>) -> Vec<OnLine> {
        let mut found = Vec::new();
        for root in self.roots() {
            let span = self.node(root).outer().range();
            if span.start >= range.end || span.end < range.start {
                continue;
            }
            if !self.node(root).is_collection() {
                found.extend(self.on_line(None, root, range));
            }
            let mut walk = self.walk(root);
            while let Some(visit) = walk.next() {
                let Visit::Enter(id) = visit else { continue };
                let node = self.node(id);
                if !node.is_collection() {
                    continue;
                }
                let span = node.outer().range();
                // a table of TOML can be in several places
                let is_elsewhere = self.dialect().is_none()
                    && !self.is_settings()
                    && (span.start >= range.end || span.end < range.start);
                // {{ name }} is one value, although YAML reads a map in a map
                if is_elsewhere || self.bare_action(id).is_some() {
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
        let start = key
            .as_ref()
            .map_or_else(|| self.start_of_item(value) as usize, |key| key.start);
        let starts_here = range.contains(&start);
        let has_content_here = if key.is_some() {
            starts_here
        } else {
            range.contains(&span.start)
        };
        let is_empty = || self.children(value).next().is_none();
        let is_single = !node.is_collection() || is_empty() || self.bare_action(value).is_some();
        // an empty value has no position of its own, so it counts where its key is
        let has_value = is_single
            && (if span.is_empty() {
                has_content_here
            } else {
                touches(&span) && span.end > range.start
            });
        (starts_here || has_content_here || has_value).then_some(OnLine {
            value,
            start,
            key,
            span,
            is_single: has_value,
            starts_here,
            has_content_here,
        })
    }

    fn several_on_line(&self, line: usize, what: &str, entries: &[&OnLine]) -> Problem {
        let column = |entry: &OnLine| self.place(u32::try_from(entry.start).unwrap_or(u32::MAX)).column;
        let show = |entry: &&OnLine| format!("{} (column {})", path_of(self, entry.value), column(entry));
        let shown: Vec<_> = entries.iter().map(show).collect();
        let message = format!("line {line} has {} {what}: {}", entries.len(), listed(&shown, 5));
        let first = entries.first().map_or(0, |entry| entry.start);
        let first = self.place(u32::try_from(first).unwrap_or(u32::MAX));
        let hint = format!("add the column, such as :{line}:{}, or give the path", first.column);
        Problem::new("several-values", message, hint).at(first)
    }

    /// No path can name a value below such a key.
    fn has_key_without_name(&self, value: NodeId) -> bool {
        let mut ways = std::iter::successors(Some(value), |id| self.parent(*id));
        ways.any(|id| {
            let Some(around) = self.parent(id) else { return false };
            let mut entries = self.entries(around);
            entries.any(|(key, value)| (value == id || key == id) && self.key_name(key).is_none())
        })
    }
}

/// An entry as seen from one line.
struct OnLine {
    value: NodeId,
    /// The start of its key or its dash.
    start: usize,
    key: Option<Range<usize>>,
    span: Range<usize>,
    /// The line contains part of a scalar or of an empty collection.
    is_single: bool,
    starts_here: bool,
    /// Its key, or for an item what stands behind the dash.
    has_content_here: bool,
}

impl OnLine {
    /// Without the dash.
    fn content_start(&self) -> usize {
        self.key.as_ref().map_or(self.span.start, |key| key.start)
    }
}

/// A dash is its whole item. Everything else falls back to the last entry that starts before `at`.
fn at_place(entries: &[OnLine], at: usize) -> Option<&OnLine> {
    let at_dash = entries
        .iter()
        .find(|entry| entry.start == at && entry.start < entry.span.start && entry.key.is_none());
    if at_dash.is_some() {
        return at_dash;
    }
    let exact = entries.iter().rev().find(|entry| {
        entry.key.as_ref().is_some_and(|key| key.contains(&at))
            || entry.is_single && entry.span.contains(&at)
            || entry.span.start == at && entry.key.is_some() && !entry.span.is_empty()
    });
    let before = || {
        entries
            .iter()
            .rev()
            .find(|entry| entry.has_content_here && entry.content_start() <= at)
    };
    let only = || entries.iter().find(|entry| entry.is_single);
    exact.or_else(before).or_else(only).or_else(|| entries.first())
}

/// Lines count from 1. The line break is not included.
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
    fn a_text_is_found_by_the_part_before_its_equals_sign() {
        let text = "port: &port PORT=80\nenv: [*port, HOST, 'C:\\x=1', A=1, A=2, {name: ''}, {id: }, PORTS=1]\nnames: [{name: web}]\n";
        for (typed, expected) in [
            ("env[PORT=]", "env[0]"),
            ("env[HOST=]", "env[1]"),
            (r"env[C:\x=]", "env[2]"),
            (r#"env["C:\\x"=]"#, "env[2]"),
            ("env[name=]", "env[5]"),
            ("env[id=]", "env[6]"),
        ] {
            assert_eq!(locate(text, typed).as_deref(), Ok(expected), "{typed}");
        }
        for (typed, expected) in [
            (
                "env[A=]",
                "several-items: there is nothing at env[A=]: 2 items fit, the first is [3]",
            ),
            (
                "env[POR=]",
                "no-such-item: there is nothing at env[POR=]: no item of the list is the text POR or starts with POR=",
            ),
            (
                "env[PORT=80]",
                "no-such-item: there is nothing at env[PORT=80]: no item of the list has the key PORT",
            ),
            (
                "names[name=]",
                "no-such-item: there is nothing at names[name=]: the items have the name \"web\"",
            ),
        ] {
            assert_eq!(locate(text, typed), Err(expected.to_string()), "{typed}");
        }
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
        for typed in ["a[=web]", r#"a[""=web]"#, r#"a[name="web]"#, r#"a["name=web]"#] {
            let problem = locate("a: 1", typed).unwrap_err();
            assert!(problem.contains("needs a number"), "{typed}: {problem}");
        }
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
            "command[-c=]",
            r#"env["a]b\\"=]"#,
            r#"["a=b"=c].d"#,
            "a[*].b[**].c[name=x].*[*]",
            "[**].a[*][0]",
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
    fn an_action_without_quotes_is_one_value() {
        let text = "pw: {{ x | default(\"hunter2\") }}\nl: [{{ a }}, {{ b }}]\n";
        let tree = parse(text).valid().unwrap();
        for (line, column, expected) in [
            (1, None, "pw"),
            (1, Some(9), "pw"),
            (2, Some(8), "l[0]"),
            (2, Some(16), "l[1]"),
        ] {
            let (_, path) = tree.locate_line(line, column).unwrap();
            assert_eq!(path.to_string(), expected, "{line} {column:?}");
        }
        let several = tree.locate_line(2, None).unwrap_err().message;
        assert_eq!(several, "line 2 has 2 values: l[0] (column 5), l[1] (column 14)");
    }

    #[test]
    fn a_byte_order_mark_is_no_column() {
        let tree = parse("\u{FEFF}a: [{b: 1, web: {c: 2}}]\n").valid().unwrap();
        let path: Path = "a[0].web".parse().unwrap();
        let (line, column) = tree.line_of(&tree.find(0, &path).unwrap());
        assert_eq!((line, column), (1, Some(12)));
        assert_eq!(tree.locate_line(line, column).unwrap(), (0, path));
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
            (14, Some(5), "0 services.list[0]"),
            (14, Some(4), "0 services.list[0].a"),
            (14, Some(6), "0 services.list[0].a"),
            (15, None, "0 services.list[0].b"),
            (16, None, "0 services.list[1]"),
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
            (1, "no-value", "there is no value on line 1"),
            (
                10,
                "several-values",
                "line 10 has 2 values: services.web.ports[0] (column 13), services.web.ports[1] (column 17)",
            ),
            (20, "no-value", "there is no value on line 20"),
            (22, "no-such-line", "there is no line 22, the last one is 21"),
            (0, "no-such-line", "there is no line 0, the last one is 21"),
        ] {
            let problem = tree.locate_line(line, None).unwrap_err();
            assert_eq!((problem.code, problem.message.as_str()), (code, expected));
        }
        let tree = parse("a:\n  -\n    -\n      - 1\n    - - 2\n").valid().unwrap();
        for (line, column, expected) in [
            (2, None, "a[0]"),
            (3, None, "a[0]"),
            (3, Some(5), "a[0][0]"),
            (4, None, "a[0][0][0]"),
            (5, Some(5), "a[0][1]"),
            (5, Some(7), "a[0][1][0]"),
        ] {
            assert_eq!(
                tree.locate_line(line, column).unwrap().1.to_string(),
                expected,
                "{line} {column:?}"
            );
        }
        for (path, expected) in [
            ("a", (1, None)),
            ("a[0]", (2, None)),
            ("a[0][0]", (3, Some(5))),
            ("a[0][1]", (5, Some(5))),
            ("a[0][1][0]", (5, None)),
        ] {
            assert_eq!(
                tree.line_of(&tree.find(0, &path.parse().unwrap()).unwrap()),
                expected,
                "{path}"
            );
        }
        let text = "a: {x: 1, y: {z: 2}}\nb: [1]\nc: {\n  d: 1,\n  e: 2 }\nf: [{g: 1}, 2,\n  3]\nh: 1, 2\n";
        let tree = parse(text).valid().unwrap();
        for (path, expected) in [
            ("a.x", (1, Some(5))),
            ("a.y.z", (1, Some(15))),
            ("b[0]", (2, None)),
            ("c.d", (4, None)),
            ("c.e", (5, None)),
            ("f[0].g", (6, Some(6))),
            ("f[1]", (6, Some(13))),
            ("f[2]", (7, None)),
            ("h", (8, None)),
        ] {
            let (line, column) = tree.line_of(&tree.find(0, &path.parse().unwrap()).unwrap());
            assert_eq!((line, column), expected, "{path}");
            assert_eq!(tree.locate_line(line, column).unwrap().1.to_string(), path);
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
