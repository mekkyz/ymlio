//! Reads new values and decides how they are written.

use super::same_form::cannot_be_block;
use super::{ReadAs, read_again};
use crate::change::apply;
use crate::entries::Places;
use crate::expected::Expected;
use crate::json;
use crate::lines::{count_breaks, is_blank_line, is_line_start, is_mark, next_line, slice, with_breaks};
use crate::parser::{Json, UNCLEAR, is_commented, parse, parse_as};
use crate::problem::{Advice, Note, Problem, Result};
use crate::program::PROGRAM;
use crate::put::edit;
use crate::reader::{Form, Meaning, Reading};
use crate::template::is_helm_action;
use crate::text::BYTE_ORDER_MARK;
use crate::tree::{Kind, NodeId, Style, Syntax, TokenKind, Tree};
use crate::write::{
    Braces, Spot, can_be_plain, double_quoted, in_braces, is_unsafe, literal, other_numbers, parse_plain, parse_value,
    shortened, single_quoted, written_tag,
};

pub(super) fn empty_value() -> Problem {
    let hint = "write \"\" for an empty text or null for no value";
    Problem::new("empty-value", "the new value is empty", hint)
}

/// A new value as it was typed.
pub(crate) struct Given<'v> {
    pub(crate) text: &'v str,
    /// The same with quotes around each `{{ name }}`, if there is one and the file needs them.
    pub(super) quoted: Option<Quoted>,
}

pub(super) struct Quoted {
    text: String,
    first: String,
}

impl<'v> From<&'v str> for Given<'v> {
    fn from(text: &'v str) -> Given<'v> {
        Given { text, quoted: None }
    }
}

/// `None` without a `{{ name }}`, and for an action of Helm, which can write more than a text.
pub(super) fn quoted_braces(value: &str) -> Option<Quoted> {
    if !value.contains("{{") {
        return None;
    }
    let tree = parse_plain(value);
    let all = tree.first_root().into_iter().flat_map(|root| tree.below(root));
    let actions: Vec<_> = all
        .filter_map(|id| Some((tree.node(id).span, tree.bare_action(id)?)))
        .collect();
    let (_, first) = *actions.first()?;
    if !tree.problems().is_empty() || actions.iter().any(|(_, action)| is_helm_action(action)) {
        return None;
    }
    let edits: Vec<_> = actions
        .iter()
        .map(|(span, action)| edit(span.start as usize, span.end as usize, double_quoted(action)))
        .collect();
    Some(Quoted {
        text: apply(value, &edits).ok()?,
        first: shortened(first),
    })
}

/// `old` is `None` for a new entry, and `around` gets the value.
pub(super) fn new_value(
    places: &Places,
    old: Option<NodeId>,
    around: Option<NodeId>,
    given: &Given,
    read_as: ReadAs,
) -> Result<(String, Vec<Note>)> {
    let text = given.text;
    let braces = Braces::of(places, around);
    let replaces_text = read_as == ReadAs::LikeBefore && old.is_some_and(|old| stays_text(places, old, text));
    if read_as == ReadAs::Text || replaces_text {
        if text.trim().is_empty() && read_as == ReadAs::LikeBefore {
            return Err(empty_value());
        }
        return text_value(places, old, text, read_as, braces);
    }
    let quoted = given.quoted.as_ref().filter(|_| read_as == ReadAs::LikeBefore);
    let text = quoted.map_or(text, |quoted| &quoted.text);
    let text = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
    let value = adapted_breaks(text, places.newline);
    let tree = parse(&value);
    if read_as == ReadAs::LikeBefore && is_text_over_lines(&tree) {
        let (value, _) = text_value(places, old, text, ReadAs::Text, braces)?;
        let anchor = old.map(|old| places.node(old)).filter(|old| old.is_collection());
        let value = match anchor.and_then(|old| old.anchor) {
            Some(anchor) => format!("{} {value}", places.tree.raw(anchor)),
            None => value,
        };
        let note = Note::new("the new value is written as a text with all its lines").advise(Advice::ReadAsYaml);
        return Ok((value, vec![note]));
    }
    let mark = lost_mark_note(&tree).filter(|_| read_as == ReadAs::LikeBefore);
    if places.tree.is_json()
        && let Some(problem) = tree.unknown_aliases().into_iter().next()
    {
        return Err(problem.clone().without_place());
    }
    if places.tree.is_json() {
        // YAML would take the comment for a part of the next key
        let typed = parse_as(&value, Json::IfClear);
        if is_commented(&value) || typed.is_json() && typed.comments().next().is_some() {
            let hint = format!("leave them out, write them with {PROGRAM} edit, or put a text with // in quotes");
            return Err(Problem::new("comments-in-value", "the new value has comments", hint));
        }
    }
    if places.tree.syntax == Syntax::Json5
        && let Some(problem) = read_again(&value, Syntax::Json5).problems().first()
        && problem.code == UNCLEAR
    {
        return Err(problem.clone().without_place());
    }
    let number = tree
        .first_root()
        .and_then(|root| other_number_note(places, &tree, root));
    let about_lines = tree.first_root().and_then(|root| {
        let script = || script_note(&tree, root).filter(|_| read_as == ReadAs::LikeBefore);
        joined_note(&tree, root).or_else(script)
    });
    let value = match check_value(&tree, "the new value: ")? {
        None if tree.comments().next().is_some() => {
            let hint = "put it in quotes if the # belongs to it";
            return Err(Problem::new("empty-value", "the new value is only a comment", hint));
        }
        None => return Err(empty_value()),
        Some(_) => in_file_form(places, braces, &tree).unwrap_or_else(|| value.clone()),
    };
    let tree = parse_value(&value, places.tree.syntax);
    let Some(root) = tree.first_root() else {
        return Err(empty_value());
    };
    let quotes = quoted.map(|quoted| {
        let message = format!(
            "{} gets quotes, because many programs refuse the file without them",
            quoted.first
        );
        let note = Note::new(message);
        if places.tree.is_json() {
            note
        } else {
            note.advise(Advice::LeaveQuotesOut)
        }
    });
    let mut notes: Vec<_> = quotes
        .or(mark)
        .or(number)
        .or_else(|| misread_note(&tree, root))
        .or(about_lines)
        .into_iter()
        .collect();
    let Some(old) = old else { return Ok((value, notes)) };
    if notes.is_empty() {
        notes.extend(type_note(places.tree, old, &tree, root));
    }
    let kept = with_old_style(places, old, &Places::new(&tree), root);
    Ok((kept, notes))
}

/// True for a value over several lines that YAML would join with blanks to one text, or read as comments alone.
pub fn is_text_with_lines(value: &str) -> bool {
    is_text_over_lines(&parse(value.strip_prefix(BYTE_ORDER_MARK).unwrap_or(value)))
}

fn is_text_over_lines(tree: &Tree) -> bool {
    if count_breaks(tree.text().trim()) == 0 {
        return false;
    }
    let Ok(root) = check_value(tree, "") else {
        return false;
    };
    let is_bare_text = |root: NodeId| {
        let node = tree.node(root);
        node.is_plain() && node.tag.is_none() && node.anchor.is_none() && tree.is_tagged(root, "str")
    };
    root.map_or_else(|| tree.comments().next().is_some(), is_bare_text)
}

fn stays_text(places: &Places, old: NodeId, text: &str) -> bool {
    is_text(places, old) && !(keeps_tag(places.tree, old) && has_tag(text))
}

/// False for YAML and for a text that brings its own quotes.
pub(super) fn is_given_as_text(places: &Places, old: NodeId, text: &str, read_as: ReadAs) -> bool {
    match read_as {
        ReadAs::Text => true,
        ReadAs::LikeBefore => stays_text(places, old, text) && !is_quoted_alone(text),
        ReadAs::Yaml => false,
    }
}

/// Returns the root, `None` for an empty text.
pub(crate) fn check_value(tree: &Tree, before: &str) -> Result<Option<NodeId>> {
    if let Some(problem) = tree.problems().first() {
        let message = format!("{before}{}", problem.message);
        return Err(Problem {
            message,
            ..problem.clone()
        });
    }
    if tree.is_template() {
        let message = format!("{before}this is a template and not YAML");
        return Err(Problem::new("template", message, "write it into the template yourself"));
    }
    let documents = tree.documents();
    if documents.len() > 1 {
        return Err(Problem::new(
            "several-documents",
            "this is more than one document",
            "remove the lines with ---",
        ));
    }
    let Some(document) = documents.first() else {
        return Ok(None);
    };
    if tree.tokens().iter().any(|token| token.kind == TokenKind::Directive) {
        let message = "the new text must not have lines that start with %";
        return Err(Problem::new("directive", message, "remove them"));
    }
    Ok(document.root.filter(|root| !tree.node(*root).outer().is_empty()))
}

/// Uses the line breaks of the surrounding text if that does not change the data.
pub(crate) fn adapted_breaks(text: &str, newline: &str) -> String {
    let adapted = with_breaks(text, newline);
    if adapted == text {
        return adapted;
    }
    let (before, after) = (parse(text), parse(&adapted));
    let places = Places::new(&before);
    let expected = Expected::like(&places);
    if expected.check(&after).is_ok() {
        adapted
    } else {
        text.to_string()
    }
}

/// Also true for a custom tag such as `!Sub`. Not for `yes`, which some programs read as a switch.
pub(super) fn is_text(places: &Places, id: NodeId) -> bool {
    let tree = places.tree;
    let id = tree.resolve(id).unwrap_or(id);
    let reading = tree.reading(id);
    let is_other = tree.node(id).is_plain() && reading.yaml11 != Meaning::Text;
    tree.node(id).kind == Kind::Scalar && (tree.is_tagged(id, "str") && !is_other || keeps_tag(tree, id))
}

/// Tags that say more than the type of the value.
fn keeps_tag(tree: &Tree, id: NodeId) -> bool {
    tree.explicit_tag(id).is_some_and(|tag| {
        let name = tag.strip_prefix("tag:yaml.org,2002:");
        name.is_none_or(|name| matches!(name, "str" | "binary")) && tag != "!"
    })
}

/// True for `!Ref name`, but not for a tag alone.
fn has_tag(text: &str) -> bool {
    let tree = parse_plain(text);
    let is_tagged = |root: NodeId| tree.node(root).tag.is_some() && tree.node(root).style != Style::Empty;
    tree.problems().is_empty() && tree.first_root().is_some_and(is_tagged)
}

fn text_value(
    places: &Places,
    old: Option<NodeId>,
    text: &str,
    read_as: ReadAs,
    braces: Braces,
) -> Result<(String, Vec<Note>)> {
    if read_as == ReadAs::LikeBefore && is_quoted_alone(text) {
        let word = Some(text.trim()).filter(|word| count_breaks(word) == 0);
        let note = word.map(|word| {
            let shown = shortened(word);
            let message = format!("the quotes of {shown} are read as YAML and are not part of the text");
            Note::new(message).advise(Advice::KeepQuotes)
        });
        let has_file_form = if braces.is_json() {
            json::is_string(text.trim())
        } else {
            text.trim_start().starts_with('"')
        };
        let in_form = in_file_form(places, braces, &parse_plain(text)).filter(|_| !has_file_form);
        let text = in_form.unwrap_or_else(|| adapted_breaks(text, places.newline));
        return Ok((with_properties(places, old, &text), note.into_iter().collect()));
    }
    for candidate in text_styles(places, old, text, braces) {
        let value = with_properties(places, old, &adapted_breaks(&candidate, places.newline));
        if !holds_text(&value, text) {
            continue;
        }
        let needs_note = read_as == ReadAs::LikeBefore && is_other_in_yaml(text);
        let note = needs_note.then(|| {
            let message = format!(
                "the old value is a text, so {} is written as a text too",
                shortened(text)
            );
            Note::new(message).advise(Advice::ReadAsYaml)
        });
        let had_hash = old.is_some_and(|old| comment_in(&places.tree.value(old)).is_some());
        let hash = comment_in(text).filter(|_| read_as == ReadAs::LikeBefore && !had_hash);
        let hash = hash.map(|comment| {
            let message = format!("{} is a part of the text and not a comment", shortened(comment));
            Note::new(message).advise(Advice::WriteComment)
        });
        return Ok((value, note.or(hash).into_iter().collect()));
    }
    Err(Problem::new(
        "wrong-character",
        "the new value has characters that YAML cannot hold",
        "leave them out",
    ))
}

/// The end of a one-line text that looks like a comment, such as `# v4` in `actions/checkout@v4 # v4`.
fn comment_in(text: &str) -> Option<&str> {
    let at = text.find(" # ").filter(|_| count_breaks(text) == 0)?;
    text.get(at + 1..)
}

/// The style of the old value comes first.
fn text_styles(places: &Places, old: Option<NodeId>, text: &str, braces: Braces) -> Vec<String> {
    let style = old.map(|old| places.node(old).style);
    let is_in_brackets = old.is_some_and(|old| places.is_in_brackets(old));
    let spot = if is_in_brackets { Spot::Brackets } else { Spot::Value };
    let is_one_line = count_breaks(text) == 0;
    let has_own_tag = old.is_some_and(|old| keeps_tag(places.tree, old));
    let mut styles = Vec::new();
    if braces.is_json() {
        return vec![json::string_for_file(text)];
    }
    if matches!(braces, Braces::Kyaml(_)) && !has_own_tag || text.contains(is_unsafe) {
        return vec![double_quoted(text)];
    }
    match style {
        Some(Style::Double) => {}
        _ if !is_one_line && !is_in_brackets && !cannot_be_block(text) => styles.push(literal(text)),
        Some(Style::Single) => styles.push(single_quoted(text)),
        _ if can_be_plain(text, spot) || is_one_line && has_own_tag && !text.contains('\t') => {
            styles.push(text.to_string());
        }
        _ => {}
    }
    styles.push(double_quoted(text));
    styles
}

/// Keeps the anchor and the tag of the old value.
fn with_properties(places: &Places, old: Option<NodeId>, text: &str) -> String {
    let Some(old) = old.filter(|old| places.node(*old).kind == Kind::Scalar) else {
        return text.to_string();
    };
    let node = places.node(old);
    let anchor = node.anchor.map(|span| (span.start, places.tree.raw(span).to_string()));
    let tag = written_tag(places.tree, old).filter(|_| keeps_tag(places.tree, old));
    let tag = node.tag.zip(tag).map(|(span, tag)| (span.start, tag.to_string()));
    let mut properties: Vec<_> = anchor.into_iter().chain(tag).collect();
    properties.sort_unstable();
    properties.into_iter().map(|(_, word)| word + " ").collect::<String>() + text
}

fn is_quoted_alone(text: &str) -> bool {
    let tree = parse_plain(text);
    let root = tree.first_root();
    let is_whole = |root: NodeId| tree.raw(tree.node(root).span) == text.trim();
    tree.problems().is_empty()
        && root.is_some_and(|root| matches!(tree.node(root).style, Style::Single | Style::Double) && is_whole(root))
}

fn holds_text(value: &str, text: &str) -> bool {
    let tree = parse_plain(value);
    let root = tree.first_root();
    let holds = |root: NodeId| {
        tree.node(root).kind == Kind::Scalar
            && tree.value(root) == text
            && (tree.is_tagged(root, "str") && !tree.reading(root).needs_quotes() || keeps_tag(&tree, root))
    };
    tree.problems().is_empty()
        && tree.documents().len() == 1
        && tree.comments().next().is_none()
        && root.is_some_and(holds)
}

/// True if YAML would not read it as text.
fn is_other_in_yaml(text: &str) -> bool {
    let tree = parse_plain(text);
    let Some(root) = tree.first_root() else {
        return false;
    };
    tree.problems().is_empty() && (!tree.is_tagged(root, "str") || tree.reading(root).yaml11 != Meaning::Text)
}

/// `--- x` is a whole document in YAML, but it can be meant as a text.
fn lost_mark_note(tree: &Tree) -> Option<Note> {
    let node = tree.node(tree.first_root()?);
    let before = slice(tree.text(), 0, node.span.start as usize);
    let message = "the --- in front is left out, because YAML reads it as the start of a document";
    (node.is_plain() && is_mark(before) && count_breaks(before) == 0)
        .then(|| Note::new(message).advise(Advice::KeepAsText))
}

/// An unquoted value that programs read differently than it looks.
fn misread_note(tree: &Tree, id: NodeId) -> Option<Note> {
    if !tree.node(id).is_plain() {
        return None;
    }
    if let Some(comment) = tree
        .comments()
        .next()
        .filter(|_| count_breaks(tree.text().trim_end()) == 0)
    {
        let message = format!("{} is read as a comment", shortened(tree.raw(comment.span)));
        return Some(Note::new(message).advise(Advice::KeepAsText));
    }
    let text = tree.value(id);
    let reading = tree.reading(id);
    let lost_zeros = reading.form == Form::Fraction && text.ends_with('0') && !text.contains(['e', 'E']);
    let short = text.trim_end_matches('0');
    let message = if lost_zeros && !short.ends_with('.') {
        format!("{text} is read as the number {short}")
    } else if reading.form == Form::LeadingZero {
        format!("programs with YAML 1.1 read {text} as an octal number")
    } else if reading.yaml12 == Meaning::Text && reading.yaml11 != Meaning::Text {
        format!(
            "programs with YAML 1.1 read {text} as {}, others as a text",
            meaning_in_words(&reading)
        )
    } else {
        return None;
    };
    Some(Note::new(message).advise(Advice::KeepAsText))
}

/// About a text without quotes and without `|`, which goes on in the next line.
fn joined_note(tree: &Tree, id: NodeId) -> Option<Note> {
    let node = tree.node(id);
    let is_bare = node.kind == Kind::Scalar && node.style == Style::Plain;
    let has_lines = is_bare && count_breaks(tree.raw(node.span)) > 0;
    has_lines.then(|| Note::new("YAML joins the lines of the new value, because there is no | in front of them"))
}

/// A script or a page can be a map or a list only by accident.
fn script_note(tree: &Tree, id: NodeId) -> Option<Note> {
    let node = tree.node(id);
    let has_hash = tree
        .comments()
        .any(|comment| is_line_start(tree.text(), comment.span.start as usize));
    let what = match node.kind {
        Kind::Map => "a map",
        Kind::List => "a list",
        // beside a number, somebody means a comment
        Kind::Scalar if has_hash && !matches!(node.style, Style::Plain | Style::Empty) => {
            let note = Note::new("the lines with # beside the new text are read as comments");
            return Some(note.advise(Advice::KeepLines));
        }
        _ => return None,
    };
    let is_command = |key: NodeId| {
        let key = Some(key)
            .filter(|key| tree.node(*key).is_plain())
            .map(|key| tree.value(key));
        key.is_some_and(|key| {
            [" \"", " '", " $", "$(", " | ", " && "]
                .iter()
                .any(|sign| key.contains(sign))
        })
    };
    let message = if has_hash {
        format!("the new value is read as {what}, and its lines with # as comments")
    } else if tree.entries(id).any(|(key, _)| is_command(key)) {
        format!("the new value is read as {what}, because it has a colon with a blank behind it")
    } else {
        return None;
    };
    Some(Note::new(message).advise(Advice::KeepAsText))
}

fn meaning_in_words(reading: &Reading) -> &'static str {
    match reading.yaml11 {
        Meaning::Boolean(_) => "true or false",
        Meaning::Date => "a date",
        Meaning::Null => "an empty value",
        Meaning::Merge | Meaning::Default => "a special mark",
        Meaning::Integer(_) | Meaning::Float(_) => "a number",
        Meaning::Text => "a text",
    }
}

fn type_note(old_tree: &Tree, old: NodeId, tree: &Tree, new: NodeId) -> Option<Note> {
    let is_single = |tree: &Tree, id: NodeId| tree.node(id).kind == Kind::Scalar;
    if !is_single(old_tree, old) || !is_single(tree, new) {
        return None;
    }
    let name = |tag: &str| match tag.strip_prefix("tag:yaml.org,2002:") {
        Some("str") => "a text".to_string(),
        Some("int" | "float") => "a number".to_string(),
        Some("bool") => "true or false".to_string(),
        Some("null") => String::new(),
        _ => format!("of the type {tag}"),
    };
    let (before, after) = (name(&old_tree.tag(old)), name(&tree.tag(new)));
    if before == after || before.is_empty() || after.is_empty() {
        return None;
    }
    let note = Note::new(format!("the value was {before} and is now {after}"));
    Some(if before == "a text" {
        note.advise(Advice::KeepAsText)
    } else {
        note
    })
}

/// Says which characters of a number do not go into a JSON file.
pub(crate) fn other_number_note(places: &Places, value: &Tree, root: NodeId) -> Option<Note> {
    let (typed, written, count) = other_numbers(value, root).filter(|_| places.tree.is_json())?;
    let more = match count - 1 {
        0 => String::new(),
        more => format!(", and {more} more in the same way"),
    };
    let message = format!("{typed} is written as the number {written}, because JSON has no {typed}{more}");
    let note = Note::new(message);
    Some(if value.node(root).is_collection() {
        note
    } else {
        note.advise(Advice::KeepAsText)
    })
}

/// The value as JSON if the file is JSON.
pub(crate) fn as_json(places: &Places, value: &Tree) -> Option<String> {
    in_file_form(places, Braces::of(places, None), value)
}

/// The value as JSON or KYAML if the file is written so.
pub(crate) fn in_file_form(places: &Places, braces: Braces, value: &Tree) -> Option<String> {
    let root = value.documents().first()?.root?;
    if braces == Braces::Yaml || value.comments().next().is_some() {
        return None;
    }
    Some(with_breaks(&in_braces(value, root, braces)?, places.newline))
}

/// Keeps the old anchor, and the old quotes if both values are text.
pub(super) fn with_old_style(places: &Places, old: NodeId, value: &Places, root: NodeId) -> String {
    let (old_node, node) = (places.node(old), value.node(root));
    let mut text = value.text.to_string();
    let is_plain_text = node.is_plain() && !value.tree.reading(root).needs_quotes() && node.anchor.is_none();
    if is_plain_text && value.comments.is_empty() && !value.tree.value(root).contains('\n') {
        match old_node.style {
            Style::Single => text = single_quoted(&value.tree.value(root)),
            Style::Double => text = double_quoted(&value.tree.value(root)),
            _ => {}
        }
    }
    let Some(anchor) = old_node
        .anchor
        .filter(|_| node.anchor.is_none() && node.kind != Kind::Alias && !value.tree.wants_anchor_of(places.tree, old))
    else {
        return text;
    };
    let is_below = value.is_block_collection(root) && !value.has_properties(root);
    if text == value.text {
        text = without_marks(value.tree);
    }
    let mut start = 0;
    while start < text.len() && is_blank_line(&text, start) {
        start = next_line(&text, start);
    }
    let separator = if is_below { places.newline } else { " " };
    format!(
        "{}{separator}{}",
        places.tree.raw(anchor),
        slice(&text, start, text.len())
    )
}

/// Behind an anchor, `---`, `...` and a byte order mark would be part of the value.
fn without_marks(tree: &Tree) -> String {
    let mut text = String::new();
    let mut is_behind_mark = false;
    for token in tree.tokens() {
        let is_mark = matches!(
            token.kind,
            TokenKind::ByteOrderMark | TokenKind::DocumentStart | TokenKind::DocumentEnd
        );
        let is_gap = is_behind_mark && matches!(token.kind, TokenKind::Space | TokenKind::Break);
        if !is_mark && !is_gap {
            let raw = tree.raw(token.span);
            // at the start of a line, a text such as `--- x` would be a mark
            if is_behind_mark && crate::lines::is_mark(raw) && !text.trim().is_empty() {
                text.push(' ');
            }
            text.push_str(raw);
        }
        is_behind_mark = is_mark || is_gap && token.kind == TokenKind::Space;
    }
    text
}
