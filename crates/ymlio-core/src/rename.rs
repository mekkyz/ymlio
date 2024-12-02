//! Renames keys. Only the characters of a key change, so everything else stays where it is.

use crate::change::{Action, Change, Edit};
use crate::editor::{Done, Editor, notes_at_aliases};
use crate::entries::Places;
use crate::expected::{Checked, Expected, Item};
use crate::find::plural;
use crate::json;
use crate::path::{Path, Step};
use crate::problem::{Note, Problem, Result};
use crate::suggest::path_of;
use crate::template;
use crate::tree::{Kind, NodeId, Style, Tree};
use crate::write::{Spot, double_quoted, is_json, is_unsafe, parse_plain, quoted_if_needed, single_quoted};
use std::collections::HashSet;

/// A problem comes with the number of its document.
type InDocument<T> = std::result::Result<T, (usize, Problem)>;

impl Editor<'_> {
    /// Gives the keys at these paths another name, all of them or none.
    pub fn rename(&mut self, places: &[(usize, Path)], name: &str) -> InDocument<&mut Self> {
        self.step(|text| {
            let key = |(document, path): &(usize, Path)| {
                let found = template::own_value(text, *document, path);
                let found = found.and_then(|found| named_key(text, found.value));
                found.map_err(|problem| (*document, problem))
            };
            let keys: Vec<_> = places.iter().map(key).collect::<InDocument<_>>()?;
            rename(text, &keys, name)
        })
    }

    /// Gives the key on a line another name, also if its map has the same key twice. Lines and columns count from 1.
    pub fn rename_on_line(&mut self, line: usize, column: Option<usize>, name: &str) -> Result<&mut Self> {
        self.step(|text| {
            let value = text.tree.value_on_line(line, column)?;
            let key = named_key(text, value)?;
            let place = text.tree.place_of(key.id);
            if place.line != line {
                // such as a line of a text below |
                let path = path_of(text.tree, value);
                let message = format!("there is no key on line {line}, it belongs to {path}");
                let hint = format!("the key is on line {}", place.line);
                return Err(Problem::new("wrong-key", message, hint));
            }
            rename(text, &[key], name).map_err(|(_, problem)| problem)
        })
    }
}

#[derive(Clone, Copy)]
struct Key {
    id: NodeId,
    value: NodeId,
    map: NodeId,
}

/// The key of a value, if it is one that can get another name.
fn named_key(places: &Places, value: NodeId) -> Result<Key> {
    let tree = places.tree;
    let Some((id, map)) = places.entry_of(value).and_then(|entry| Some((entry.key?, entry.owner))) else {
        let message = format!("{} has no key, so it cannot be renamed", path_of(tree, value).name());
        return Err(Problem::new("wrong-key", message, "").at(tree.place_of(value)));
    };
    let node = tree.node(id);
    let reason = if tree.is_merge_key(id) {
        "<< takes in other maps and is no name".to_string()
    } else if node.has_action {
        format!("only the template decides the name of {}", path_of(tree, value).name())
    } else if node.style == Style::Empty {
        "this key has no text that could be replaced".to_string()
    } else if matches!(node.style, Style::Literal | Style::Folded) || node.kind != Kind::Scalar {
        "this key is not written on one line".to_string()
    } else {
        return Ok(Key { id, value, map });
    };
    Err(Problem::new("wrong-key", reason, "").at(tree.place_of(id)))
}

fn rename(places: &Places, keys: &[Key], name: &str) -> InDocument<Done> {
    let tree = places.tree;
    let document = |key: &Key| tree.node(key.id).document as usize;
    let keys: Vec<Key> = keys.iter().copied().filter(|key| tree.value(key.id) != name).collect();
    let mut maps = HashSet::new();
    for key in &keys {
        let checked = check(places, *key, name, maps.insert(key.map));
        checked.map_err(|problem| (document(key), problem))?;
    }
    let (text, checked) = match written(places, &keys, name) {
        Ok(done) => done,
        // names the one that does not work
        Err(problem) => {
            let alone = |key: &Key| Some((document(key), written(places, &[*key], name).err()?));
            return Err(keys.iter().find_map(alone).unwrap_or((0, problem)));
        }
    };
    let change = |key: &Key| Change {
        document: document(key),
        path: path_of(tree, key.value),
        action: Action::Rename(name.to_string()),
    };
    let maps: Vec<NodeId> = keys.iter().map(|key| key.map).collect();
    let mut notes = notes_at_aliases(places, &maps, "key");
    notes.extend(keys.iter().flat_map(|key| merge_notes(tree, *key, name)));
    notes.extend(note_elsewhere(tree, &keys));
    Ok(Done {
        text,
        checked,
        changes: keys.iter().map(change).collect(),
        notes,
    })
}

fn check(places: &Places, key: Key, name: &str, is_first: bool) -> Result<()> {
    let tree = places.tree;
    template::check_new_text(places, name).map_err(|problem| Problem {
        message: problem.message.replacen("the new value", "the new key", 1),
        ..problem
    })?;
    let same = tree
        .entries(key.map)
        .find(|(other, _)| *other != key.id && tree.node(*other).kind == Kind::Scalar && tree.value(*other) == name);
    if let Some((same, _)) = same {
        let line = tree.place_of(same).line;
        let path = path_of(tree, key.value);
        let message = format!("{path} cannot be renamed: the key {name} is there already, on line {line}");
        return Err(Problem::new("double-key", message, "").at(tree.place_of(key.id)));
    }
    if !is_first {
        let path = path_of(tree, key.value);
        let message = format!("{path} cannot be renamed: another key of the same map would get this name too");
        return Err(Problem::new("double-key", message, "").at(tree.place_of(key.id)));
    }
    if tree.node(key.id).anchor.is_some() {
        let mut aliases = tree.roots().flat_map(|root| tree.aliases_below(root));
        if let Some(alias) = aliases.find(|alias| tree.anchors().target(*alias) == Some(key.id)) {
            let line = tree.place_of(alias).line;
            let message = format!(
                "{} cannot be renamed: line {line} uses the anchor &{} of this key",
                path_of(tree, key.value),
                tree.alias(alias)
            );
            return Err(Problem::new("lost-anchor", message, "change that line first").at(tree.place_of(alias)));
        }
    }
    Ok(())
}

fn written(places: &Places, keys: &[Key], name: &str) -> Result<(String, Checked)> {
    let tree = places.tree;
    let is_double = |key: &Key| tree.node(key.id).style == Style::Double;
    let is_json = keys.iter().any(is_double) && is_json(places);
    let text = |key: &Key| key_text(places, *key, name, is_json);
    let as_before = keys.iter().map(text).collect();
    // such as a dash with a blank in front of the colon
    let quoted = |key: &Key| match tree.node(key.id).style {
        Style::Plain => double_quoted(name),
        _ => text(key),
    };
    let in_quotes = keys.iter().map(quoted).collect();
    let ways: [Vec<String>; 2] = [as_before, in_quotes];
    let prove = |texts: &Vec<String>| {
        // an anchor and a tag stay in front of the key
        let whole = |(key, text): (&Key, &String)| {
            let node = tree.node(key.id);
            let start = tree.text().get(node.outer_start as usize..node.span.start as usize);
            format!("{}{text}", start.unwrap_or_default())
        };
        let whole: Vec<String> = keys.iter().zip(texts).map(whole).collect();
        let trees: Vec<Tree> = whole.iter().map(|text| parse_plain(text)).collect();
        let mut expected = Expected::like(places);
        for ((key, text), new) in keys.iter().zip(texts).zip(&trees) {
            let node = tree.node(key.id);
            let is_text = node.anchor.is_none() && node.tag.is_none() && !is_same_type(tree, key.id, text);
            let item = if is_text { Item::Key(name) } else { Item::whole(new) };
            expected.replace(key.id, item);
        }
        let edits = keys.iter().zip(texts).map(|(key, text)| Edit {
            span: tree.node(key.id).span,
            text: text.clone(),
        });
        expected.prove(places, &edits.collect::<Vec<_>>())
    };
    let [first, second] = &ways;
    prove(first).or_else(|problem| prove(second).map_err(|_| problem))
}

/// The new key with the quotes of the old one. A text without quotes gets some if other programs would read something else.
fn key_text(places: &Places, key: Key, name: &str, is_json: bool) -> String {
    let tree = places.tree;
    let has_line = name.contains(|letter: char| letter.is_control() || is_unsafe(letter));
    match tree.node(key.id).style {
        Style::Double if is_json => json::string_for_file(name),
        Style::Double => double_quoted(name),
        Style::Single if !has_line => single_quoted(name),
        Style::Single => double_quoted(name),
        _ if is_same_type(tree, key.id, name) => name.to_string(),
        _ if places.is_flow(key.map) => quoted_if_needed(name, Spot::Brackets),
        _ => quoted_if_needed(name, Spot::Key),
    }
}

/// True for 201 in place of 200, which is a number and stays one.
fn is_same_type(tree: &Tree, old: NodeId, text: &str) -> bool {
    let node = tree.node(old);
    if node.style != Style::Plain || node.tag.is_some() || tree.is_tagged(old, "str") {
        return false;
    }
    let new = parse_plain(text);
    let root = new.first_root().filter(|_| new.problems().is_empty());
    root.is_some_and(|root| {
        new.node(root).style == Style::Plain && new.value(root) == text && new.tag(root) == tree.tag(old)
    })
}

/// A key that comes from `<<` counts only if the map does not have it itself.
fn merge_notes(tree: &Tree, key: Key, name: &str) -> Vec<Note> {
    let mut notes = Vec::new();
    let path = || path_of(tree, key.value);
    let merges = tree.entries(key.map).filter(|(key, _)| tree.is_merge_key(*key));
    for (merge, value) in merges {
        let has = |name: &str| {
            let maps = tree.merged_maps(value);
            maps.iter().any(|map| tree.child(*map, &Step::Key(name.into())).is_ok())
        };
        let place = tree.place_of(merge);
        if has(&tree.value(key.id)) {
            notes.push(Note::new(format!("{} is now the one from <<", path())).at(place));
        }
        if has(name) {
            let new = path()
                .split_last()
                .map(|(around, _)| around.join(Step::Key(name.into())));
            let new = new.unwrap_or_default();
            notes.push(Note::new(format!("{new} from << does not count any more")).at(place));
        }
    }
    notes
}

/// Another part of the file can use the old name, such as `depends_on`.
fn note_elsewhere(tree: &Tree, keys: &[Key]) -> Option<Note> {
    // the same key a second time in its map is no other place
    let twice = |key: &Key| tree.entries(key.map).map(|(key, _)| key).collect::<Vec<_>>();
    let left_out: HashSet<NodeId> = keys.iter().flat_map(twice).collect();
    let name = tree.value(keys.first()?.id);
    let is_name =
        |id: &NodeId| tree.node(*id).kind == Kind::Scalar && tree.value(*id) == name && !left_out.contains(id);
    let mut found = tree.roots().flat_map(|root| tree.below(root)).filter(is_name);
    let first = found.next()?;
    let more = match found.count() {
        0 => ", which stays as it is".to_string(),
        count => format!(" and in {}, which stay as they are", plural(count, "more place")),
    };
    let note = Note::new(format!("{name} is also at {}{more}", path_of(tree, first)));
    Some(note.at(tree.place_of(first)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn rename(text: &str, paths: &[&str], name: &str) -> String {
        let tree = parse(text).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        let places: Vec<_> = paths.iter().map(|path| (0, path.parse().unwrap())).collect();
        let result = editor.rename(&places, name).map(drop);
        shown(editor, result.map_err(|(_, problem)| problem), text)
    }

    fn shown(editor: Editor, result: Result<()>, text: &str) -> String {
        if let Err(problem) = result {
            assert_eq!(editor.text(), text, "a refused step changes nothing");
            return problem.to_string();
        }
        let changed = editor.finish().unwrap();
        let notes = changed.notes.iter().map(|note| format!("# {note}\n"));
        changed.text + &notes.collect::<String>()
    }

    #[test]
    fn only_the_characters_of_the_key_change() {
        for (text, path, name, expected) in [
            ("a:   1 # x\nb: 2\n", "a", "long", "long:   1 # x\nb: 2\n"),
            (
                "s:\n  web: # one\n    i: x\n\n  # two\n  db: {}\n",
                "s.web",
                "front",
                "s:\n  front: # one\n    i: x\n\n  # two\n  db: {}\n",
            ),
            ("{a: 1, b: {c: 2}}\n", "b.c", "d", "{a: 1, b: {d: 2}}\n"),
            ("- a: 1\n  b: |\n    x\n", "[0].b", "c", "- a: 1\n  c: |\n    x\n"),
            ("? a\n: 1\n", "a", "b", "? b\n: 1\n"),
            ("? a\n", "a", "b", "? b\n"),
            ("{a, b}\n", "a", "c", "{c, b}\n"),
            ("[a: 1]\n", "[0].a", "b", "[b: 1]\n"),
            ("a: &x\n  k: 1\nb: *x\n", "a", "c", "c: &x\n  k: 1\nb: *x\n"),
            ("&k a: 1\n", "a", "b", "&k b: 1\n"),
            ("!!str a: 1\n", "a", "b", "!!str b: 1\n"),
            ("a: 1\r\nb: 2\r\n", "b", "c", "a: 1\r\nc: 2\r\n"),
            ("\u{FEFF}a: 1", "a", "b", "\u{FEFF}b: 1"),
            ("a: 1\n", "a", "a", "a: 1\n"),
        ] {
            assert_eq!(rename(text, &[path], name), expected, "{text}");
        }
    }

    #[test]
    fn nothing_below_the_key_moves() {
        for below in [
            ": |\n      one\n\n        two\n  z: 1\n",
            ": >-\n   one\n   two\n",
            ": |2\n     one\n",
            ":\n  - x\n  - y: 1\n    z: |\n     t\n",
            ":\n      - x\n      # c\n      - [a,\n         b]\n  z: 1\n",
            ": one\n    two\n\n    three\n",
            ": \"one\n     two\"\n",
            ": {a: 1,\n        b: 2}\n",
            ":\n        k:   1\n\n        l: 2\n",
        ] {
            for name in ["x", "a-very-long-name"] {
                let text = |key: &str| format!("m:\n  {key}{below}");
                assert_eq!(rename(&text("some"), &["m.some"], name), text(name));
                let item = |key: &str| format!("- {key}{below}");
                assert_eq!(rename(&item("some"), &["[0].some"], name), item(name));
            }
        }
    }

    #[test]
    fn quotes_stay_and_a_text_stays_a_text() {
        for (text, path, name, expected) in [
            ("a: 1\n", "a", "no", "\"no\": 1\n"),
            ("a: 1\n", "a", "3.10", "\"3.10\": 1\n"),
            ("a: 1\n", "a", "x: y", "\"x: y\": 1\n"),
            ("a: 1\n", "a", "a.b/c-d", "a.b/c-d: 1\n"),
            ("a: 1\n", "a", "<<", "\"<<\": 1\n"),
            ("a: 1\n", "a", "ä b", "ä b: 1\n"),
            ("a: 1\n", "a", "x\ny", "\"x\\ny\": 1\n"),
            ("{a: 1}\n", "a", "x, y", "{\"x, y\": 1}\n"),
            ("'a': 1\n", "a", "it's", "'it''s': 1\n"),
            ("'a': 1\n", "a", "b", "'b': 1\n"),
            ("'a': 1\n", "a", "x\ty", "\"x\\ty\": 1\n"),
            ("\"a\": 1\n", "a", "b", "\"b\": 1\n"),
            ("{\"a\": 1}\n", "a", "x\"\\y", "{\"x\\\"\\\\y\": 1}\n"),
            // a number stays one, a text that looks like one gets quotes
            ("200: x\n", "/200", "201", "201: x\n"),
            ("200: x\n", "/200", "ok", "ok: x\n"),
            ("200: x\n", "/200", "2e1", "\"2e1\": x\n"),
            ("'200': x\n", "/200", "201", "'201': x\n"),
            ("true: x\n", "/true", "false", "false: x\n"),
        ] {
            assert_eq!(rename(text, &[path], name), expected, "{text} {name}");
        }
    }

    #[test]
    fn all_of_them_or_none() {
        let text = "a: {a: {b: 1}}\nc: {a: 2}\n";
        assert_eq!(rename(text, &["a", "a.a", "c.a"], "x"), "x: {x: {b: 1}}\nc: {x: 2}\n");
        let text = "- a : 1\n- 'a': 2\n";
        assert_eq!(rename(text, &["[0].a", "[1].a"], "-"), "- \"-\" : 1\n- '-': 2\n");
        let text = "s: {old: 1}\nt: {old: 1, new: 2}\n";
        let expected = "line 2, column 5: t.old cannot be renamed: the key new is there already, on line 2";
        assert_eq!(rename(text, &["s.old", "t.old"], "new"), expected);
    }

    #[test]
    fn what_cannot_be_renamed_is_explained() {
        for (text, path, expected) in [
            (
                "a: 1\nx: 2\n",
                "a",
                "a cannot be renamed: the key x is there already, on line 2",
            ),
            ("a: 1\n'x': 2\n", "a", "the key x is there already"),
            ("- a\n", "[0]", "[0] has no key, so it cannot be renamed"),
            ("a: 1\n", "", "the document has no key"),
            ("b: &b {a: 1}\nc: *b\n", "c.a", "c.a comes from the alias on line 2"),
            (
                "b: &b {a: 1}\nc:\n  <<: *b\n",
                "c.a",
                "c.a comes from the alias on line 3",
            ),
            (
                "b: &b {a: 1}\nc:\n  <<: *b\n",
                "/c/<<",
                "<< takes in other maps and is no name",
            ),
            (
                "&k a: 1\nb: *k\n",
                "a",
                "a cannot be renamed: line 2 uses the anchor &k of this key",
            ),
            ("? |\n  a\n: 1\n", "/a\n", "this key is not written on one line"),
            (": 1\n", "\"\"", "this key has no text that could be replaced"),
            ("a: 1\n", "b", "there is nothing at b"),
        ] {
            let found = rename(text, &[path], "x");
            assert!(found.contains(expected), "{text}: {found}");
        }
    }

    #[test]
    fn a_line_names_one_of_two_keys() {
        let text = "a: 1\nb: 2\na: {c: 3}\n";
        let on_line = |line, column, name: &str| {
            let tree = parse(text).valid().unwrap();
            let mut editor = Editor::new(&tree).unwrap();
            let result = editor.rename_on_line(line, column, name).map(drop);
            shown(editor, result, text)
        };
        assert_eq!(on_line(3, Some(1), "d"), "a: 1\nb: 2\nd: {c: 3}\n");
        assert_eq!(on_line(3, None, "d"), "a: 1\nb: 2\na: {d: 3}\n");
        assert_eq!(on_line(1, None, "a2"), "a2: 1\nb: 2\na: {c: 3}\n");
        assert!(on_line(1, None, "b").contains("the key b is there already, on line 2"));
        assert!(on_line(9, None, "b").contains("there is no line 9"));
    }

    #[test]
    fn a_line_names_only_the_key_on_it() {
        for (text, line, expected) in [
            (
                "a:\n  b: |\n    c: 1\n",
                3,
                "there is no key on line 3, it belongs to a.b",
            ),
            ("? a\n: 1\n", 2, "there is no key on line 2, it belongs to a"),
            ("a: one\n  two\n", 2, "there is no key on line 2, it belongs to a"),
        ] {
            let tree = parse(text).valid().unwrap();
            let mut editor = Editor::new(&tree).unwrap();
            let result = editor.rename_on_line(line, None, "x").map(drop);
            assert_eq!(shown(editor, result, text), expected);
        }
    }

    #[test]
    fn notes_name_the_old_name_and_what_a_merge_key_does() {
        let text = "s:\n  web: {}\n  db:\n    needs: [web]\nnets: {web: 1}\nx: a web\n";
        let expected =
            "# line 4, column 13: web is also at s.db.needs[0] and in 1 more place, which stay as they are\n";
        assert!(rename(text, &["s.web"], "front").ends_with(expected));
        let text = "b: &b {old: 1}\nc: *b\n";
        let expected = "b: &b {new: 1}\nc: *b\n# line 2, column 4: the alias *b gets the new key too\n";
        assert_eq!(rename(text, &["b.old"], "new"), expected);
        let text = "b: &b {old: 1, new: 2}\nc:\n  <<: *b\n  old: 3\n";
        let found = rename(text, &["c.old"], "new");
        assert!(
            found.contains("# line 3, column 3: c.old is now the one from <<\n"),
            "{found}"
        );
        assert!(
            found.contains("# line 3, column 3: c.new from << does not count any more\n"),
            "{found}"
        );
    }
}
