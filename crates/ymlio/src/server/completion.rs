//! The keys and the words that fit at the cursor, also in a text that cannot be read yet.

use super::findings::Shown;
use super::schemas::Schemas;
use crate::commands::wanted::{About, Texts, kinds};
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use ymlio_core::json::string;
use ymlio_core::reader::read;
use ymlio_core::schema::{WantedKey, can_have_more};
use ymlio_core::text::line_start;
use ymlio_core::{Kind, Language, NodeId, Tree, parse};

/// Stands at the cursor while the text is read. Nothing is said about such a word, because only another program knows its value.
const MARK: &str = "${the-cursor}";

/// The word at the cursor and what it can be.
#[derive(Debug, PartialEq, Eq)]
struct Spot {
    word: Range<usize>,
    /// The word with its quotes.
    quoted: Range<usize>,
    form: Form,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// A key without its colon, or an item of a list.
    Start,
    /// A key before a colon.
    Key,
    Value,
    /// An item in brackets, and whether they are closed.
    Item(bool),
}

/// The items for the editor. `is_after_blank` if a blank was typed and nobody has asked.
pub(super) fn offers(shown: &Shown, at: usize, is_after_blank: bool, schemas: &Schemas) -> Vec<String> {
    let text = shown.text;
    let is_indenting = || {
        let before = text.get(line_start(text, at)..at);
        is_after_blank && before.is_some_and(|before| before.trim().is_empty())
    };
    let is_yaml = matches!(shown.language, Language::Yaml(json) if !json.is_named());
    let Some(spot) = spot(text, at).filter(|_| is_yaml && !is_indenting()) else {
        return Vec::new();
    };
    let range = shown.places.range(spot.word.clone());
    let line_end = at
        + text
            .get(at..)
            .and_then(|rest| rest.find(['\n', '\r']))
            .unwrap_or(text.len() - at);
    let with = |mark: &str, end: &str| {
        let part = |range: Range<usize>| text.get(range).unwrap_or_default();
        let (before, behind) = (part(0..spot.quoted.start), part(spot.quoted.end..line_end));
        [before, mark, behind, end, part(line_end..text.len())].concat()
    };
    let place = spot.quoted.start;
    let keys = match spot.form {
        Form::Start => keys(&with(&format!("{MARK}: "), ""), place, shown.uri, schemas),
        Form::Key => keys(&with(MARK, ""), place, shown.uri, schemas),
        _ => Vec::new(),
    };
    let is_new = spot.form == Form::Start;
    let words = match spot.form {
        Form::Key => Vec::new(),
        Form::Item(true) => words(&with(&format!("\"{MARK}\""), ""), place, shown.uri, schemas),
        Form::Item(false) => words(&with(&format!("\"{MARK}\""), "]"), place, shown.uri, schemas),
        Form::Start | Form::Value => words(&with(MARK, ""), place, shown.uri, schemas),
    };
    // where a map fits, only the names of the file fit as well, such as a volume of Compose
    let words = words
        .into_iter()
        .filter(|(_, is_of_file)| keys.is_empty() || *is_of_file);
    let words: Vec<String> = words.map(|(word, _)| word).collect();
    let is_quoted = spot.quoted != spot.word;
    let of_words = words.iter().enumerate();
    let of_words = of_words.map(|(rank, word)| word_offer(rank, word, is_quoted, &range));
    let of_keys = keys.iter().zip(words.len()..);
    let of_keys = of_keys.map(|((key, about), rank)| key_offer(rank, key, about, is_new, &range));
    of_words.chain(of_keys).collect()
}

fn key_offer(rank: usize, key: &WantedKey, about: &About, is_new: bool, range: &str) -> String {
    let is_collection = !key.kinds.is_empty() && key.kinds.iter().all(|kind| matches!(*kind, "a map" | "a list"));
    let end = match (is_new, is_collection) {
        (false, _) => "",
        (true, true) => ":",
        (true, false) => ": ",
    };
    let new = string(&format!("{}{end}", key.name));
    let (name, detail) = (string(&key.name), string(&kinds(key)));
    let about = about.shown(&[]);
    let about = (!about.is_empty()).then(|| format!(r#","documentation":{}"#, string(&about)));
    let about = about.unwrap_or_default();
    format!(
        r#"{{"label":{name},"kind":10,"detail":{detail}{about},"sortText":"{rank:04}","textEdit":{{"range":{range},"newText":{new}}}}}"#
    )
}

fn word_offer(rank: usize, word: &str, is_quoted: bool, range: &str) -> String {
    let is_switch = matches!(word, "true" | "false");
    let new = if !is_quoted && !is_switch && read(word).needs_quotes() {
        string(word)
    } else {
        word.to_string()
    };
    let (label, new) = (string(word), string(&new));
    format!(
        r#"{{"label":{label},"kind":12,"sortText":"{rank:04}","filterText":{label},"textEdit":{{"range":{range},"newText":{new}}}}}"#
    )
}

/// The keys that the map at the cursor does not have.
fn keys(text: &str, place: usize, uri: &str, schemas: &Schemas) -> Vec<(WantedKey, About)> {
    let tree = parse(text);
    let find = || {
        let own = marked(&tree, place)?;
        let map = tree.parent(own).filter(|map| tree.node(*map).kind == Kind::Map)?;
        if tree.entries(map).all(|(key, _)| key != own) || can_have_more(&tree, map) {
            return None;
        }
        let (schema, wanted) = schemas.wanted(uri, &tree, map)?;
        let names: HashSet<_> = tree.entries(map).map(|(key, _)| tree.value(key)).collect();
        let mut texts = Texts::of(schema);
        let keys = wanted.keys.into_iter().filter(|key| !names.contains(key.name.as_str()));
        let keys = keys
            .map(|key| (texts.about(&key), key))
            .map(|(about, key)| (key, about));
        let of_file = schemas.names_at(uri, &tree, own).into_iter();
        let of_file = of_file.filter(|name| !names.contains(name.as_str())).map(|name| {
            let key = WantedKey {
                name,
                ..WantedKey::default()
            };
            (key, About::default())
        });
        Some(keys.filter(|(_, about)| !about.is_unusual).chain(of_file).collect())
    };
    find().unwrap_or_default()
}

/// What the value at the cursor can be, and whether it is a name of the file. In a list, without what is there.
fn words(text: &str, place: usize, uri: &str, schemas: &Schemas) -> Vec<(String, bool)> {
    let tree = parse(text);
    let Some(own) = marked(&tree, place) else {
        return Vec::new();
    };
    let of_file = schemas.names_at(uri, &tree, own).into_iter();
    let mut words: Vec<(String, bool)> = of_file.map(|name| (name, true)).collect();
    if let Some((schema, wanted)) = schemas.wanted(uri, &tree, own) {
        let of_schema = if wanted.words.is_empty() {
            let about = wanted.key.map(|key| Texts::of(schema).about(&key)).unwrap_or_default();
            about.words.into_iter().map(String::from).collect()
        } else {
            wanted.words
        };
        words.extend(of_schema.into_iter().map(|word| (word, false)));
    }
    let list = tree.parent(own).filter(|around| tree.node(*around).kind == Kind::List);
    let others: HashSet<_> = list
        .into_iter()
        .flat_map(|list| tree.children(list))
        .map(|item| tree.value(item))
        .collect();
    words.retain(|(word, _)| !others.contains(word.as_str()));
    words
}

/// The marked word. `None` if a mistake in the text makes its place unsure.
fn marked(tree: &Tree, place: usize) -> Option<NodeId> {
    let roots = tree.documents().iter().filter_map(|document| document.root);
    let mut nodes = roots.flat_map(|root| tree.below(root));
    let is_mark = |id: &NodeId| tree.node(*id).span.start as usize == place && tree.value(*id) == MARK;
    let found = nodes.find(is_mark)?;
    let line = tree.line(tree.node(found).span.start);
    let is_wrong = tree
        .problems()
        .iter()
        .any(|problem| problem.place.is_some_and(|place| place.line == line));
    let is_sure = || !is_wrong && is_where_it_looks(tree, found, place);
    (tree.problems().is_empty() || is_sure()).then_some(found)
}

/// True if the keys and items around the marked word are on the lines above it that are further left, and on no other ones.
fn is_where_it_looks(tree: &Tree, found: NodeId, place: usize) -> bool {
    let text = tree.text();
    let line_of = |id: NodeId| line_start(text, tree.node(id).outer_start as usize);
    let own = line_start(text, place);
    let mut lines = BTreeSet::new();
    let mut inner = found;
    while let Some(around) = tree.parent(inner) {
        let key = tree
            .entries(around)
            .find(|(key, value)| *value == inner || *key == inner);
        lines.insert(line_of(key.map_or(inner, |(key, _)| key)));
        inner = around;
    }
    lines.remove(&own);
    let mut looks = BTreeSet::new();
    let mut least = text.get(own..).and_then(column);
    for (line, content) in lines_above(text, own) {
        if content.starts_with("---") {
            break;
        }
        let Some((column, is_item)) = column(content) else {
            continue;
        };
        let Some((other, other_is_item)) = least else {
            return false;
        };
        // the dash of an item can stand right below its key
        if column < other || column == other && other_is_item && !is_item {
            looks.insert(line);
            least = Some((column, is_item));
        }
    }
    lines == looks
}

/// From the bottom to the top, each with its start.
fn lines_above(text: &str, start: usize) -> impl Iterator<Item = (usize, &str)> {
    let above = text.get(..start).unwrap_or_default().split_inclusive('\n').rev();
    above.scan(start, |at, line| {
        *at -= line.len();
        Some((*at, line))
    })
}

/// Where the content of a line starts, and whether it is an item. `None` for a comment, an action of a template and an empty line.
fn column(line: &str) -> Option<(usize, bool)> {
    let line = line.lines().next()?;
    let content = line.trim_start_matches(' ');
    let is_other = content.trim().is_empty() || ["#", "{{", "{%"].iter().any(|start| content.starts_with(start));
    (!is_other).then(|| (line.len() - content.len(), content.starts_with("- ") || content == "-"))
}

/// The word at the cursor. `None` in a comment, and where something else than one word is written.
fn spot(text: &str, at: usize) -> Option<Spot> {
    let start = line_start(text, at);
    let line = text.get(start..)?.split(['\n', '\r']).next()?;
    let cursor = at - start;
    let blanks = |from: usize| {
        line.get(from..)
            .map_or(0, |rest| rest.len() - rest.trim_start_matches(' ').len())
    };
    let mut first = blanks(0);
    while line.get(first..)?.starts_with("- ") {
        first += 2 + blanks(first + 2);
    }
    let spot = |word: Range<usize>, form| Spot {
        word: start + word.start..start + word.end,
        quoted: start + word.start..start + word.end,
        form,
    };
    let content = line.get(first..)?;
    if content.trim().is_empty() {
        return Some(spot(cursor..cursor, Form::Start));
    }
    let content = content.split(" #").next().unwrap_or(content).trim_end();
    if cursor < first {
        return None;
    }
    let colon = content.find(": ").or(content.strip_suffix(':').map(str::len));
    let Some(colon) = colon.map(|colon| first + colon) else {
        let end = first + content.len();
        let is_flow = content.starts_with('[');
        return match is_flow {
            true => item(line, first, cursor).map(|(word, is_closed)| spot(word, Form::Item(is_closed))),
            false => (is_word(content) && cursor <= end).then(|| spot(first..end, Form::Start)),
        };
    };
    if cursor <= colon {
        return is_word(line.get(first..colon)?).then(|| spot(first..colon, Form::Key));
    }
    let value = colon + 1 + blanks(colon + 1);
    let rest = line.get(value..)?;
    if rest.is_empty() || rest.starts_with('#') {
        return (cursor > colon + 1).then(|| spot(cursor..cursor, Form::Value));
    }
    if cursor < value {
        return None;
    }
    match rest.chars().next()? {
        '[' => item(line, value, cursor).map(|(word, is_closed)| spot(word, Form::Item(is_closed))),
        quote @ ('"' | '\'') => {
            let inside = rest.get(1..)?;
            let length = inside.find(quote);
            let end = value + 1 + length.unwrap_or(inside.len());
            let is_inside = (value + 1..=end).contains(&cursor);
            is_inside.then(|| Spot {
                quoted: start + value..start + end + usize::from(length.is_some()),
                ..spot(value + 1..end, Form::Value)
            })
        }
        '{' | '&' | '!' | '*' | '|' | '>' | '%' | '@' | '`' => None,
        _ => {
            let end = first + content.len();
            (cursor <= end).then(|| spot(value..end, Form::Value))
        }
    }
}

/// The item at the cursor in a list with brackets that starts at `open`, and whether the list is closed on its line.
fn item(line: &str, open: usize, cursor: usize) -> Option<(Range<usize>, bool)> {
    let before = line.get(open + 1..cursor)?;
    if before.contains(['[', '{', ']', '"', '\'', '#']) {
        return None;
    }
    let own = before.rsplit(',').next()?;
    let first = cursor - own.trim_start_matches(' ').len();
    let behind = line.get(cursor..)?;
    let length = behind.find([',', ']', ' ']).unwrap_or(behind.len());
    let is_closed = behind.contains(']');
    let word = first..cursor + length;
    let is_one = word.is_empty() || is_word(line.get(word.clone())?);
    is_one.then_some((word, is_closed))
}

fn is_word(text: &str) -> bool {
    let is_sign = |letter: char| letter.is_alphanumeric() || matches!(letter, '_' | '-' | '.' | '/' | '$');
    text.chars().all(is_sign) && !text.starts_with('-')
}
