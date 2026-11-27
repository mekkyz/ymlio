//! Renames keys. Only the characters of a key change, so everything else stays where it is.

use crate::change::{Action, Change, Edit};
use crate::editor::{Done, Editor, InDocument, notes_at_aliases, read_again};
use crate::entries::Places;
use crate::expected::{Checked, Expected, Item};
use crate::find::plural;
use crate::json;
use crate::lines::slice;
use crate::mentions::{is_key, is_name_of, key_around, names_entry};
use crate::parser::LONGEST_KEY;
use crate::path::{Path, Step};
use crate::problem::{Advice, Note, Problem, Result};
use crate::reader::{Meaning, read};
use crate::settings;
use crate::suggest::path_of;
use crate::template;
use crate::text::shown_name;
use crate::toml;
use crate::tree::{Kind, NodeId, Style, Tree};
use crate::write::{Spot, double_quoted, is_json, is_unsafe, parse_value, quoted_if_needed, single_quoted};
use std::collections::{HashMap, HashSet};

impl Editor<'_> {
    /// Gives the keys at these paths another name, all of them or none.
    pub fn rename(&mut self, places: &[(usize, Path)], name: &str) -> InDocument<&mut Self> {
        if self.is_toml() {
            return self.step_in_lines(&[(0, Path::default())], |text, _, _| toml::rename(text, places, name));
        }
        if let Some(settings) = self.settings() {
            let rename = |text: &str, _, _: &Path| settings::rename(settings, text, places, name);
            return self.step_in_lines(&[(0, Path::default())], rename);
        }
        self.step_in_documents(|text| {
            let key = |(document, path): &(usize, Path)| {
                let found = template::own_value(text, *document, path);
                let found = found.and_then(|found| named_key(text, found.value, path.clone()));
                found.map_err(|problem| (*document, problem))
            };
            let keys: Vec<_> = places.iter().map(key).collect::<InDocument<_>>()?;
            rename(text, keys, name)
        })
    }

    /// Gives the key on a line another name, also if its map has the same key twice. Lines and columns count from 1.
    pub fn rename_on_line(&mut self, line: usize, column: Option<usize>, name: &str) -> Result<&mut Self> {
        if self.is_toml() {
            let place = toml::parse_toml(self.text()).locate_key(line, column)?;
            return self.rename(&[place], name).map_err(|(_, problem)| problem);
        }
        if let Some(settings) = self.settings() {
            let done = self.step_in_lines(&[(0, Path::default())], |text, _, _| {
                settings::rename_on_line(settings, text, line, name)
            });
            return done.map_err(|(_, problem)| problem);
        }
        self.step(|text| {
            let value = text.tree.value_of_key(line, column)?;
            let key = named_key(text, value, path_of(text.tree, value))?;
            rename(text, vec![key], name).map_err(|(_, problem)| problem)
        })
    }
}

#[derive(Clone)]
pub(crate) struct Key {
    pub(crate) id: NodeId,
    pub(crate) map: NodeId,
    pub(crate) path: Path,
}

/// The key of a value, if it is one that can get another name.
pub(crate) fn named_key(places: &Places, value: NodeId, path: Path) -> Result<Key> {
    let tree = places.tree;
    let Some((id, map)) = places.entry_of(value).and_then(|entry| Some((entry.key?, entry.owner))) else {
        let message = format!("{} has no key, so it cannot be renamed", path.name());
        return Err(Problem::new("wrong-key", message, "").at(tree.place_of(value)));
    };
    let node = tree.node(id);
    let reason = if tree.is_merge_key(id) {
        "<< takes in other maps and is no name".to_string()
    } else if node.has_action {
        format!("only the template decides the name of {}", path.name())
    } else if node.style == Style::Empty {
        "this key has no text that could be replaced".to_string()
    } else if node.kind == Kind::Alias {
        format!(
            "this key is the alias *{0}, so its name is the text at &{0}",
            shown_name(tree.alias(id))
        )
    } else if matches!(node.style, Style::Literal | Style::Folded) || node.kind != Kind::Scalar {
        "this key is not written on one line".to_string()
    } else {
        return Ok(Key { id, map, path });
    };
    Err(Problem::new("wrong-key", reason, "").at(tree.place_of(id)))
}

pub(crate) fn rename(places: &Places, keys: Vec<Key>, name: &str) -> InDocument<Done> {
    let tree = places.tree;
    let document = |key: &Key| tree.node(key.id).document as usize;
    let keys: Vec<Key> = keys.into_iter().filter(|key| tree.value(key.id) != name).collect();
    let mut maps = HashSet::new();
    let has_anchor = keys.iter().any(|key| tree.node(key.id).anchor.is_some());
    let aliases = tree
        .roots()
        .filter(|_| has_anchor)
        .flat_map(|root| tree.aliases_below(root));
    let used: HashMap<NodeId, NodeId> = aliases
        .filter_map(|alias| Some((tree.anchors().target(alias)?, alias)))
        .collect();
    for key in &keys {
        let checked = check(places, key, name, maps.insert(key.map), &used);
        checked.map_err(|problem| (document(key), problem))?;
    }
    let (text, checked) = match written(places, &keys, name) {
        Ok(done) => done,
        // names the one that does not work
        Err(problem) => {
            let alone = |key: &Key| Some((document(key), written(places, std::slice::from_ref(key), name).err()?));
            return Err(keys.iter().find_map(alone).unwrap_or((0, problem)));
        }
    };
    // the same nodes as before, because only keys have other characters
    let after = read_again(&text, tree.syntax);
    refuse_equal_keys(tree, &after, &keys, name)?;
    let maps: Vec<NodeId> = keys.iter().map(|key| key.map).collect();
    let mut notes = notes_at_aliases(places, &maps, None, "gets the new key too");
    notes.extend(merge_notes((tree, &after), &keys, name));
    notes.extend(note_elsewhere((tree, &after), &keys));
    let change = |key: Key| Change {
        document: document(&key),
        path: key.path,
        action: Action::Rename(name.to_string()),
    };
    Ok(Done {
        changes: keys.into_iter().map(change).collect(),
        notes,
        checked,
        text,
    })
}

/// In quotes if it is not a simple word.
pub(crate) fn shown(name: &str) -> String {
    Path::from_iter([Step::Key(name.to_string())]).to_string()
}

fn cannot(tree: &Tree, key: &Key, reason: &str) -> Problem {
    let message = format!("{} cannot be renamed: {reason}", key.path);
    Problem::new("wrong-key", message, "").at(tree.place_of(key.id))
}

/// `used` has an alias for each anchor.
fn check(places: &Places, key: &Key, name: &str, is_first: bool, used: &HashMap<NodeId, NodeId>) -> Result<()> {
    let tree = places.tree;
    check_name(places, name)?;
    let same = tree
        .entries(key.map)
        .find(|(other, _)| *other != key.id && tree.node(*other).kind == Kind::Scalar && tree.value(*other) == name);
    if let Some((same, _)) = same {
        let line = tree.place_of(same).line;
        let reason = format!("the key {} is there already, on line {line}", shown(name));
        return Err(Problem {
            hint: "delete that one first, or choose another name".into(),
            ..cannot(tree, key, &reason)
        });
    }
    if !is_first {
        return Err(cannot(tree, key, "another key of the same map would get this name too"));
    }
    if let Some(alias) = used.get(&key.id) {
        let line = tree.place_of(*alias).line;
        let reason = format!("line {line} uses the anchor &{} of this key", tree.alias(*alias));
        return Err(Problem {
            hint: "change that line first".into(),
            ..cannot(tree, key, &reason)
        });
    }
    // such as !!int in front of 200
    let tag = tree.tag(key.id);
    let is_number = |tag: &str| tag != Meaning::Text.tag() && tag.starts_with("tag:yaml.org,2002:");
    if tree.node(key.id).tag.is_some() && is_number(&tag) && read(name).yaml12.tag() != tag {
        return Err(cannot(tree, key, "the new name does not fit the tag of this key"));
    }
    Ok(())
}

/// Refuses a name that would start an action of a template.
pub(crate) fn check_name(places: &Places, name: &str) -> Result<()> {
    template::check_new_text(places, name).map_err(|problem| Problem {
        message: problem.message.replacen("the new value", "the new key", 1),
        ..problem
    })
}

/// `1.1` and `1.10` are the same key, and so are a text and its alias.
fn refuse_equal_keys(tree: &Tree, after: &Tree, keys: &[Key], name: &str) -> InDocument<()> {
    let renamed = |id: NodeId| keys.iter().find(|key| key.id == id);
    for twins in after.double_keys() {
        for (id, other) in [(twins.second, twins.first), (twins.first, twins.second)] {
            let Some(key) = renamed(id) else { continue };
            let line = tree.place_of(other).line;
            let written = tree.raw(tree.node(other).span);
            let reason = format!(
                "programs read {} as the same key as {written} on line {line}",
                shown(name)
            );
            return Err((tree.node(id).document as usize, cannot(tree, key, &reason)));
        }
    }
    Ok(())
}

fn written(places: &Places, keys: &[Key], name: &str) -> Result<(String, Checked)> {
    let tree = places.tree;
    let is_double = |key: &Key| tree.node(key.id).style == Style::Double;
    let is_json = keys.iter().any(is_double) && is_json(places);
    let text = |key: &Key| key_text(places, key, name, is_json);
    let as_before = keys.iter().map(text).collect();
    // such as a dash with a blank in front of the colon
    let quoted = |key: &Key| match tree.node(key.id).style {
        Style::Plain => double_quoted(name),
        _ => text(key),
    };
    let in_quotes = keys.iter().map(quoted).collect();
    let ways: [Vec<String>; 2] = [as_before, in_quotes];
    let prove = |texts: &Vec<String>| {
        if texts.iter().any(|text| text.chars().count() > LONGEST_KEY) {
            let message = format!("a key longer than {LONGEST_KEY} characters is refused by many programs");
            return Err(Problem::new("long-key", message, ""));
        }
        // an anchor and a tag stay in front of the key
        let whole = |(key, text): (&Key, &String)| {
            let node = tree.node(key.id);
            let number = node.document as usize;
            let start = slice(places.text, node.outer_start as usize, node.span.start as usize);
            let directives = if node.tag.is_some() && places.has_directives(number) {
                let start = places.region(number).span.start as usize;
                slice(places.text, start, places.after_start_mark(number)).to_string() + "\n"
            } else {
                String::new()
            };
            format!("{directives}{start}{text}")
        };
        let whole: Vec<String> = keys.iter().zip(texts).map(whole).collect();
        let trees: Vec<Tree> = whole.iter().map(|text| parse_value(text, tree.syntax)).collect();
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
pub(crate) fn key_text(places: &Places, key: &Key, name: &str, is_json: bool) -> String {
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

/// True for 201 in place of 200, which is a number and stays one. Not for 0201 or 2.10, which programs read as another text.
pub(crate) fn is_same_type(tree: &Tree, old: NodeId, text: &str) -> bool {
    let node = tree.node(old);
    let reading = read(text);
    let is_exact = match reading.yaml12 {
        Meaning::Integer(Some(number)) => number.to_string() == text,
        Meaning::Float(number) => number.to_string() == text,
        Meaning::Boolean(is_true) => is_true.to_string() == text,
        Meaning::Null => matches!(text, "null" | "~"),
        _ => false,
    };
    node.style == Style::Plain
        && node.tag.is_none()
        && is_exact
        && !reading.is_ambiguous()
        && reading.yaml12.tag() == tree.tag(old)
}

/// The new name can hide a key that comes from `<<`, or let one count, in each map that takes in a renamed key.
fn merge_notes((tree, after): (&Tree, &Tree), keys: &[Key], name: &str) -> Vec<Note> {
    let mut names: Vec<_> = keys.iter().map(|key| tree.value(key.id)).collect();
    names.dedup();
    let own: HashSet<NodeId> = keys.iter().map(|key| key.map).collect();
    let mut notes: Vec<Note> = Vec::new();
    let maps = tree.roots().flat_map(|root| tree.below(root));
    for map in maps.filter(|id| tree.node(*id).kind == Kind::Map) {
        let Some((merge, _)) = tree.entries(map).find(|(key, _)| tree.is_merge_key(*key)) else {
            continue;
        };
        let value = |tree: &Tree, name: &str| match tree.child(map, &Step::Key(name.to_string())) {
            Ok(found) => Some(found.value),
            // a key that is there twice
            Err(problem) => (!problem.is_missing()).then_some(map),
        };
        let shown = |name: &str| path_of(after, map).join(Step::Key(name.to_string()));
        let is_own = own.contains(&map);
        for old in &names {
            let (before, now) = (
                [value(tree, old), value(tree, name)],
                [value(after, old), value(after, name)],
            );
            let ([old_before, new_before], [old_now, new_now]) = (before, now);
            let which = if is_own { "the" } else { "another" };
            let mut add = |message: String| {
                if !notes.iter().any(|note| note.message == message) {
                    notes.push(Note::new(message).at(tree.place_of(merge)));
                }
            };
            if old_before.is_some() && old_now.is_some() && old_before != old_now {
                add(format!("{} is now {which} one from <<", shown(old)));
            }
            if new_before.is_some() && new_before != new_now {
                add(if is_own {
                    format!("{} from << does not count any more", shown(name))
                } else {
                    format!("{} is now another one from <<", shown(name))
                });
            }
            if old_before.is_some() && old_now.is_none() && old_before != new_now {
                add(format!(
                    "{} is gone, because {} is there already",
                    shown(old),
                    shown(name)
                ));
            }
        }
    }
    notes
}

/// Another part of the file can use the old name, such as `depends_on`.
fn note_elsewhere((tree, after): (&Tree, &Tree), keys: &[Key]) -> Option<Note> {
    // the same key a second time in its map is no other place
    let twice = |key: &Key| tree.entries(key.map).map(|(key, _)| key).collect::<Vec<_>>();
    let left_out: HashSet<NodeId> = keys.iter().flat_map(twice).collect();
    let first = keys.first()?;
    let name = tree.value(first.id);
    let path = path_of(tree, first.id);
    // the note would tell what any other value is, also a password
    let can_be_told = |id: NodeId| is_key(tree, id) || is_name_of(tree, id) || names_entry(tree, id, key_around(&path));
    let is_name = |id: NodeId| {
        let is_same = tree.node(id).kind == Kind::Scalar && tree.value(id) == name;
        is_same && !left_out.contains(&id) && can_be_told(id)
    };
    let names = tree.roots().flat_map(|root| tree.below(root));
    let found = names.filter(|id| is_name(*id)).map(|id| (id, id));
    note_about((tree, after), &name, found)
}

/// Each place that was found, before the change and after it.
pub(crate) fn note_about(
    (tree, after): (&Tree, &Tree),
    name: &str,
    mut found: impl Iterator<Item = (NodeId, NodeId)>,
) -> Option<Note> {
    const MOST_SHOWN: usize = 5;
    let places: Vec<(NodeId, NodeId)> = found.by_ref().take(MOST_SHOWN).collect();
    let (first, _) = *places.first()?;
    let names: Vec<String> = places.iter().map(|(_, id)| path_of(after, *id).to_string()).collect();
    let more = match found.count() {
        0 => String::new(),
        count => format!(" and in {}", plural(count, "more place")),
    };
    let note = Note::new(format!("{} is also at {}{more}", shown(name), names.join(", ")));
    Some(note.at(tree.place_of(first)).advise(Advice::ChangeOthers))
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
    fn many_keys_on_one_line_change_quickly() {
        let start = std::time::Instant::now();
        let entry = |number: usize| format!("k{number}: {{old: {number}, text: \"{}\"}}", "x".repeat(300));
        let text = format!("{{{}}}\n", (0..6_000).map(entry).collect::<Vec<_>>().join(", "));
        let tree = parse(&text).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        let places: Vec<_> = (0..6_000)
            .map(|number| (0, format!("k{number}.old").parse().unwrap()))
            .collect();
        editor.rename(&places, "new").unwrap();
        assert_eq!(editor.finish().unwrap().text, text.replace("{old:", "{new:"));
        // more than a minute if each key looks for the end of the line
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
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
            ("200: x\n", "/200", "0201", "\"0201\": x\n"),
            ("1.5: x\n", "/1.5", "2.5", "2.5: x\n"),
            (
                "%TAG !e! tag:x,2000:\n---\n!e!q a: 1\n",
                "a",
                "b",
                "%TAG !e! tag:x,2000:\n---\n!e!q b: 1\n",
            ),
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
            (
                "a: &x b\nc: {*x : 1}\n",
                "/c/b",
                "this key is the alias *x, so its name is the text at &x",
            ),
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
        assert_eq!(on_line(3, Some(5), "d"), "a: 1\nb: 2\na: {d: 3}\n");
        assert!(on_line(3, None, "d").contains("line 3 has 2 keys: a (column 1), a.c (column 5)"));
        assert_eq!(on_line(1, None, "a2"), "a2: 1\nb: 2\na: {c: 3}\n");
        assert!(on_line(1, None, "b").contains("the key b is there already, on line 2"));
        assert!(on_line(9, None, "b").contains("there is no line 9"));
    }

    #[test]
    fn a_line_with_one_key_names_it_whatever_its_value_is() {
        for (text, line, expected) in [
            ("a:\n  b: [x]\n", 2, "a:\n  c: [x]\n"),
            ("b: [x, y]\n", 1, "c: [x, y]\n"),
            ("- b: &x !!seq [x, y]\n", 1, "- c: &x !!seq [x, y]\n"),
            (
                "{\"a\": [\n], \"b\": {\n  \"d\": 1\n}}\n",
                2,
                "{\"a\": [\n], \"c\": {\n  \"d\": 1\n}}\n",
            ),
        ] {
            let tree = parse(text).valid().unwrap();
            let mut editor = Editor::new(&tree).unwrap();
            let result = editor.rename_on_line(line, None, "c").map(drop);
            assert_eq!(shown(editor, result, text), expected);
        }
    }

    #[test]
    fn keys_that_programs_read_as_equal_are_refused() {
        for (text, path, name, expected) in [
            (
                "0x1F: a\n200: b\n",
                "/200",
                "31",
                "programs read 31 as the same key as 0x1F on line 1",
            ),
            ("~: a\nnull: b\nc: 5\n", "c", "d", "~: a\nnull: b\nd: 5\n"),
            (
                "k: &x web\nm:\n  *x : 1\n  db: 2\n",
                "m.db",
                "web",
                "the same key as *x on line 3",
            ),
            ("1: a\n2: b\n", "/2", "1", "the key 1 is there already, on line 1"),
            // quotes keep them apart
            ("1.1: a\n1.9: b\n", "/1.9", "1.10", "1.1: a\n\"1.10\": b\n"),
            ("true: a\nfalse: b\n", "/false", "True", "true: a\n\"True\": b\n"),
        ] {
            let found = rename(text, &[path], name);
            assert!(found.contains(expected), "{text} {name}: {found}");
        }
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
    fn notes_name_the_other_places_with_the_old_name() {
        let text = "s:\n  web: {}\n  db:\n    needs: [web]\nnets: {web: 1}\nx: a web\n";
        let expected = "# line 4, column 13: web is also at s.db.needs[0], nets.web\n";
        assert!(rename(text, &["s.web"], "front").ends_with(expected));
        let many = rename("a: 1\nneeds: [a, a, a, a, a, a, a]\n", &["a"], "z");
        assert!(
            many.ends_with("a is also at needs[0], needs[1], needs[2], needs[3], needs[4] and in 2 more places\n"),
            "{many}"
        );
        // the path after the change
        let found = rename("web:\n  name: web\n", &["web"], "front");
        assert!(
            found.ends_with("# line 2, column 9: web is also at front.name\n"),
            "{found}"
        );
        let text = "b: &b {old: 1}\nc: *b\n";
        let expected = "b: &b {new: 1}\nc: *b\n# line 2, column 4: the alias *b gets the new key too\n";
        assert_eq!(rename(text, &["b.old"], "new"), expected);
    }

    #[test]
    fn notes_name_each_map_that_reads_something_else_from_a_merge_key() {
        let one = "b: &b {old: 1, new: 2}\nc: {<<: *b, old: 3}\n";
        let two = "a: &a {old: 1}\nb: &b {old: 2, new: 3}\nc: {<<: [*a, *b]}\n";
        let own = "a: &a {old: 1}\nc: {<<: *a, new: 2}\n";
        let cases: &[(&str, &[&str], &[&str])] = &[
            (
                one,
                &["c.old"],
                &["c.old is now the one from <<", "c.new from << does not count any more"],
            ),
            (
                "b: &b {old: 1, old: 2}\nc: {<<: *b, old: 3}\n",
                &["c.old"],
                &["c.old is now the one from <<"],
            ),
            (
                two,
                &["a.old"],
                &["c.old is now another one from <<", "c.new is now another one from <<"],
            ),
            (own, &["a.old"], &["c.old is gone, because c.new is there already"]),
            (
                "c: {<<: {old: 1}, new: 2}\n",
                &["/c/<</old"],
                &["c.old is gone, because c.new is there already"],
            ),
            // nothing is left that could count
            ("b: &b {old: 1}\nc: {<<: *b, old: 3}\n", &["b.old", "c.old"], &[]),
            ("b: &b {old: 1}\nc: {<<: *b}\n", &["b.old"], &[]),
        ];
        for (text, paths, expected) in cases {
            let found = rename(text, paths, "new");
            let notes: Vec<_> = found
                .lines()
                .filter(|line| line.contains("<<") || line.contains("gone"))
                .collect();
            let notes: Vec<_> = notes
                .iter()
                .filter_map(|line| line.strip_prefix("# ")?.split_once(": "))
                .collect();
            assert_eq!(
                notes.iter().map(|(_, note)| *note).collect::<Vec<_>>(),
                *expected,
                "{text}"
            );
        }
    }
}
