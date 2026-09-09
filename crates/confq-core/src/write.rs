//! Writes scalars and flow collections.

use crate::editor::comma_after;
use crate::entries::Places;
use crate::json;
use crate::lines::{is_first_on_line, is_mark, lines, move_right, spaces, without_break};
use crate::parser::template::has_marks;
use crate::parser::{LONGEST_KEY, Options, Templates, parse, parse_json_value, parse_with, without_actions};
use crate::reader::{Meaning, read};
use crate::text::excerpt;
use crate::tree::{Kind, NodeId, Style, Syntax, Tree, Visit};
use crate::value::expand_tag;
use std::borrow::Cow;
use std::fmt::Write as _;

/// Deeper values get one line, because their indentation would explode.
const DEEPEST_IN_LINES: usize = 100;

/// The position of an unquoted word.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Spot {
    /// After a colon or a dash.
    Value,
    /// Before a colon.
    Key,
    /// In brackets or braces.
    Brackets,
}

pub(crate) fn parse_plain(text: &str) -> Tree<'_> {
    let options = Options {
        templates: Templates::Never,
        ..Options::default()
    };
    parse_with(text, options)
}

/// A value for a file, or one that was taken out of it. In a JSON file it can have comments with `//`.
pub(crate) fn parse_value(text: &str, syntax: Syntax) -> Tree<'_> {
    if syntax.is_json()
        && let Some(tree) = parse_json_value(text)
    {
        return tree;
    }
    parse_plain(text)
}

/// True if every program reads the unquoted text as the same text.
pub(crate) fn can_be_plain(text: &str, spot: Spot) -> bool {
    let is_refused = spot == Spot::Brackets && is_refused_in_brackets(text);
    let looks_like_mark = text.ends_with(':') || text.starts_with('?') || is_mark(text) || is_refused;
    // some programs refuse a tab in an unquoted word
    if text.is_empty() || text.contains(['\n', '\r', '\t']) || looks_like_mark || read(text).needs_quotes() {
        return false;
    }
    let is_simple = |byte: u8| byte.is_ascii_alphanumeric() || b"_/.".contains(&byte);
    if text.bytes().all(|byte| is_simple(byte) || byte == b'-') && text.bytes().next().is_some_and(is_simple) {
        return true;
    }
    let written = match spot {
        Spot::Value => format!("- {text}\n"),
        Spot::Key => format!("{text}: 1\n"),
        Spot::Brackets => format!("[{text}, {text}: {text}]"),
    };
    let tree = parse_plain(&written);
    let Some(root) = tree.first_root() else {
        return false;
    };
    let is_same =
        |id: NodeId| tree.node(id).style == Style::Plain && tree.value(id) == text && tree.node(id).tag.is_none();
    let leaves = tree.below(root).filter(|id| !tree.node(*id).is_collection());
    let (expected, first) = match spot {
        Spot::Value => (1, 1),
        Spot::Key => (2, 1),
        Spot::Brackets => (3, 3),
    };
    let leaves: Vec<_> = leaves.collect();
    tree.problems().is_empty()
        && tree.comments().next().is_none()
        && tree.documents().len() == 1
        && leaves.len() == expected
        && leaves
            .iter()
            .take(first)
            .all(|id| is_same(*id) && tree.node(*id).kind == Kind::Scalar)
}

pub(crate) fn single_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

pub(crate) fn double_quoted(text: &str) -> String {
    let mut written = String::with_capacity(text.len() + 2);
    written.push('"');
    push_escaped(&mut written, text);
    written.push('"');
    written
}

/// Characters that some programs refuse or read as a line break unless they are escaped.
pub(crate) fn is_unsafe(character: char) -> bool {
    let is_control = character.is_control() && !matches!(character, '\t' | '\n' | '\r');
    is_control
        || matches!(
            character,
            '\u{2028}' | '\u{2029}' | '\u{FEFF}' | '\u{FFFE}' | '\u{FFFF}'
        )
}

fn push_escaped(written: &mut String, text: &str) {
    for character in text.chars() {
        // writing to a String cannot fail
        let _ = match character {
            '"' => write!(written, "\\\""),
            '\\' => write!(written, "\\\\"),
            '\n' => write!(written, "\\n"),
            '\r' => write!(written, "\\r"),
            '\t' => write!(written, "\\t"),
            '\0' => write!(written, "\\0"),
            character if is_unsafe(character) => match u32::from(character) {
                code @ ..=0xFF => write!(written, "\\x{code:02X}"),
                code => write!(written, "\\u{code:04X}"),
            },
            character => write!(written, "{character}"),
        };
    }
}

pub(crate) fn quoted_if_needed(text: &str, spot: Spot) -> String {
    if can_be_plain(text, spot) {
        text.to_string()
    } else {
        double_quoted(text)
    }
}

/// Writes block text after `|`.
pub(crate) fn literal(text: &str) -> String {
    if text.is_empty() {
        return "\"\"".into();
    }
    let number = if text.starts_with(|first: char| first.is_whitespace()) {
        "2"
    } else {
        ""
    };
    let ending = ending_of(text);
    let last_break = if text.ends_with('\n') { "" } else { "\n" };
    format!("|{number}{ending}\n{}{last_break}", move_right(text, 2, true))
}

/// The indicator after `|` that keeps the line breaks at the end.
pub(crate) fn ending_of(text: &str) -> &'static str {
    let without = text.trim_end_matches('\n');
    match text.len() - without.len() {
        0 => "-",
        1 if !without.is_empty() => "",
        _ => "+",
    }
}

/// For text over several lines that `|` cannot hold.
pub(crate) fn double_quoted_lines(text: &str) -> String {
    let mut written = String::from("\"");
    let mut rest = text;
    while !rest.is_empty() {
        let (line, after) = rest.split_at(rest.find('\n').map_or(rest.len(), |place| place + 1));
        if rest.len() < text.len() {
            written.push_str("\\\n  ");
            if line.starts_with([' ', '\t']) {
                written.push('\\');
            }
        }
        push_escaped(&mut written, line);
        rest = after;
    }
    written.push_str("\"\n");
    written
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Braces {
    Yaml,
    /// Every number has to be one of JSON, so 0x1F becomes 31.
    Json,
    /// JSON in a file that is read as YAML, where a number such as 0644 stays as it was given.
    JsonInYaml,
    /// Each text has double quotes, and each entry its own line with this indentation, unless all are on one line.
    Kyaml(Option<usize>),
}

impl Braces {
    /// How the file writes a new value in this map or list, `None` for a value that is the whole document.
    pub(crate) fn of(places: &Places, around: Option<NodeId>) -> Braces {
        let root = around.and_then(|id| places.root(places.node(id).document as usize));
        match around.zip(root) {
            _ if places.tree.is_json() => Braces::Json,
            _ if is_json(places) => Braces::JsonInYaml,
            Some((around, root)) if is_kyaml(places, root) => Braces::Kyaml(kyaml_step(places, root, around)),
            _ => Braces::Yaml,
        }
    }

    pub(crate) fn is_json(self) -> bool {
        matches!(self, Braces::Json | Braces::JsonInYaml)
    }
}

/// The indentation of a new entry, `None` if the map or the list that gets it is on one line.
fn kyaml_step(places: &Places, root: NodeId, around: NodeId) -> Option<usize> {
    let is_filled = places.node(around).first.is_some();
    let filled = places.node(if is_filled { around } else { root });
    let raw = places.tree.raw(filled.span);
    // new lines with spaces would be crooked below tabs
    let has_lines = raw.contains(['\n', '\r']) && !raw.contains("\n\t");
    let first = places.start(places.node(root).first?);
    let has_own_line = is_first_on_line(places.text, first) && places.column(first) > 0;
    has_lines.then(|| if has_own_line { places.column(first) } else { 2 })
}

/// One map in braces with a comma behind its last entry and double quotes around each text, as kubectl prints it.
fn is_kyaml(places: &Places, root: NodeId) -> bool {
    let tree = places.tree;
    if !places.is_flow(root) || places.node(root).kind != Kind::Map {
        return false;
    }
    let last = places.entries(root).last().map(|last| places.end(last.value));
    let has_last_comma = last.is_some_and(|end| comma_after(places, end, places.end(root)).is_some());
    let collections = tree.below(root).filter(|id| places.node(*id).is_collection());
    let values = collections.flat_map(|id| {
        let step = if places.node(id).kind == Kind::Map { 2 } else { 1 };
        tree.children(id).skip(step - 1).step_by(step)
    });
    let mut texts = values.filter(|id| is_quoted_in_kyaml(tree, *id)).peekable();
    has_last_comma && texts.peek().is_some() && texts.all(|id| places.node(id).style == Style::Double)
}

/// Not for a word such as `no`, which stays as it was typed.
fn is_quoted_in_kyaml(tree: &Tree, id: NodeId) -> bool {
    let node = tree.node(id);
    let is_text = node.kind == Kind::Scalar && node.tag.is_none() && tree.is_tagged(id, "str");
    is_text && !node.has_action && !(node.is_plain() && tree.reading(id).needs_quotes())
}

/// A map or a list whose end is not written yet.
struct Open {
    kind: Kind,
    /// The number of children written so far.
    count: usize,
    /// Each entry has its own line.
    has_lines: bool,
    /// The column of these lines, or else of the ones around it.
    column: usize,
}

/// Writes a whole value, on one line except for KYAML. `None` if that would change it.
pub(crate) fn in_braces(tree: &Tree, root: NodeId, braces: Braces) -> Option<String> {
    let mut written = String::new();
    let mut open: Vec<Open> = Vec::new();
    let is_kyaml = matches!(braces, Braces::Kyaml(_));
    let column_of = |open: &[Open]| open.last().map_or(0, |around| around.column);
    for visit in tree.walk(root) {
        let id = match visit {
            Visit::Enter(id) => id,
            Visit::Leave(id) => {
                if open.pop().is_some_and(|closed| closed.has_lines) {
                    written.push_str(",\n");
                    written.push_str(&spaces(column_of(&open)));
                }
                written.push(if tree.node(id).kind == Kind::Map { '}' } else { ']' });
                continue;
            }
        };
        let mut is_key = false;
        if let Some(around) = open.last_mut() {
            is_key = around.kind == Kind::Map && around.count.is_multiple_of(2);
            let separator = match (around.kind, around.count) {
                (_, 0) => "",
                (Kind::Map, count) if count % 2 == 1 => ": ",
                _ => ", ",
            };
            if separator == ": " && written.ends_with(|last: char| !matches!(last, '"' | '\'' | '}' | ']')) {
                // the colon would become part of the alias name
                let word = written.rfind([' ', '{', ',']).map_or(0, |place| place + 1);
                if written.get(word..).is_some_and(|word| word.starts_with('*')) {
                    written.push(' ');
                }
            }
            if around.has_lines && separator != ": " {
                written.push_str(separator.trim_end());
                written.push('\n');
                written.push_str(&spaces(around.column));
            } else {
                written.push_str(separator);
            }
            if is_key && !braces.is_json() && tree.node(id).outer().len() > LONGEST_KEY {
                // other programs read such a key only after a question mark
                written.push_str("? ");
            }
            around.count += 1;
        }
        let node = tree.node(id);
        if is_kyaml && is_key && node.is_collection() {
            // also a `{{ name }}`, which is a map as a key
            return None;
        }
        if braces.is_json() {
            if node.anchor.is_some() || node.tag.is_some() || is_key && !tree.is_tagged(id, "str") {
                return None;
            }
        } else {
            let anchor = node.anchor.map(|anchor| Cow::Borrowed(tree.raw(anchor)));
            for property in [anchor, written_tag(tree, id)].into_iter().flatten() {
                written.push_str(&property);
                written.push(' ');
            }
        }
        match node.kind {
            Kind::Map | Kind::List => {
                // a list of maps opens and closes on the lines of its maps
                let is_joined =
                    node.kind == Kind::List && tree.children(id).all(|item| tree.node(item).is_collection());
                let step = match braces {
                    Braces::Kyaml(Some(_)) if open.len() >= DEEPEST_IN_LINES => {
                        return in_braces(tree, root, Braces::Kyaml(None));
                    }
                    Braces::Kyaml(step) if node.first.is_some() && !is_joined => step,
                    _ => None,
                };
                open.push(Open {
                    kind: node.kind,
                    count: 0,
                    has_lines: step.is_some(),
                    column: column_of(&open) + step.unwrap_or(0),
                });
                if node.kind == Kind::Map && written.ends_with('{') {
                    // two braces would start a template action
                    written.push(' ');
                }
                written.push(if node.kind == Kind::Map { '{' } else { '[' });
            }
            Kind::Alias if braces.is_json() => return None,
            Kind::Alias => written.push_str(tree.raw(node.span)),
            Kind::Scalar if braces == Braces::Json => {
                written.push_str(&json_scalar(tree, id).or_else(|| number_as_json(tree, id))?);
            }
            Kind::Scalar if braces == Braces::JsonInYaml => written.push_str(&json_scalar(tree, id)?),
            Kind::Scalar if is_kyaml && !is_key && is_quoted_in_kyaml(tree, id) => {
                written.push_str(&double_quoted(&tree.value(id)));
            }
            Kind::Scalar => written.push_str(&flow_scalar(tree, id)),
        }
    }
    Some(written)
}

/// Means the same in a text without `%TAG` lines.
pub(crate) fn written_tag<'t>(tree: &Tree<'t>, id: NodeId) -> Option<Cow<'t, str>> {
    let raw = tree.raw(tree.node(id).tag?);
    let tag = tree.explicit_tag(id);
    Some(
        match tag.filter(|tag| !raw.starts_with("!<") && !is_known_handle(raw, tag)) {
            Some(tag) => Cow::Owned(independent_tag(&tag)),
            None => Cow::Borrowed(raw),
        },
    )
}

fn flow_scalar(tree: &Tree, id: NodeId) -> String {
    let node = tree.node(id);
    let raw = tree.raw(node.span);
    let is_one_line = !raw.contains(['\n', '\r']);
    match node.style {
        Style::Empty if node.tag.is_some() => String::new(),
        Style::Empty => "null".into(),
        Style::Single | Style::Double if is_one_line => raw.into(),
        Style::Plain if is_one_line && is_refused_in_brackets(raw) => double_quoted(raw),
        Style::Plain if is_one_line && stays_plain_in_brackets(raw) => raw.into(),
        _ => double_quoted(&tree.value(id)),
    }
}

/// Valid words that libyaml or PyYAML cannot read in brackets, such as a URL with a question mark.
pub(crate) fn is_refused_in_brackets(word: &str) -> bool {
    word.starts_with(':') || word.contains('?')
}

/// Only about syntax, not about the meaning of the word.
fn stays_plain_in_brackets(word: &str) -> bool {
    if word
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"_/.+~<=".contains(&byte))
    {
        return true;
    }
    let written = format!("[{word}, {word}: {word}]");
    let tree = parse_plain(&written);
    let root = tree.first_root();
    let is_word = |id: &NodeId| tree.node(*id).style == Style::Plain && tree.raw(tree.node(*id).span) == word;
    tree.problems().is_empty() && root.is_some_and(|root| tree.below(root).filter(is_word).count() == 3)
}

/// True if the tag works without a `%TAG` line.
fn is_known_handle(raw: &str, tag: &str) -> bool {
    expand_tag(raw, &[]).as_deref() == Some(tag)
}

pub(crate) fn independent_tag(tag: &str) -> String {
    let (start, name, only_here, end): (_, _, &[u8], _) = match tag.strip_prefix('!') {
        Some(name) => ("!", name, b"", ""),
        None => ("!<", tag, b"!,[]", ">"),
    };
    let mut written = String::from(start);
    for byte in name.bytes() {
        let is_allowed = b"-_;/?:@&=+$.~*'()#".contains(&byte) || only_here.contains(&byte);
        if byte.is_ascii_alphanumeric() || is_allowed {
            written.push(char::from(byte));
        } else {
            // writing to a String cannot fail
            let _ = write!(written, "%{byte:02X}");
        }
    }
    written.push_str(end);
    written
}

/// In a JSON file new values have to be JSON too.
pub(crate) fn is_json(places: &Places) -> bool {
    places.tree.is_json() || places.is_like_json(|| is_json_in_yaml(places))
}

fn is_json_in_yaml(places: &Places) -> bool {
    let tree = places.tree;
    let Some(root) = places.root(0) else { return false };
    if !places.is_flow(root) || !places.comments.is_empty() || places.node(root).first.is_none() {
        return false;
    }
    let [document] = tree.documents() else { return false };
    let is_written_so = |id: NodeId| {
        let node = places.node(id);
        let is_quoted = |key: NodeId| places.node(key).kind != Kind::Scalar || places.node(key).style == Style::Double;
        match node.kind {
            Kind::Map | Kind::List => {
                let mut keys = tree.entries(id).map(|(key, _)| key);
                node.style == Style::Flow && !node.is_bare && keys.all(is_quoted)
            }
            Kind::Alias => false,
            Kind::Scalar if node.style == Style::Double => !tree.raw(node.span).contains('\n'),
            Kind::Scalar => json_scalar(tree, id).is_some_and(|text| text == tree.raw(node.span)),
        }
    };
    let has_property = |id: NodeId| places.node(id).anchor.is_some() || places.node(id).tag.is_some();
    if document.has_start_mark {
        return false;
    }
    if tree.below(root).all(|id| is_written_so(id) && !has_property(id)) {
        return true;
    }
    // a template of JSON, such as {"port": {{ port }}}
    has_marks(tree.text()) && {
        let plain = without_actions(tree.text());
        !has_marks(&plain) && is_json(&Places::new(&parse(&plain)))
    }
}

fn json_scalar(tree: &Tree, id: NodeId) -> Option<String> {
    let reading = tree.reading(id);
    if tree.node(id).tag.is_some() {
        return None;
    }
    let value = tree.value(id);
    Some(match reading.yaml12 {
        Meaning::Null => "null".into(),
        Meaning::Boolean(value) => value.to_string(),
        Meaning::Integer(_) | Meaning::Float(_) => return is_json_number(&value).then(|| value.into_owned()),
        _ => json::string_for_file(&value),
    })
}

/// The first number that is written in another way in JSON, as it is and as it becomes, and how many there are.
pub(crate) fn other_numbers(tree: &Tree, root: NodeId) -> Option<(String, String, usize)> {
    let is_plain = |id: &NodeId| tree.node(*id).is_plain() && !is_json_number(tree.raw(tree.node(*id).span));
    let numbers = tree.below(root).filter(is_plain);
    let mut found =
        numbers.filter_map(|id| Some((tree.raw(tree.node(id).span).to_string(), number_as_json(tree, id)?)));
    let (typed, written) = found.next()?;
    Some((typed, written, 1 + found.count()))
}

/// A number that JSON writes differently, such as 0x1F or .5, with all its digits.
fn number_as_json(tree: &Tree, id: NodeId) -> Option<String> {
    let value = tree.value(id);
    let is_number = matches!(tree.reading(id).yaml12, Meaning::Integer(_) | Meaning::Float(_));
    if !is_number || tree.node(id).tag.is_some() {
        return None;
    }
    if value.starts_with("0x") || value.starts_with("0o") {
        let Meaning::Integer(number) = tree.reading(id).yaml12 else {
            return None;
        };
        return Some(number?.to_string());
    }
    let (sign, digits) = match value.strip_prefix('-') {
        Some(digits) => ("-", digits),
        None => ("", value.strip_prefix('+').unwrap_or(&value)),
    };
    let digits = digits.trim_start_matches('0');
    let zero = if digits.starts_with(|first: char| first.is_ascii_digit()) {
        ""
    } else {
        "0"
    };
    let (number, exponent) = digits.split_at(digits.find(['e', 'E']).unwrap_or(digits.len()));
    let written = format!("{sign}{zero}{}{exponent}", number.strip_suffix('.').unwrap_or(number));
    is_json_number(&written).then_some(written)
}

pub(crate) fn is_json_number(text: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let text = text.strip_prefix('-').unwrap_or(text);
    let (number, exponent) = text
        .split_once(['e', 'E'])
        .map_or((text, None), |(one, two)| (one, Some(two)));
    let (whole, part) = number
        .split_once('.')
        .map_or((number, None), |(one, two)| (one, Some(two)));
    digits(whole)
        && (whole == "0" || !whole.starts_with('0'))
        && part.is_none_or(digits)
        && exponent.is_none_or(|text| digits(text.strip_prefix(['-', '+']).unwrap_or(text)))
}

/// Writes a value with one line per entry. `None` if it is nested so deeply that indentation would explode.
pub(crate) fn in_lines(tree: &Tree, id: NodeId) -> Option<String> {
    let mut written = String::new();
    // each open collection with the number of its children
    let mut open: Vec<(Kind, usize)> = Vec::new();
    let mut is_on_dash_line = true;
    let mut walk = tree.walk(id);
    while let Some(visit) = walk.next() {
        let Visit::Enter(id) = visit else {
            open.pop();
            continue;
        };
        let node = tree.node(id);
        let depth = open.len().saturating_sub(1);
        let mut is_value = false;
        if let Some((kind, count)) = open.last_mut() {
            let starts_entry = *kind == Kind::List || count.is_multiple_of(2);
            *count += 1;
            if starts_entry && !std::mem::take(&mut is_on_dash_line) {
                written.push('\n');
                written.push_str(&"  ".repeat(depth));
            }
            if *kind == Kind::List {
                written.push_str("- ");
                is_on_dash_line = true;
            } else if starts_entry {
                written.push_str(&key_in_lines(tree, id)?);
                written.push(':');
                continue;
            } else {
                is_value = true;
            }
        }
        if node.is_collection() && node.first.is_some() {
            if open.len() >= DEEPEST_IN_LINES {
                return None;
            }
            is_on_dash_line &= !is_value;
            if let Some(tag) = written_tag(tree, id) {
                written.push_str(if is_value { " " } else { "" });
                written.push_str(&tag);
                is_on_dash_line = false;
            }
            open.push((node.kind, 0));
            continue;
        }
        written.push_str(if is_value { " " } else { "" });
        is_on_dash_line = false;
        if let Some(tag) = written_tag(tree, id).filter(|_| node.is_collection()) {
            written.push_str(&format!("{tag} "));
        }
        match node.kind {
            Kind::Map => written.push_str("{}"),
            Kind::List => written.push_str("[]"),
            Kind::Alias => return None,
            Kind::Scalar if tree.is_tagged(id, "str") => {
                written.push_str(&quoted_if_needed(&tree.value(id), Spot::Value));
            }
            Kind::Scalar => written.push_str(&json_scalar(tree, id)?),
        }
        if node.is_collection() {
            walk.leave_out(id);
        }
    }
    written.push('\n');
    Some(written)
}

fn key_in_lines(tree: &Tree, id: NodeId) -> Option<String> {
    if tree.node(id).kind != Kind::Scalar || tree.node(id).tag.is_some() {
        return None;
    }
    if tree.is_tagged(id, "str") {
        return Some(quoted_if_needed(&tree.value(id), Spot::Key));
    }
    json_scalar(tree, id)
}

/// The first line, shortened for a message.
pub(crate) fn shortened(text: &str) -> String {
    let first = lines(text).next().unwrap_or_default();
    let first = without_break(first);
    let is_longer = first.len() < text.len();
    if is_longer || first.chars().count() > 60 {
        excerpt(first).trim_matches('"').trim_end_matches('.').to_string() + "..."
    } else {
        first.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    #[test]
    fn words_get_quotes_only_if_they_need_them() {
        for (text, spots) in [
            ("nginx:1.25", "vkb"),
            ("a/b-c.d", "vkb"),
            ("with space", "vkb"),
            ("größe", "vkb"),
            ("192.168.1.1", "vkb"),
            ("8080:80", "vkb"),
            ("a, b", "vk"),
            ("x[0]", "vk"),
            ("a#b", "vkb"),
            ("a: b", ""),
            ("a #b", ""),
            ("a:", ""),
            ("- a", ""),
            ("-a", "vkb"),
            ("---", ""),
            ("...", ""),
            (" a", ""),
            ("a\nb", ""),
            ("", ""),
            ("no", ""),
            ("3.10", ""),
            ("12:30", ""),
            ("~", ""),
            ("*x", ""),
            ("&x y", ""),
            ("!x", ""),
            ("%x", ""),
            ("@x", ""),
            ("'x'", ""),
            ("{{ x }}", ""),
            ("a\tb", ""),
        ] {
            let found: String = [(Spot::Value, 'v'), (Spot::Key, 'k'), (Spot::Brackets, 'b')]
                .iter()
                .filter(|(spot, _)| can_be_plain(text, *spot))
                .map(|(_, letter)| *letter)
                .collect();
            assert_eq!(found, spots, "{text:?}");
        }
    }

    #[test]
    fn every_text_comes_back_from_its_quotes() {
        let texts = [
            "",
            "\n",
            "\n\n\n",
            "x",
            "x\n",
            "x\n\n",
            "\nx",
            "  x\n y\n",
            "\tx\n",
            " ",
            "x \n  \n",
            "x\r\ny\r\n",
            "\r",
            "\u{2028}a\u{85}b",
            "\u{FEFF}x\n",
            "\x1b[0m",
            "\x7f\0",
            "# no\n",
            "---\n...\n",
            "\\n \"q\" 'r'\r\n  z\r\n",
            "🎉 ä\n",
            "\u{FFFE}",
        ];
        for text in texts {
            for written in [
                double_quoted(text),
                double_quoted_lines(text),
                json::string_for_file(text),
            ] {
                let tree = parse(&written).valid().unwrap();
                assert_eq!(tree.value(tree.documents()[0].root.unwrap()), text, "{written}");
            }
            let written = literal(text);
            let tree = parse(&written);
            let can_be_literal = !text.contains(['\r', '\u{FEFF}', '\u{2028}', '\u{85}', '\u{FFFE}'])
                && !text.contains(char::is_control);
            if can_be_literal
                || text.trim_matches('\n').chars().all(|letter| !letter.is_control()) && !text.contains(['\r'])
            {
                let found = tree.documents()[0].root.map(|root| tree.value(root).into_owned());
                assert_eq!(found.as_deref(), Some(text), "{written}");
            }
        }
        assert_eq!(single_quoted("it's"), "'it''s'");
    }

    fn written(text: &str, write: impl Fn(&Tree, NodeId) -> Option<String>) -> String {
        let tree = parse(text).valid().unwrap();
        write(&tree, tree.documents()[0].root.unwrap()).unwrap_or_default()
    }

    #[test]
    fn values_are_written_in_braces() {
        let braces = |text: &str| written(text, |tree, id| in_braces(tree, id, Braces::Yaml));
        assert_eq!(
            braces("a: &x\n- on\n- 'q'\n- x, y\n-\n- !t\n- |\n  l\n*x : [b: 12:30]\n"),
            "{a: &x [on, 'q', \"x, y\", null, !t , \"l\\n\"], *x : [{b: 12:30}]}"
        );
        assert_eq!(braces("? {a: 1}\n: ? [b]\n  : c\n"), "{ {a: 1}: {[b]: c}}");
        // PyYAML and libyaml refuse these words in brackets
        assert_eq!(
            braces("- http://x/?a=b\n- :c\n- ?d\n- a:b\n"),
            "[\"http://x/?a=b\", \":c\", \"?d\", a:b]"
        );
        assert_eq!(
            braces("%TAG !e! t:e,1:\n---\na: !e!b c\nd: !!str 1\n"),
            "{a: !<t:e,1:b> c, d: !!str 1}"
        );
        assert_eq!(
            braces("%TAG !e! t:e,1:\n---\na: !e!%C3%A9 c\n"),
            "{a: !<t:e,1:%C3%A9> c}"
        );
        let json = |text: &str| written(text, |tree, id| in_braces(tree, id, Braces::Json));
        assert_eq!(
            json("a: [x, 1, 1.5, ~, True]\nb: {}\n"),
            r#"{"a": ["x", 1, 1.5, null, true], "b": {}}"#
        );
        assert_eq!(
            (json("a: .inf"), json("a: &x 1"), json("1: a")),
            (String::new(), String::new(), String::new())
        );
        assert_eq!(
            json("[0x1F, 010, +5, .5, 5., 0o17, 1E5]"),
            "[31, 10, 5, 0.5, 5, 15, 1E5]"
        );
    }

    #[test]
    fn values_are_written_in_lines() {
        let found = written(
            r#"{"a": {"b": [1, "no", {"c": null, "d": []}, [2, {"e": "f: g"}]], "h": {}}, "x": "z"}"#,
            in_lines,
        );
        let expected = "a:\n  b:\n    - 1\n    - \"no\"\n    - c: null\n      d: []\n    - - 2\n      - e: \"f: g\"\n  h: {}\nx: z\n";
        assert_eq!(found, expected);
        assert_eq!(written("\"x\"", in_lines), "x\n");
        assert_eq!(written("[]", in_lines), "[]\n");
        let deep = format!("{}1{}", "{a: ".repeat(20_000), "}".repeat(20_000));
        assert_eq!(written(&deep, in_lines), "", "braces are shorter here");
        assert_eq!(written(&deep, |tree, id| in_braces(tree, id, Braces::Yaml)), deep);
    }

    #[test]
    fn json_is_known() {
        let check = |text: &str| {
            let tree = parse(text);
            is_json(&Places::new(&tree))
        };
        assert!(check("{\n  \"a\": [1, null, true, \"x\"]\n}\n"));
        for text in [
            "{a: 1}",
            "{'a': 1}",
            "{\"a\": x}",
            "{}",
            "\"a\": 1",
            "{\"a\": 1} # c",
            "{\"a\": 0x1}",
            "{1: 1}",
            "---\n{\"a\": 1}",
        ] {
            assert!(!check(text), "{text}");
        }
    }

    #[test]
    fn json_with_many_numbers_is_known_quickly() {
        let start = std::time::Instant::now();
        let many: Vec<_> = (0..50_000).map(|number| format!("\"k{number}\": {number}")).collect();
        let text = format!("{{{}}}", many.join(", "));
        assert!(is_json(&Places::new(&parse(&text))));
        let seconds = start.elapsed().as_secs_f32();
        assert!(seconds < 10.0, "{seconds} seconds");
    }
}
