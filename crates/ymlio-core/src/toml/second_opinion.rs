//! Reads the text again with a parser from other people, and finds out with code of its own which value is where.

use super::Origin;
use super::scalar::type_of;
use crate::problem::{Problem, Result};
use crate::second_opinion::SecondOpinion;
use crate::tree::{Kind, NodeId, Tree};
use std::collections::HashMap;
use toml_parser::decoder::ScalarKind;
use toml_parser::parser::{Event, EventKind, parse_document};
use toml_parser::{ParseError, Source, Span};

/// A value with the keys and numbers that lead to it, its type and its text.
type Place = (String, &'static str, String);

pub(crate) fn compare(tree: &Tree) -> Result<SecondOpinion> {
    let theirs = match read(tree.text()) {
        Ok(places) => places,
        Err(problem) => return Ok(SecondOpinion::Refused(problem.description().to_string())),
    };
    let mut ours = Vec::new();
    if let Some(root) = tree.first_root() {
        add_places(tree, root, String::new(), &mut ours);
    }
    let sorted = |mut places: Vec<Place>| {
        places.sort_unstable();
        places
    };
    if sorted(ours) == sorted(theirs) {
        return Ok(SecondOpinion::Agrees);
    }
    let hint = "nothing was written, write this place in a simpler way or report it";
    Err(Problem::new(
        "second-opinion",
        "a second parser reads this file differently",
        hint,
    ))
}

/// The other parser keeps the line breaks of Windows. Then `\\r\\n` as an escape has to look the same on both sides.
fn with_simple_breaks(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn with_key(path: &str, key: &str) -> String {
    format!("{path}\0k{}:{key}", key.len())
}

fn with_index(path: &str, index: usize) -> String {
    format!("{path}\0i{index}")
}

fn add_places(tree: &Tree, id: NodeId, path: String, places: &mut Vec<Place>) {
    let origin = tree.origin(id);
    match tree.node(id).kind {
        Kind::Map => {
            for (key, value) in tree.entries(id) {
                add_places(tree, value, with_key(&path, &tree.value(key)), places);
            }
        }
        Kind::List => {
            for (index, item) in tree.children(id).enumerate() {
                add_places(tree, item, with_index(&path, index), places);
            }
        }
        Kind::Scalar | Kind::Alias => {
            let name = type_of(tree.raw(tree.node(id).span)).map_or("", |found| found.name());
            places.push((path, name, with_simple_breaks(&tree.value(id))));
            return;
        }
    }
    // a table that is only a part of a longer name has no line of its own
    if matches!(origin, Some(Origin::Header | Origin::Inline)) && tree.parent(id).is_some() {
        places.push((path, "", String::new()));
    }
}

/// Brackets that are open.
struct Open {
    path: String,
    /// The number of the next item, `None` in a map.
    next: Option<usize>,
}

#[derive(Default)]
struct Reader {
    places: Vec<Place>,
    /// The header above.
    table: String,
    /// The keys of the header or the line that is being read.
    keys: Vec<String>,
    open: Vec<Open>,
    /// How many items each `[[list]]` has so far.
    lists: HashMap<String, usize>,
}

fn read(text: &str) -> std::result::Result<Vec<Place>, ParseError> {
    let source = Source::new(text);
    let tokens = source.lex().into_vec();
    let mut problem: Option<ParseError> = None;
    let mut events: Vec<Event> = Vec::new();
    parse_document(&tokens, &mut |event| events.push(event), &mut problem);
    let mut reader = Reader::default();
    for event in events {
        let raw = |span: Span| text.get(span.start()..span.end()).unwrap_or_default();
        match event.kind() {
            EventKind::SimpleKey => {
                let mut key = std::borrow::Cow::Borrowed("");
                if let Some(found) = source.get(event) {
                    found.decode_key(&mut key, &mut problem);
                }
                reader.keys.push(key.into_owned());
            }
            EventKind::StdTableClose => reader.header(false),
            EventKind::ArrayTableClose => reader.header(true),
            EventKind::InlineTableOpen | EventKind::ArrayOpen => {
                let path = reader.path();
                reader.places.push((path.clone(), "", String::new()));
                let next = (event.kind() == EventKind::ArrayOpen).then_some(0);
                reader.open.push(Open { path, next });
            }
            EventKind::InlineTableClose | EventKind::ArrayClose => drop(reader.open.pop()),
            EventKind::Scalar => {
                let mut value = std::borrow::Cow::Borrowed("");
                let found = source
                    .get(event)
                    .map(|found| found.decode_scalar(&mut value, &mut problem));
                let (name, value) = match found {
                    Some(ScalarKind::String) => ("a text", with_simple_breaks(&value)),
                    Some(ScalarKind::Boolean(_)) => ("true or false", raw(event.span()).into()),
                    Some(ScalarKind::Integer(_)) => ("a whole number", raw(event.span()).into()),
                    Some(ScalarKind::Float) => ("a number with a fraction", raw(event.span()).into()),
                    Some(ScalarKind::DateTime) => ("a date or a time", raw(event.span()).into()),
                    None => ("", String::new()),
                };
                let path = reader.path();
                reader.places.push((path, name, value));
            }
            _ => {}
        }
    }
    problem.map_or(Ok(reader.places), Err)
}

impl Reader {
    /// The place of the value that comes next.
    fn path(&mut self) -> String {
        let start = match self.open.last_mut() {
            Some(Open { path, next: Some(next) }) => {
                *next += 1;
                return with_index(path, *next - 1);
            }
            Some(Open { path, .. }) => path,
            None => &self.table,
        };
        let keys = std::mem::take(&mut self.keys);
        keys.iter().fold(start.clone(), |path, key| with_key(&path, key))
    }

    /// A header means the last item of each list on its way.
    fn header(&mut self, is_item: bool) {
        let keys = std::mem::take(&mut self.keys);
        let mut path = String::new();
        for (number, key) in keys.iter().enumerate() {
            path = with_key(&path, key);
            let is_last = number + 1 == keys.len();
            if is_last && is_item {
                *self.lists.entry(path.clone()).or_default() += 1;
            }
            if let Some(count) = self.lists.get(&path).filter(|_| !is_last || is_item) {
                path = with_index(&path, count - 1);
            }
        }
        self.places.push((path.clone(), "", String::new()));
        self.table = path;
    }
}
