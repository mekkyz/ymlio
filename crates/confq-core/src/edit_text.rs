//! Takes a value out as text to edit, and puts the edited text back.

use crate::change::{Action, Change, Edit, apply};
use crate::cut::Pieces;
use crate::editor::{
    Done, alias_notes, as_json, check_value, explain_anchor, first_proven, other_number_note, put_edits, read_again,
    with_last_break,
};
use crate::entries::Places;
use crate::expected::{Expected, Item};
use crate::find::Found;
use crate::lines::{count_breaks, skip_blanks, slice, with_breaks, with_margin};
use crate::merge::merge;
use crate::parser::template::find_actions;
use crate::parser::{Json, is_other_number};
use crate::path::Path;
use crate::problem::{Note, Problem, Result};
use crate::program::PROGRAM;
use crate::put::Put;
use crate::reader::{Meaning, read};
use crate::template;
use crate::template::shown_action;
use crate::text::{BYTE_ORDER_MARK, Span};
use crate::tree::{NodeId, Style, Syntax, Tree};
use crate::write::{double_quoted, is_json, is_refused_in_brackets, parse_value};

struct Area<'t> {
    pieces: Pieces<'t>,
    text: String,
    /// The end of the last comment that belongs to the value.
    end: usize,
}

impl Tree<'_> {
    /// The value as text to edit, with comments and aliases. See [`Editor::replace`](crate::Editor::replace).
    pub fn edit_text(&self, document: usize, path: &Path) -> Result<String> {
        let places = Places::new(self);
        if self.documents().is_empty() && path.is_empty() {
            return Ok(self.text().trim_start_matches(BYTE_ORDER_MARK).to_string());
        }
        let found = template::target(&places, document, path)?;
        Ok(area(&places, document, path, &found)?.text)
    }
}

fn area<'t>(places: &Places<'t>, document: usize, path: &Path, found: &Found) -> Result<Area<'t>> {
    let (pieces, end) = places.pieces_to_edit(document, found);
    let first = pieces.list.first().map_or(0, |piece| piece.source.start as usize);
    let actions = if places.tree.is_template() {
        find_actions(places.text.as_bytes())
    } else {
        Vec::new()
    };
    let is_inside = |action: &&Span| action.start as usize >= first && (action.start as usize) < end;
    if let Some(action) = actions.iter().find(is_inside) {
        let place = places.tree.place(action.start);
        let message = format!(
            "{path}: the template action {} on line {} is in a comment of this value",
            shown_action(places.tree.raw(*action)),
            place.line
        );
        return Err(Problem::new("template-action", message, "change the template itself").at(place));
    }
    let mut text = pieces.text(places, false);
    if end >= places.text.len() && !places.text.ends_with(['\n', '\r']) && !places.ends_with_open_line() {
        // the file does not end with a line break, so a last | has to be shown as |-
        let open = text.strip_suffix(places.newline).unwrap_or(&text);
        let tree = parse_value(open, places.tree.syntax);
        if let Some(change) = Places::new(&tree).closing(0) {
            text = apply(&text, &[change])?;
        }
    }
    Ok(Area { pieces, text, end })
}

pub(crate) fn replace(places: &Places, document: usize, path: &Path, edited: &str) -> Result<Done> {
    let given = edited.strip_prefix(BYTE_ORDER_MARK).unwrap_or(edited);
    let edited = with_breaks(given, places.newline);
    if places.tree.documents().is_empty() && document == 0 && path.is_empty() {
        return replace_all(places, edited);
    }
    let found = template::target(places, document, path)?;
    let area = area(places, document, path, &found)?;
    let old = found.value;
    let unchanged = || Done {
        text: places.text.to_string(),
        checked: Expected::like(places)
            .check(&read_again(places.text, places.tree.syntax))
            .unwrap_or_default(),
        changes: Vec::new(),
        notes: Vec::new(),
    };
    if given == area.text || edited == area.text {
        return Ok(unchanged());
    }
    template::check_new_text(places, &edited)?;
    // what follows would become a part of a last comment
    let is_open = area.text.ends_with(['\n', '\r']) && !edited.ends_with(['\n', '\r']);
    let edited = if places.tree.is_json() && is_open {
        edited + places.newline
    } else {
        edited
    };
    let is_json5 = places.tree.syntax == Syntax::Json5 && is_json5(&edited)?;
    if places.tree.is_json() && read_again(&edited, places.tree.syntax).documents().is_empty() {
        let message = "there is no value in the text";
        return Err(Problem::new(
            "no-value",
            message,
            format!("write null, or delete the entry with {PROGRAM} delete"),
        ));
    }
    let tree = parse_value(&edited, places.tree.syntax);
    if places.tree.is_json() && (!tree.problems().is_empty() || has_commas_of_json(&tree)) {
        check_value(&read_again(&edited, places.tree.syntax), "")?;
    }
    check_value(&tree, "")?;
    if places.tree.syntax == Syntax::JsonLines && tree.comments().next().is_some() {
        let message = "a file with a JSON value on each line has no comments";
        return Err(Problem::new("comments-in-lines", message, "leave them out"));
    }
    // then no line of the old value has to stay as it is
    let is_one_line = [&area.text, &edited].iter().any(|text| count_breaks(text.trim()) == 0);
    let has_to_be_one_line = places.tree.syntax == Syntax::JsonLines && count_breaks(edited.trim()) > 0;
    let is_block = |id: NodeId| tree.node(id).is_collection() && !Places::new(&tree).is_flow(id);
    let is_yaml = places.tree.is_json() && tree.first_root().is_some_and(is_block);
    let is_replaced = has_to_be_one_line
        || places.tree.syntax == Syntax::JsonLines && !tree.last_commas().is_empty()
        || is_yaml
        || is_one_line && !is_json(&Places::new(&tree));
    let json = as_json(places, &tree).filter(|_| is_replaced && !is_json5);
    if json.is_none() && places.tree.is_json() {
        check_value(&read_again(&edited, places.tree.syntax), "")?;
    }
    let number = json
        .as_ref()
        .and_then(|_| other_number_note(places, &tree, tree.first_root()?));
    let edited = json.unwrap_or_else(|| edited.clone());
    let tree = parse_value(&edited, places.tree.syntax);
    let root = check_value(&tree, "")?;
    let documents = places.tree.documents();
    let needs_value = path.is_empty() && documents.len() > 1 && document == 0;
    if needs_value && tree.documents().is_empty() && documents.first().is_some_and(|first| !first.has_start_mark) {
        let message = "only a comment is left, and that is not a document";
        return Err(Problem::new(
            "no-value",
            message,
            "write null below it, or delete the whole document",
        ));
    }
    template::check_new_value(places, old, path, &edited)?;
    let value_places = Places::new(&tree);
    let mut expected = Expected::like(places);
    expected.inner_anchors_move = true;
    expected.replace(old, Item::whole(&tree));
    let first = area
        .pieces
        .list
        .first()
        .map_or(places.start(old), |piece| piece.source.start as usize);
    let inside = places.comments_between(first, area.end).iter();
    expected.drop_comments(places, inside.map(|comment| comment.span));
    expected.comments.extend(value_places.tree.comment_texts());
    let becomes_short = root.is_none_or(|root| !value_places.is_block_collection(root))
        && places.is_block_collection(old)
        && places.tree.parent(old).is_some();
    let merge_lines = |edited: &str| {
        let edits = merge(places, &area.pieces, &area.text, edited).filter(|_| !becomes_short)?;
        let proven = expected.prove(places, &edits);
        proven
            .or_else(|_| expected.prove(places, &with_last_break(places, edited, edits)))
            .ok()
    };
    let put = || {
        first_proven(places, &expected, |way| {
            let put = Put {
                // the comments of an empty value are not shown, so they stay
                area_end: (!area.pieces.list.is_empty()).then_some(area.end),
                ..Put::new(places, old)
            };
            put_edits(&put, &edited, way)
        })
    };
    let is_in_brackets = places.is_in_brackets(old);
    // the words that stand in brackets only now
    let words = root
        .filter(|_| is_in_brackets)
        .into_iter()
        .flat_map(|root| tree.below(root));
    let is_refused = |id: &NodeId| {
        tree.node(*id).style == Style::Plain
            && !value_places.is_in_brackets(*id)
            && is_refused_in_brackets(&tree.value(*id))
    };
    let quotes = words.filter(is_refused).map(|id| Edit {
        span: tree.node(id).span,
        text: double_quoted(&tree.value(id)),
    });
    let quotes: Vec<_> = quotes.collect();
    let quoted = (!quotes.is_empty()).then(|| apply(&edited, &quotes).ok()).flatten();
    // some words cannot stand in quotes, and then they stay as they are
    let is_word = root.is_some_and(|root| tree.node(root).is_plain()) && count_breaks(edited.trim()) == 0;
    let margin = {
        let line = places.line_start(places.start(old));
        slice(places.text, line, skip_blanks(places.text, line))
    };
    let was_one_line = places.tree.is_json() && count_breaks(area.text.trim()) == 0;
    let merged = || match &quoted {
        _ if was_one_line => merge_lines(&with_margin(&edited, margin)),
        Some(quoted) => merge_lines(quoted).or_else(|| merge_lines(&edited).filter(|_| is_word)),
        None => merge_lines(&edited),
    };
    // only `put` adds the spaces that many programs need in brackets
    let has_no_comment = value_places.comments.is_empty() || places.tree.is_json();
    let goes_whole = is_in_brackets && has_no_comment && (is_one_line || quoted.is_some());
    let proven = if goes_whole {
        put().or_else(|problem| merged().ok_or(problem))
    } else {
        merged().map_or_else(put, Ok)
    };
    let is_first_comment = places.comments.is_empty() && !value_places.comments.is_empty();
    let mut notes = alias_notes(places, old, None);
    notes.extend(number);
    let is_plain = places.tree.is_json() && matches!(places.tree.json(), Json::Expected | Json::Plain);
    if is_plain && is_first_comment {
        notes.push(Note::new(
            "this is the first comment in the file, and many programs refuse comments in JSON",
        ));
    }
    if is_plain && !tree.last_commas().is_empty() && places.tree.last_commas().is_empty() {
        notes.push(Note::new(
            "this is the first comma behind a last entry in the file, and many programs refuse it in JSON",
        ));
    }
    let (text, checked) = proven.map_err(|problem| {
        explain_anchor(places, old, problem).during(format!("{} cannot be replaced", path.name()))
    })?;
    let changes = vec![Change {
        document,
        path: path.clone(),
        action: Action::Replace(edited.clone()),
    }];
    Ok(Done {
        text,
        checked,
        changes,
        notes,
    })
}

/// Entries that were typed or pasted without their brackets. As YAML, `1,` would be a text.
fn has_commas_of_json(tree: &Tree) -> bool {
    let is_value = |line: &str| {
        let (value, behind) = line.split_once(',').unwrap_or((line, "x"));
        let has_value = !matches!(
            read(value.trim()).yaml12,
            Meaning::Text | Meaning::Date | Meaning::Merge
        );
        has_value && (behind.trim().is_empty() || behind.trim_start().starts_with(['{', '[', '"']))
    };
    let mut below = tree.first_root().into_iter().flat_map(|root| tree.below(root));
    below.any(|id| tree.node(id).is_plain() && tree.raw(tree.node(id).span).lines().any(is_value))
}

/// Stops at a map, a list or a number that is not read for certain. A single word gets quotes later.
fn is_json5(edited: &str) -> Result<bool> {
    let tree = read_again(edited, Syntax::Json5);
    let word = edited.trim();
    if tree.problems().is_empty() {
        return Ok(true);
    }
    if word.starts_with(['{', '[']) || is_other_number(word) {
        check_value(&tree, "")?;
    }
    Ok(false)
}

/// For a text without a document, which is shown as a whole.
fn replace_all(places: &Places, edited: String) -> Result<Done> {
    template::check_new_text(places, &edited)?;
    let syntax = places.tree.syntax;
    let is_wrong = places.tree.is_json() && !read_again(&edited, syntax).problems().is_empty();
    let json = is_wrong
        .then(|| as_json(places, &parse_value(&edited, syntax)))
        .flatten();
    let edited = json.map_or(edited, |json| json + places.newline);
    let tree = if places.tree.is_json() {
        read_again(&edited, syntax)
    } else {
        parse_value(&edited, syntax)
    };
    check_value(&tree, "")?;
    let mark = if places.text.starts_with(BYTE_ORDER_MARK) {
        BYTE_ORDER_MARK
    } else {
        ""
    };
    let text = format!("{mark}{edited}");
    let after = read_again(&text, places.tree.syntax);
    let checked = Expected::like(&Places::new(&tree)).check(&after)?;
    let changes = vec![Change {
        document: 0,
        path: Path::default(),
        action: Action::Replace(edited.clone()),
    }];
    Ok(Done {
        checked,
        changes: if text == places.text { Vec::new() } else { changes },
        notes: Vec::new(),
        text,
    })
}

#[cfg(test)]
mod tests {
    use crate::{Editor, Path, Result, parse};

    fn replace(text: &str, path: &str, edited: &str) -> Result<String> {
        let tree = parse(text).valid().unwrap();
        let mut editor = Editor::new(&tree)?;
        editor.replace(0, &path.parse()?, edited)?;
        Ok(editor.finish()?.text)
    }

    #[test]
    fn a_value_is_shown_with_its_comments() {
        for (text, path, expected) in [
            (
                "a: 1\nb: # beside\n  # above\n  c: 1 # one\n  # below\n# for d\nd: 2\n",
                "b",
                "# beside\n# above\nc: 1 # one\n# below\n",
            ),
            ("a: &a 1\nb:\n  c: *a\n", "b", "c: *a\n"),
            ("a: 80 # http\n", "a", "80 # http\n"),
            ("a: 80 # http\n... # c\n", "a", "80 # http\n"),
            ("a: {b: [1, 2]} # c\n", "a.b", "[1, 2]\n"),
            ("a:\nb: 1\n", "a", ""),
            ("a:\n  b: |\n    x", "a", "b: |-\n  x\n"),
            ("a:\n  b: |\n    x\n      ", "a", "b: |\n  x\n    \n"),
            ("- a: 1\n  b: 2\n- c\n", "[0]", "a: 1\nb: 2\n"),
            ("# c\na: 1\n# d\n", "", "# c\na: 1\n# d\n"),
            ("%YAML 1.2 # b\n# c\n---\n# d\na: 1\n", "", "# d\na: 1\n"),
        ] {
            let tree = parse(text).valid().unwrap();
            assert_eq!(
                tree.edit_text(0, &path.parse().unwrap()).unwrap(),
                expected,
                "{text:?} at {path}"
            );
        }
    }

    #[test]
    fn edited_lines_come_back() {
        for (name, text, path, edited, expected) in [
            (
                "one line",
                "a:\n    b: 1   # one\n\n    c:   2\nd: 3\n",
                "a",
                "b: 1   # one\n\nc:   5\n",
                "a:\n    b: 1   # one\n\n    c:   5\nd: 3\n",
            ),
            (
                "lines of other indentation stay",
                "a:\n    b: 1\n # odd\n    c: 2\nd: 3\n",
                "a",
                "b: 5\n# odd\nc: 2\n",
                "a:\n    b: 5\n # odd\n    c: 2\nd: 3\n",
            ),
            (
                "new comment",
                "a:\n  b: 1\nc: 2\n",
                "a",
                "# new\nb: 1\n",
                "a:\n  # new\n  b: 1\nc: 2\n",
            ),
            (
                "comment beside the key stays",
                "a: # c\n  b: 1\n",
                "a",
                "# c\nb: 2\n",
                "a: # c\n  b: 2\n",
            ),
            (
                "new lines at the end",
                "a:\n  b: 1\nc: 2\n",
                "a",
                "b: 1\nd: 3\ne:\n  - 4\n",
                "a:\n  b: 1\n  d: 3\n  e:\n    - 4\nc: 2\n",
            ),
            (
                "value in place of a map",
                "a:\n  b: 1\nc: 2\n",
                "a",
                "5\n",
                "a: 5\nc: 2\n",
            ),
            (
                "map in place of a value",
                "a: 5 # five\nc: 2\n",
                "a",
                "b: 1\n",
                "a:\n  b: 1\nc: 2\n",
            ),
            (
                "map in place of nothing",
                "a:\nc: 2\n",
                "a",
                "b: 1\n",
                "a:\n  b: 1\nc: 2\n",
            ),
            (
                "comment beside a percent sign",
                "%YAML 1.2 # c\n---\n",
                "",
                "a: 1\n",
                "%YAML 1.2 # c\n---\na: 1\n",
            ),
            ("nothing", "a:\n  b: 1\nc: 2\n", "a", "", "a:\nc: 2\n"),
            ("nothing in the whole file", "a: 1\n", "", "", ""),
            (
                "comment below a line with a percent sign",
                "%YAML 1.2\n# c\n---\na: 1\n",
                "",
                "a: 2\n",
                "%YAML 1.2\n# c\n---\na: 2\n",
            ),
            (
                "nothing in place of a value before a tab",
                "---\na \t \n",
                "",
                "---\n",
                "---\n\n",
            ),
            ("first value of a file", "", "", "a: 1\n", "a: 1\n"),
            (
                "value for a key with a comment",
                "a: # c\nb: 1\n",
                "a",
                "5 # d\n",
                "a: # c\n  5 # d\nb: 1\n",
            ),
            ("only a tag in brackets", "[a]\n", "[0]", "!!str\n", "[!!str ]\n"),
            (
                "key that needs quotes only in brackets",
                "a: [\n  b\n]\n",
                "a[0]",
                ":x: 1 # c\n",
                "a: [\n  \":x\": 1 # c\n]\n",
            ),
            (
                "word with a tag that needs quotes only in brackets",
                "a: [\n  b\n]\n",
                "a[0]",
                "!!str :x # c\n",
                "a: [\n  !!str \":x\" # c\n]\n",
            ),
            (
                "words that have brackets of their own",
                "a: [[x?y, 1], c]\n",
                "a[0]",
                "[x?y, 2]\n",
                "a: [[x?y, 2], c]\n",
            ),
            (
                "first value below a comment",
                "\u{FEFF}# c\r\n",
                "",
                "# c\na: 1\n",
                "\u{FEFF}# c\r\na: 1\r\n",
            ),
            ("only a comment behind a mark", "--- # c\n", "", "y\n", "--- y\n"),
            (
                "only a comment behind a mark, map",
                "---\n# c\n",
                "",
                "# c\na: 1\n",
                "---\n# c\na: 1\n",
            ),
            ("only a comment is left", "a: 1\n# c\n", "", "# c\n", "# c\n"),
            ("only a new comment", "--- # c\na: 1\n", "", "# d\n", "--- # d\n"),
            (
                "last line of blanks",
                "a: 1\nb: 2",
                "",
                "a: 1\nb: |\n  x\n    \n",
                "a: 1\nb: |\n  x\n    \n",
            ),
            (
                "last line of blanks for a value",
                "a:\n  b: 1",
                "a.b",
                "|\n  x\n    \n",
                "a:\n  b: |\n    x\n      \n",
            ),
            (
                "last line of blanks without a line break",
                "a: 1\nb: 2\n",
                "a",
                "|\n  x\n    ",
                "a: |\n  x\n    \nb: 2\n",
            ),
            (
                "no line break at the end",
                "a:\n  b: 1\nc: 2\n",
                "a",
                "b: 2",
                "a:\n  b: 2\nc: 2\n",
            ),
            (
                "alias",
                "x: &x 1\na:\n  b: 1\n",
                "a",
                "b: *x\n",
                "x: &x 1\na:\n  b: *x\n",
            ),
            (
                "value of an alias",
                "a: &a\n  b: 1\nc: *a\n",
                "a",
                "&a\nb: 2\n",
                "a: &a\n  b: 2\nc: *a\n",
            ),
            (
                "dots in place of dots",
                "a: ... # c\n",
                "a",
                " ... # d\n",
                "a: ... # d\n",
            ),
            (
                "byte order mark in quotes",
                "a: '\u{FEFF}x'\n",
                "a",
                "'\u{FEFF}y'\n",
                "a: '\u{FEFF}y'\n",
            ),
            (
                "anchor inside",
                "a:\n  b: &x 1\nc: *x\n",
                "a",
                "b: &x 2\n",
                "a:\n  b: &x 2\nc: *x\n",
            ),
            (
                "literal",
                "a:\n  b: |\n    x\n    y\n  c: 1\n",
                "a.b",
                "|\n  x\n  z\n",
                "a:\n  b: |\n    x\n    z\n  c: 1\n",
            ),
            (
                "literal without a break at the end",
                "a: |\n  x",
                "a",
                "|-\n  y\n",
                "a: |\n  y",
            ),
            (
                "line break that is taken away",
                "a: |\n  x\nb: 1\n",
                "a",
                "|\n  x",
                "a: |-\n  x\nb: 1\n",
            ),
            (
                "line break that does not count",
                "a:\n  b:  1\n",
                "a",
                "b:  1",
                "a:\n  b:  1\n",
            ),
            ("line break that is added", "a: |\n  x", "a", "|\n  x\n", "a: |\n  x\n"),
            (
                "item of a list",
                "- a: 1\n  b: 2\n- c\n",
                "[0]",
                "a: 1\nb: 3\nd: 4\n",
                "- a: 1\n  b: 3\n  d: 4\n- c\n",
            ),
            (
                "windows line endings",
                "a:\r\n  b: 1\r\nc: 2\r\n",
                "a",
                "b: 1\nd: 2\n",
                "a:\r\n  b: 1\r\n  d: 2\r\nc: 2\r\n",
            ),
            (
                "inside braces",
                "a: {b: [1, 2]} # c\n",
                "a.b",
                "[1, 3]\n",
                "a: {b: [1, 3]} # c\n",
            ),
            ("nothing in braces", "{a:\n}\n", "a", "[1]\n", "{a: [1]\n}\n"),
            (
                "word that needs quotes in brackets",
                "a: [b]\n",
                "a[0]",
                "http://x/?a=b\n",
                "a: [\"http://x/?a=b\"]\n",
            ),
            (
                "word that needs quotes in brackets, with a comment",
                "a: [\n  b\n]\n",
                "a[0]",
                "http://x/?a=b # c\n",
                "a: [\n  \"http://x/?a=b\" # c\n]\n",
            ),
            // with quotes no program would see the line break that some know
            (
                "word with an old line break in brackets",
                "a: [b]\n",
                "a[0]",
                ":c\u{85}d\n",
                "a: [:c\u{85}d]\n",
            ),
            (
                "text over two lines in brackets",
                "a: [b]\n",
                "a[0]",
                "\n?c\nd\n",
                "a: [\"?c d\"]\n",
            ),
            ("tag in brackets", "a: [b]\n", "a[0]", "!x\n", "a: [!x ]\n"),
            (
                "word in a JSON file",
                "{\"a\": \"b\"}\n",
                "a",
                "1.2.3\n",
                "{\"a\": \"1.2.3\"}\n",
            ),
            (
                "lines of a new map in a JSON file",
                "{\"a\": {}}\n",
                "a",
                "{\n  \"b\": 1\n}\n",
                "{\"a\": {\n  \"b\": 1\n}}\n",
            ),
            (
                "tab in front of the value",
                "a:\n \tb # c\nd: 1\n",
                "a",
                "x # c\n",
                "a:\n \tx # c\nd: 1\n",
            ),
            (
                "whole document",
                "# c\na: 1\n",
                "",
                "# c\na: 2\n# d\n",
                "# c\na: 2\n# d\n",
            ),
        ] {
            let found = replace(text, path, edited).unwrap_or_else(|problem| problem.to_string());
            assert_eq!(found, expected, "{name}");
        }
    }

    #[test]
    fn a_text_with_two_kinds_of_line_breaks_comes_back() {
        for text in ["a: 1\r\nb:\n  - 2\n", " |\na\r b\n", "a:\r  b: 1\n  c: 2\r\n"] {
            let tree = parse(text);
            for path in ["", "a", "b"].map(|path| path.parse::<Path>().unwrap()) {
                let Ok(shown) = tree.edit_text(0, &path) else { continue };
                let mut editor = Editor::new(&tree).unwrap();
                assert_eq!(editor.replace(0, &path, &shown).unwrap().text(), text, "{path}");
            }
        }
    }

    #[test]
    fn a_lone_end_mark_is_not_left() {
        let problem = replace("a: 1\n...\n", "", "# c\n").unwrap_err();
        assert_eq!(problem.code, "no-document", "{problem}");
    }

    #[test]
    fn the_first_of_several_documents_keeps_a_value() {
        let message = "only a comment is left, and that is not a document";
        let problem = replace("a: 1\n---\nb: 1\n", "", "# x\n").unwrap_err();
        assert_eq!(problem.to_string(), message);
        assert_eq!(
            replace("a: 1\n---\nb: 1\n", "", "# x\nnull\n").unwrap(),
            "# x\nnull\n---\nb: 1\n"
        );
        let with_mark = replace("---\na: 1\n---\nb: 1\n", "", "# x\n").unwrap();
        assert_eq!(with_mark, "---\n# x\n---\nb: 1\n");
    }

    #[test]
    fn mistakes_in_the_edited_text_change_nothing() {
        for (edited, expected) in [
            ("b: 1\nc: [\n", "line 2"),
            ("b: 1\n---\nc: 1\n", "more than one document"),
            ("b: *gone\n", "*gone"),
            ("%TAG !e! x:\n---\nb: 1\n", "start with %"),
        ] {
            let problem = replace("a:\n  b: 1\nc: 2\n", "a", edited).unwrap_err().to_string();
            assert!(problem.contains(expected), "{edited:?}: {problem}");
        }
    }
}
