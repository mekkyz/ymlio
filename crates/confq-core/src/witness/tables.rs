//! A text as two tables: each address with its data, and each address with its lines.

use super::Doubt;
use super::data::{Data, DataReader, DoubleKey, Key, Title, is_merge_key, key, names, no_word, titles};
use super::read::{Content, LineKind, Node, Source};
use crate::address::Address;
use crate::path::{Step, Typed};
use std::collections::{BTreeMap, HashMap};

/// A place that means the same in all texts. The numbers come from [`Names`].
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct Place(usize);

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum Name {
    Document(usize),
    Titled(Title),
    Key(Key),
    Item(String),
    /// The lines from `---` to the first entry.
    Start,
    EndOfFile,
}

/// The addresses of all texts.
#[derive(Debug, Default)]
pub(super) struct Names {
    places: Vec<(Option<Place>, Name)>,
    known: HashMap<(Option<Place>, Name), Place>,
}

impl Names {
    fn place(&mut self, parent: Option<Place>, name: Name) -> Place {
        let address = (parent, name);
        if let Some(place) = self.known.get(&address) {
            return *place;
        }
        let place = Place(self.places.len());
        self.places.push(address.clone());
        self.known.insert(address, place);
        place
    }

    /// All places, in the order in which they were found.
    pub(super) fn all(&self) -> impl Iterator<Item = Place> {
        (0..self.places.len()).map(Place)
    }

    pub(super) fn parent(&self, place: Place) -> Option<Place> {
        self.places.get(place.0)?.0
    }

    pub(super) fn name(&self, place: Place) -> Option<&Name> {
        self.places.get(place.0).map(|(_, name)| name)
    }

    /// Such as `containers[name=web].image`.
    pub(super) fn show(&self, place: Place) -> String {
        if let (Some(document), Some(Name::Start)) = (self.parent(place), self.name(place)) {
            return format!("the start of {}", self.show(document));
        }
        let mut steps = Vec::new();
        let mut document = String::new();
        let mut next = Some(place);
        while let Some(place) = next {
            match self.name(place) {
                Some(Name::Key(key)) => steps.push(Typed::Step(Step::Key(key.text.clone()))),
                Some(Name::Item(name)) => steps.push(Typed::Item {
                    key: "name".into(),
                    value: name.clone(),
                }),
                Some(Name::Titled(title)) => document = title.show(),
                Some(Name::Document(number)) if *number > 0 => document = format!("document {}", number + 1),
                Some(Name::EndOfFile) => document = "the end of the file".into(),
                Some(Name::Document(_) | Name::Start) | None => {}
            }
            next = self.parent(place);
        }
        steps.reverse();
        let path = Address::from_steps(steps).to_string();
        match (document.is_empty(), path.is_empty()) {
            (true, true) => "the file".into(),
            (true, false) => path,
            (false, true) => document,
            (false, false) => format!("{document}: {path}"),
        }
    }
}

/// The data at one address, without what has an address of its own.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Value<'data> {
    Map,
    /// The names of the items in their order.
    List(Vec<&'data str>),
    Whole(&'data Data),
}

/// A text with its data.
#[derive(Debug)]
pub(super) struct Text<'text> {
    pub(super) source: Source<'text>,
    pub(super) documents: Vec<Data>,
    pub(super) double_keys: Vec<DoubleKey>,
}

impl<'text> Text<'text> {
    pub(super) fn read(text: &'text str) -> Result<Text<'text>, Doubt> {
        let source = Source::read(text)?;
        let (documents, double_keys) = DataReader::new(&source, false).documents()?;
        Ok(Text {
            source,
            documents,
            double_keys,
        })
    }

    /// Like [`Text::read`], but a text without data is a doubt.
    pub(super) fn with_data(text: &'text str) -> Result<Text<'text>, Doubt> {
        let read = Text::read(text)?;
        if read.documents.is_empty() {
            return Err(Doubt::no_data());
        }
        Ok(read)
    }

    /// The first key or anchor that is there twice, with both lines.
    pub(super) fn double(&self) -> Option<(&'static str, &str, [usize; 2])> {
        let key = self.double_keys.first();
        let anchor = || {
            let (name, lines) = self.source.double_anchors.first()?;
            Some(("anchor", name.as_str(), *lines))
        };
        key.map(|key| ("key", key.name.as_str(), key.lines)).or_else(anchor)
    }

    /// The documents with their aliases and merge keys as they stand. `None` if there are none.
    pub(super) fn with_aliases(&self) -> Result<Option<Vec<Data>>, Doubt> {
        if !self.source.has_aliases() {
            return Ok(None);
        }
        let (documents, _) = DataReader::new(&self.source, true).documents()?;
        Ok(Some(documents))
    }

    pub(super) fn titles(&self) -> Option<Vec<Title>> {
        titles(&self.documents)
    }
}

/// An item without an address: the entry around it, and its data.
pub(super) type Item<'a> = (Place, &'a Data);

/// The two tables, and the addresses in the order of the text.
#[derive(Debug, Default)]
pub(super) struct Tables<'a> {
    pub(super) values: BTreeMap<Place, Value<'a>>,
    /// The lines of an entry, with the comments directly above it in its column.
    pub(super) lines: BTreeMap<Place, &'a [&'a str]>,
    /// Other comments, and the empty lines above an entry.
    pub(super) above: BTreeMap<Place, &'a [&'a str]>,
    pub(super) order: Vec<Place>,
    /// Everything below an address in one piece.
    pub(super) whole: BTreeMap<Place, &'a Data>,
    pub(super) below: BTreeMap<Place, Vec<Place>>,
    /// The items without an address, by the entry around them and their data, with their lines.
    pub(super) items: Vec<(Item<'a>, &'a [&'a str])>,
}

/// Where an entry starts.
#[derive(Clone, Copy, Debug)]
struct Start<'a> {
    place: Place,
    line: usize,
    /// False for a document in one piece and for the end of the file.
    has_comments: bool,
    /// The node and the data of an entry in one piece.
    piece: Option<(usize, &'a Data)>,
}

#[derive(Debug)]
struct Writer<'a, 'names> {
    text: &'a Text<'a>,
    names: &'names mut Names,
    tables: Tables<'a>,
    starts: Vec<Start<'a>>,
}

impl<'a> Tables<'a> {
    /// With `has_starts`, the start of a document has a place of its own. Otherwise it belongs to the first entry.
    pub(super) fn of(
        text: &'a Text<'a>,
        by_title: bool,
        has_starts: bool,
        names: &mut Names,
    ) -> Result<Tables<'a>, Doubt> {
        let titles = text.titles().filter(|_| by_title);
        let mut writer = Writer {
            text,
            names,
            tables: Tables::default(),
            starts: Vec::new(),
        };
        for (number, (root, data)) in text.source.roots.iter().zip(&text.documents).enumerate() {
            let title = titles.as_ref().and_then(|titles| titles.get(number));
            let name = title.map_or(Name::Document(number), |title| Name::Titled(title.clone()));
            let place = writer.names.place(None, name);
            writer.values(data, place);
            let first = writer.starts.len();
            if !writer.entries(root.node, Some(data), place)? {
                writer.start(place, root.line, false)?;
                writer.set_piece(root.node, Some(data));
            } else if has_starts && text.source.kind(root.line) == LineKind::Mark {
                let start = Start {
                    place: writer.names.place(Some(place), Name::Start),
                    line: root.line,
                    has_comments: true,
                    piece: None,
                };
                writer.starts.insert(first, start);
            }
        }
        let end = writer.names.place(None, Name::EndOfFile);
        writer.start(end, text.source.lines.len(), false)?;
        writer.lines()?;
        Ok(writer.tables)
    }

    /// The comments directly above an entry in its column.
    pub(super) fn comments(&self, place: Place) -> &'a [&'a str] {
        let lines = self.lines.get(&place).copied().unwrap_or_default();
        let count = lines.iter().take_while(|line| is_comment(line)).count();
        lines.get(..count).unwrap_or_default()
    }
}

pub(super) fn is_comment(line: &&str) -> bool {
    line.trim_start_matches([' ', '\t']).starts_with('#')
}

impl<'a> Writer<'a, '_> {
    fn values(&mut self, data: &'a Data, place: Place) {
        self.tables.whole.insert(place, data);
        let mut below = Vec::new();
        let value = match data {
            Data::Map { entries, .. } if data.is_open() => {
                for (key, data) in entries {
                    below.push((self.names.place(Some(place), Name::Key(key.clone())), data));
                }
                Value::Map
            }
            Data::List { items, .. } if data.is_open() => {
                let names = names(items, "name").unwrap_or_default();
                for (name, data) in names.iter().zip(items) {
                    below.push((self.names.place(Some(place), Name::Item((*name).into())), data));
                }
                Value::List(names)
            }
            _ => Value::Whole(data),
        };
        self.tables.values.insert(place, value);
        self.tables
            .below
            .insert(place, below.iter().map(|(place, _)| *place).collect());
        for (place, data) in below {
            self.values(data, place);
        }
    }

    fn start(&mut self, place: Place, line: usize, has_comments: bool) -> Result<(), Doubt> {
        if self.starts.last().is_some_and(|last| last.line > line) {
            return Err(unclear(line));
        }
        self.starts.push(Start {
            place,
            line,
            has_comments,
            piece: None,
        });
        Ok(())
    }

    fn set_piece(&mut self, node: usize, data: Option<&'a Data>) {
        if let Some(start) = self.starts.last_mut() {
            start.piece = data.map(|data| (node, data));
        }
    }

    /// Finds the entries of a block. False if it is one piece.
    fn entries(&mut self, number: usize, data: Option<&'a Data>, place: Place) -> Result<bool, Doubt> {
        let source = &self.text.source;
        let (Some(node), Some(data)) = (source.node(number), data) else {
            return Ok(false);
        };
        match (&node.content, data) {
            (Content::Map(children), Data::Map { entries, .. }) if is_open_map(node) => {
                for [name, value] in children.as_chunks::<2>().0 {
                    let Some(name) = source.node(*name) else { continue };
                    let key = key(source, name)?;
                    self.check_key(name)?;
                    let data = entries.get(&key).filter(|_| !is_merge_key(&key));
                    let place = self.names.place(Some(place), Name::Key(key));
                    self.start(place, name.line, true)?;
                    self.entries(*value, data, place)?;
                }
                Ok(true)
            }
            (Content::List(numbers), Data::List { items, .. })
                if node.is_block && data.is_open() && self.are_open_maps(numbers) =>
            {
                let names = names(items, "name").unwrap_or_default();
                for ((name, data), number) in names.iter().zip(items).zip(numbers) {
                    let place = self.names.place(Some(place), Name::Item((*name).into()));
                    let line = source.node(*number).map_or(0, |node| node.line);
                    self.start(place, self.line_of_dash(line)?, true)?;
                    self.entries(*number, Some(data), place)?;
                }
                Ok(true)
            }
            _ => {
                self.set_piece(number, Some(data));
                Ok(false)
            }
        }
    }

    /// Finds the lines of all items of a list in one piece, which ends above `end`.
    fn items(&mut self, number: usize, data: &'a Data, place: Place, end: usize) -> Result<(), Doubt> {
        let source = &self.text.source;
        let node = source.node(number).filter(|node| node.is_block);
        let Some(Content::List(numbers)) = node.map(|node| &node.content) else {
            return Ok(());
        };
        let lines = numbers
            .iter()
            .filter_map(|number| source.node(*number))
            .map(|node| node.line);
        let starts = lines
            .map(|line| self.line_of_dash(line))
            .collect::<Result<Vec<_>, _>>()?;
        let tops: Vec<usize> = starts.iter().map(|start| self.top_of_comments(*start, 0)).collect();
        let ends = tops.iter().skip(1).copied().chain([end]);
        for (((data, start), top), end) in data.items().iter().zip(starts).zip(&tops).zip(ends) {
            let is_content = |line: &usize| source.kind(*line) == LineKind::Content;
            let last = (start..end).rev().find(is_content).unwrap_or(start);
            let lines = source.lines.get(*top..=last).ok_or_else(|| unclear(start))?;
            self.tables.items.push(((place, data), lines));
        }
        Ok(())
    }

    /// The first line of the comments directly above this line in its column.
    fn top_of_comments(&self, line: usize, first: usize) -> usize {
        let source = &self.text.source;
        let column = indentation(source.line(line));
        let is_own = |line: &usize| {
            let text = source.line(*line);
            indentation(text) == column && text.trim_start_matches(' ').starts_with('#')
        };
        line - (first..line).rev().take_while(is_own).count()
    }

    fn are_open_maps(&self, numbers: &[usize]) -> bool {
        numbers
            .iter()
            .all(|number| self.text.source.node(*number).is_some_and(is_open_map))
    }

    /// The item can start in a line below its dash.
    fn line_of_dash(&self, from: usize) -> Result<usize, Doubt> {
        let source = &self.text.source;
        for line in (0..=from).rev() {
            let rest = source.line(line).trim_start_matches([' ', '\t']).strip_prefix('-');
            if rest.is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t'])) {
                return Ok(line);
            }
            if line < from && source.kind(line) == LineKind::Content {
                break;
            }
        }
        Err(unclear(from))
    }

    /// Refuses keys over several lines, and those below their question mark.
    fn check_key(&self, key: &Node) -> Result<(), Doubt> {
        let source = &self.text.source;
        let above = (0..key.line).rev().find(|line| source.kind(*line) == LineKind::Content);
        let has_only_question = |line: usize| {
            let rest = source.line(line).trim_start_matches([' ', '\t', '-']).strip_prefix('?');
            // a line of a text can start with one too, but has other words behind it
            let is_property = |word: &str| word.starts_with(['&', '!']);
            rest.is_some_and(|rest| rest.split('#').take(1).flat_map(str::split_whitespace).all(is_property))
        };
        if key.line != key.last_line || above.is_some_and(has_only_question) {
            return Err(no_word(source, key));
        }
        Ok(())
    }

    /// Gives every line to one entry.
    fn lines(&mut self) -> Result<(), Doubt> {
        let source = &self.text.source;
        let is_free = |line: usize| matches!(source.kind(line), LineKind::Blank | LineKind::Comment);
        let nexts = self.starts.iter().skip(1).map(|start| start.line);
        let nexts: Vec<usize> = nexts.chain([source.lines.len()]).collect();
        let mut at = 0;
        let mut before: Option<(Place, usize)> = None;
        for (start, next) in std::mem::take(&mut self.starts).into_iter().zip(nexts) {
            let is_start = self.names.name(start.place) == Some(&Name::Start);
            // such as `---`
            let mark = (at..start.line).find(|line| !is_free(*line));
            let mark = mark.or(is_start.then_some(start.line));
            let top = match mark {
                Some(first) => first,
                None if start.has_comments => self.top_of_comments(start.line, at),
                None => start.line,
            };
            // comments at the end of a block belong to the entry above them
            if let Some((place, first)) = before {
                at += self.comments_behind(at, top, start.has_comments);
                self.tables
                    .lines
                    .insert(place, source.lines.get(first..at).ok_or_else(|| unclear(at))?);
            }
            let last = (start.line..next)
                .rev()
                .find(|line| source.kind(*line) == LineKind::Content);
            let least = if start.line < next { start.line + 1 } else { start.line };
            let end = if is_start {
                next
            } else {
                last.map_or(least, |last| last + 1).max(least)
            };
            let (above, lines) = (source.lines.get(at..top), source.lines.get(top..end));
            let (Some(above), Some(lines)) = (above, lines) else {
                return Err(unclear(start.line));
            };
            let is_new = self.tables.lines.insert(start.place, lines).is_none();
            self.tables.above.insert(start.place, above);
            self.tables.order.push(start.place);
            if !is_new {
                return Err(unclear(start.line));
            }
            if let Some((node, data)) = start.piece {
                self.items(node, data, start.place, end)?;
            }
            before = Some((start.place, top));
            at = end;
        }
        Ok(())
    }

    /// Counts the comments from line `at` on that stand directly below an entry, not further left than its last line, and that
    /// an empty line or their column divides from what comes below them in line `next`.
    fn comments_behind(&self, at: usize, next: usize, has_next: bool) -> usize {
        let source = &self.text.source;
        let above = at.checked_sub(1).map_or(0, |line| indentation(source.line(line)));
        let is_own = |line: &usize| source.kind(*line) == LineKind::Comment && indentation(source.line(*line)) >= above;
        let end = at + (at..next).take_while(is_own).count();
        let is_apart = if end < next {
            source.kind(end) == LineKind::Blank
        } else {
            has_next && (at..end).all(|line| indentation(source.line(line)) > indentation(source.line(next)))
        };
        if is_apart { end - at } else { 0 }
    }
}

fn unclear(line: usize) -> Doubt {
    Doubt::new(format!("the entry in line {} is not clear", line + 1))
}

fn is_open_map(node: &Node) -> bool {
    let is_usual = node.tag.as_deref().is_none_or(|tag| tag == "tag:yaml.org,2002:map");
    node.is_block && is_usual && matches!(&node.content, Content::Map(children) if !children.is_empty())
}

fn indentation(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}
