//! Writes the data of a value as JSON, the way YAML 1.2 reads it.

use crate::json::string;
use crate::path::Path;
use crate::problem::{Problem, Result};
use crate::reader::{Meaning, read};
use crate::template;
use crate::text::excerpt;
use crate::toml::expression_in_json;
use crate::tree::{Kind, NodeId, Tree};
use crate::write::is_json_number;
use std::collections::{HashMap, HashSet};

/// Limit for all values of a text together, on top of ten times its size.
const MOST_WRITTEN: usize = 10 << 20;
/// What a look into a map behind a merge key costs, because it can have nothing new. A look at a key costs 1.
const COST_OF_MERGED: usize = 10;

/// Writes values of one text as JSON. Aliases and merge keys are followed.
#[derive(Debug)]
pub struct JsonWriter<'t> {
    tree: &'t Tree<'t>,
    /// How much may still be written.
    left: usize,
    lost_tags: HashSet<NodeId>,
}

/// What is left to write.
enum Task {
    Value(NodeId),
    /// What is in a block of HCL. The brackets around it are written already, or the path leads to the block itself.
    Block(NodeId),
    Text(String),
    Close(NodeId),
}

impl<'t> JsonWriter<'t> {
    /// For all values of this text, because the limit counts for them together.
    pub fn new(tree: &'t Tree<'t>) -> JsonWriter<'t> {
        JsonWriter {
            tree,
            left: MOST_WRITTEN + 10 * tree.text().len(),
            lost_tags: HashSet::new(),
        }
    }

    /// How many tags such as `!Ref` were inside of the values, where JSON has no place for them.
    pub fn lost_tags(&self) -> usize {
        self.lost_tags.len()
    }

    /// The data on one line. A block of HCL is a list also if there is only one, except at a path that ends with `[0]`. For
    /// anything else, the path is only for messages.
    pub fn write(&mut self, value: NodeId, path: &Path) -> Result<String> {
        let tree = self.tree;
        let value = tree.resolve(value)?;
        let mut written = String::new();
        let mut around = HashSet::new();
        let first = if tree.is_single_block(value) && !tree.is_only_block(value, path) {
            Task::Block(value)
        } else {
            Task::Value(value)
        };
        let mut tasks = vec![first];
        while let Some(task) = tasks.pop() {
            let before = written.len();
            match task {
                Task::Text(text) => written.push_str(&text),
                Task::Close(id) => {
                    around.remove(&id);
                    written.push(if tree.node(id).kind == Kind::Map { '}' } else { ']' });
                }
                Task::Value(id) if tree.is_single_block(id) => {
                    written.push('[');
                    tasks.extend([Task::Text("]".into()), Task::Block(id)]);
                }
                Task::Value(id) | Task::Block(id) => {
                    let id = tree.resolve(id)?;
                    if id != value && tree.has_own_tag(id) {
                        self.lost_tags.insert(id);
                    }
                    if !tree.node(id).is_collection() || tree.bare_action(id).is_some() {
                        written.push_str(&single_value(tree, id));
                    } else if around.insert(id) {
                        template::check_entries(tree, id, path)?;
                        written.push(if tree.node(id).kind == Kind::Map { '{' } else { '[' });
                        tasks.push(Task::Close(id));
                        tasks.extend(self.inside(id)?.into_iter().rev());
                    } else {
                        let name = tree.anchor(id).unwrap_or_default();
                        let message = format!("the anchor {name} contains itself, which JSON cannot show");
                        return Err(Problem::new("endless-alias", message, "").at(tree.place_of(id)));
                    }
                }
            }
            self.spend(written.len() - before, value)?;
        }
        Ok(written)
    }

    fn spend(&mut self, count: usize, value: NodeId) -> Result<()> {
        let Some(left) = self.left.checked_sub(count) else {
            let most = (MOST_WRITTEN + 10 * self.tree.text().len()) >> 20;
            let message = format!("as JSON, the values would become more than {most} MiB");
            let hint = "name a path that leads to less";
            return Err(Problem::new("too-large", message, hint).at(self.tree.place_of(value)));
        };
        self.left = left;
        Ok(())
    }

    fn inside(&mut self, collection: NodeId) -> Result<Vec<Task>> {
        let mut tasks = Vec::new();
        if self.tree.node(collection).kind == Kind::List {
            for item in self.tree.children(collection) {
                tasks.extend((!tasks.is_empty()).then(|| Task::Text(", ".into())));
                tasks.push(Task::Value(item));
            }
            return Ok(tasks);
        }
        for (key, value) in self.entries_with_merged(collection)? {
            let comma = if tasks.is_empty() { "" } else { ", " };
            tasks.push(Task::Text(format!("{comma}{}: ", string(&key))));
            tasks.push(Task::Value(value));
        }
        Ok(tasks)
    }

    /// The first entry with a name counts, in the order in which [`Tree::find`] looks for it.
    fn entries_with_merged(&mut self, map: NodeId) -> Result<Vec<(String, NodeId)>> {
        let tree = self.tree;
        let mut found = Vec::new();
        let mut names = HashSet::new();
        let mut visited = HashSet::new();
        let mut open = vec![map];
        while let Some(source) = open.pop() {
            if !visited.insert(source) {
                continue;
            }
            let mut own = HashMap::new();
            let mut merged = Vec::new();
            let mut merge_key = None;
            for (key, value) in tree.entries(source) {
                self.spend(1, map)?;
                if tree.is_merge_key(key) {
                    if let Some(first) = merge_key.replace(key) {
                        return Err(tree.double_key_problem("the merge key <<", first, key));
                    }
                    let maps = tree.merged_maps(value);
                    self.spend(maps.len() * COST_OF_MERGED, map)?;
                    let is_empty_list = |id| tree.node(id).kind == Kind::List && tree.node(id).first.is_none();
                    if !maps.is_empty() || tree.resolve(value).is_ok_and(is_empty_list) {
                        merged.extend(maps);
                        continue;
                    }
                }
                let name = key_name(tree, key);
                if let Some(first) = own.insert(name.clone(), key) {
                    let shown = match tree.node(key).kind {
                        Kind::Scalar => format!("the key {}", excerpt(&name)),
                        // it can have values in it
                        _ => "a key".into(),
                    };
                    return Err(tree.double_key_problem(&shown, first, key));
                }
                if names.insert(name.clone()) {
                    found.push((name, value));
                }
            }
            open.extend(merged.into_iter().rev());
        }
        Ok(found)
    }
}

/// A map or a list as a key is shown as it is written.
fn key_name(tree: &Tree, key: NodeId) -> String {
    let key = tree.resolve(key).unwrap_or(key);
    match tree.node(key).kind {
        Kind::Scalar if tree.is_expression_key(key) => expression_in_json(&tree.value(key)),
        Kind::Scalar => tree.value(key).into_owned(),
        _ => tree.raw(tree.node(key).span).to_string(),
    }
}

fn single_value(tree: &Tree, id: NodeId) -> String {
    match tree.type_in_hcl(id) {
        Some("expression") => return string(&expression_in_json(&tree.value(id))),
        Some("tag:yaml.org,2002:str") => return string(&tree.value(id)),
        Some("tag:yaml.org,2002:int" | "tag:yaml.org,2002:float") => {
            return number(&tree.value(id)).unwrap_or_else(|| string(&tree.value(id)));
        }
        // true, false and null
        Some(_) => return tree.value(id).into_owned(),
        None => {}
    }
    if let Some(action) = tree.bare_action(id) {
        return string(action);
    }
    let text = tree.value(id);
    if let Some(meaning) = tree.meaning_in_toml(id) {
        return match meaning {
            Meaning::Boolean(value) => value.to_string(),
            Meaning::Integer(Some(number)) => number.to_string(),
            Meaning::Float(_) => number(&text.replace('_', "")).unwrap_or_else(|| string(&text)),
            _ => string(&text),
        };
    }
    let meaning = match tree.explicit_tag(id).filter(|tag| tag != "!") {
        Some(tag) => {
            let reading = read(&text);
            let is_number = |meaning: &Meaning| matches!(meaning, Meaning::Integer(_) | Meaning::Float(_));
            let wants_number = [Meaning::Integer(None).tag(), Meaning::Float(0.0).tag()].contains(&tag.as_str());
            let mut meanings = [reading.yaml12, reading.yaml11].into_iter();
            let fits = |meaning: &Meaning| meaning.tag() == tag || wants_number && is_number(meaning);
            meanings.find(fits).unwrap_or(Meaning::Text)
        }
        None => tree.reading(id).yaml12,
    };
    match meaning {
        Meaning::Null => "null".into(),
        Meaning::Boolean(value) => value.to_string(),
        Meaning::Integer(Some(number)) if !is_json_number(&text) => number.to_string(),
        Meaning::Integer(_) | Meaning::Float(_) => number(&text).unwrap_or_else(|| string(&text)),
        _ => string(&text),
    }
}

/// The digits of the file, with a zero where JSON needs one. `None` for `.inf` and `.nan`, which JSON does not have.
fn number(word: &str) -> Option<String> {
    let (sign, digits) = match word.strip_prefix('-') {
        Some(digits) => ("-", digits),
        None => ("", word.strip_prefix('+').unwrap_or(word)),
    };
    let (number, exponent) = digits.split_at(digits.find(['e', 'E']).unwrap_or(digits.len()));
    let (whole, part) = number.split_once('.').unwrap_or((number, ""));
    let whole = Some(whole.trim_start_matches('0')).filter(|whole| !whole.is_empty());
    let dot = if part.is_empty() { "" } else { "." };
    let written = format!("{sign}{}{dot}{part}{exponent}", whole.unwrap_or("0"));
    Some(written).filter(|written| is_json_number(written))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;
    use crate::reader::TABLE;

    fn write(text: &str, path: &str) -> String {
        let tree = parse(text).valid().unwrap();
        let path = path.parse().unwrap();
        let found = tree.find(0, &path).unwrap();
        let written = JsonWriter::new(&tree).write(found.value, &path);
        written.unwrap_or_else(|problem| problem.to_string())
    }

    #[test]
    fn words_become_what_yaml_reads() {
        for (word, expected) in [
            ("1.10", "1.10"),
            ("-7", "-7"),
            ("+3", "3"),
            ("0123", "123"),
            ("0x1F", "31"),
            ("0o17", "15"),
            (
                "123456789012345678901234567890123456789012",
                "123456789012345678901234567890123456789012",
            ),
            ("-.5", "-0.5"),
            ("+01.50", "1.50"),
            ("5.", "5"),
            ("1.5e+3", "1.5e+3"),
            (".inf", "\".inf\""),
            ("-.INF", "\"-.INF\""),
            (".nan", "\".nan\""),
            ("~", "null"),
            ("", "null"),
            ("True", "true"),
            ("no", "\"no\""),
            ("2026-12-24", "\"2026-12-24\""),
            ("1_000", "\"1_000\""),
            ("'5'", "\"5\""),
            ("|\n  one\n  \"two\"", "\"one\\n\\\"two\\\"\\n\""),
            ("!Ref x", "\"x\""),
            ("!!str 5", "\"5\""),
            ("! 5", "\"5\""),
            ("!!int '5'", "5"),
            ("!!float 5", "5"),
            ("!!bool yes", "true"),
            ("!!null ''", "null"),
            ("!!int five", "\"five\""),
            ("!!binary aGk=", "\"aGk=\""),
            ("{{ name }}", "\"{{ name }}\""),
            ("[{b: {{ name }}}, []]", "[{\"b\": \"{{ name }}\"}, []]"),
        ] {
            assert_eq!(write(&format!("a: {word}\n"), "a"), expected, "{word}");
        }
        for word in TABLE.iter().flat_map(|row| row.examples) {
            let written = write(&format!("a: {word}\n"), "a");
            let is_right = match read(word).yaml12 {
                Meaning::Null => written == "null",
                Meaning::Boolean(value) => written == value.to_string(),
                Meaning::Integer(value) => written.parse().ok() == value,
                Meaning::Float(value) if value.is_finite() => written.parse() == Ok(value),
                _ => written == string(word),
            };
            assert!(is_right, "{word} becomes {written}");
        }
    }

    #[test]
    fn an_expression_of_hcl_is_written_as_terraform_does() {
        let text = "a \"b\" {\n  x = var.y # z\n  t = \"p-${var.z}\"\n  l = \"$${c} \\\"d\\\"\"\n  n = [1.50, 01, -2, 1e3]\n  \
                    m = { (var.k) = f({ g = 1 }), \"a-b\" = null, c : true, f(\"d\") = 1, 2 = 3, a.b = 4, a[\"b\"].c = 5, a/b = 6 }\n  h = <<-E\n    one\n      two\n  E\n  \
                    i { p = 1 }\n  j { p = 1 }\n  j {}\n}\n";
        let tree = crate::toml::parse_hcl(text).valid().unwrap();
        let written = |path: &str| {
            let path = path.parse().unwrap();
            let value = tree.find(0, &path).unwrap().value;
            JsonWriter::new(&tree).write(value, &path).unwrap()
        };
        let expected = "[{\"x\": \"${var.y}\", \"t\": \"p-${var.z}\", \"l\": \"$${c} \\\"d\\\"\", \"n\": [1.50, 1, -2, 1e3], \
                        \"m\": {\"${(var.k)}\": \"${f({ g = 1 })}\", \"a-b\": null, \"c\": true, \"${f(\\\"d\\\")}\": 1, \"2\": 3, \"a.b\": 4, \"a[\\\"b\\\"].c\": 5, \"${a/b}\": 6}, \"h\": \"one\\n  two\\n\", \
                        \"i\": [{\"p\": 1}], \"j\": [{\"p\": 1}, {}]}]";
        assert_eq!(written("a.b"), expected);
        assert_eq!(
            written("a.b[0]"),
            expected.trim_start_matches('[').trim_end_matches(']')
        );
        assert_eq!(written("a"), format!("{{\"b\": {expected}}}"));
        assert_eq!(written(""), format!("{{\"a\": {{\"b\": {expected}}}}}"));
        for (path, expected) in [
            ("a.b.i", "[{\"p\": 1}]"),
            ("a.b.i[0]", "{\"p\": 1}"),
            ("a.b.j", "[{\"p\": 1}, {}]"),
            ("a.b.j[1]", "{}"),
        ] {
            assert_eq!(written(path), expected, "{path}");
        }
    }

    #[test]
    fn aliases_and_merge_keys_are_followed() {
        let text = "x: &x {a: 1, b: 2}\ny: &y {b: 3, c: 4}\nall:\n  z: {<<: [*x, *y], a: 5}\n  v: *x\n  u: {<<: {<<: *y, d: 6}, '<<': no}\n  \
                    w: &w {<<: *w, e: 7}\n  s: {<<: [], a: 1}\n  t: {<<: 8, ? [f, g] : 9, ~: 10}\n";
        assert_eq!(
            write(text, "all"),
            "{\"z\": {\"a\": 5, \"b\": 2, \"c\": 4}, \"v\": {\"a\": 1, \"b\": 2}, \
             \"u\": {\"<<\": \"no\", \"d\": 6, \"b\": 3, \"c\": 4}, \"w\": {\"e\": 7}, \
             \"s\": {\"a\": 1}, \"t\": {\"<<\": 8, \"[f, g]\": 9, \"~\": 10}}"
        );
        let tree = parse(text);
        for (map, key) in ["z", "v", "u", "s"]
            .iter()
            .flat_map(|map| ["a", "b", "c", "d"].map(|key| (map, key)))
        {
            let path: Path = format!("all.{map}.{key}").parse().unwrap();
            let entry = tree
                .find(0, &path)
                .map(|found| format!("\"{key}\": {}", tree.value(found.value)));
            let written = write(text, &format!("all.{map}"));
            assert_eq!(entry.is_ok(), written.contains(&format!("\"{key}\"")), "{path}");
            assert!(entry.is_err() || written.contains(&entry.unwrap()), "{path}");
        }
    }

    #[test]
    fn what_json_cannot_hold_is_an_error_without_a_value() {
        for (text, expected) in [
            (
                "a: {b: secret, c: 1,\n  b: secret}\n",
                "line 2, column 3: the key \"b\" appears twice, on line 1 and on line 2",
            ),
            (
                "a:\n  1: secret\n  '1': secret\n",
                "line 3, column 3: the key \"1\" appears twice, on line 2 and on line 3",
            ),
            (
                "a:\n  ? {b: secret}\n  : 1\n  ? {b: secret}\n  : 2\n",
                "line 4, column 5: a key appears twice, on line 2 and on line 4",
            ),
            (
                "b: &b secret\na:\n  *b : 1\n  *b : 2\n",
                "line 4, column 3: a key appears twice, on line 3 and on line 4",
            ),
            (
                "a: {a-key-with-more-than-30-letters: 1, a-key-with-more-than-30-letters: 2}\n",
                "line 1, column 41: the key \"a-key-with-more-than-30-letter...\" appears twice, on line 1 and on line 1",
            ),
            (
                "a:\n  <<: {b: secret}\n  <<: {b: 1}\n",
                "line 3, column 3: the merge key << appears twice, on line 2 and on line 3",
            ),
            (
                "a: &loop [secret, *loop]\n",
                "line 1, column 10: the anchor loop contains itself, which JSON cannot show",
            ),
            (
                "{{ if .x }}{{ end }}\na:\n  b: secret\n  {{- if .y }}\n  c: secret\n  {{- end }}\n",
                "line 4, column 3: a: the template action {{- if .y }} on line 4 belongs to this value, so only the template \
                 decides what it is",
            ),
            (
                "{{ if .x }}{{ end }}\na:\n  b: secret\n  c:\n    {{- toYaml .y | nindent 4 }}\n",
                "line 5, column 5: a: the template action {{- toYaml .y | nindent 4 }} on line 5 can add something to this \
                 value, so only the template decides what it is",
            ),
        ] {
            assert_eq!(write(text, "a"), expected, "{text}");
        }
        let actions = "{{ if .x }}\na:\n  b: {{ .Values.b }}\n{{ end }}\n";
        assert_eq!(write(actions, "a"), "{\"b\": \"{{ .Values.b }}\"}");
        // nothing below a bracket can add to it
        let brackets = "a:\n  b: {}\n  c: [1]\n  {{- toYaml .y | nindent 2 }}\n";
        assert_eq!(write(brackets, "a.c"), "[1]");
    }

    #[test]
    fn a_few_aliases_cannot_fill_the_memory() {
        let mut text = String::from("a0: &a0 [lol, lol]\n");
        for number in 1..60 {
            let before = number - 1;
            text.push_str(&format!("a{number}: &a{number} [*a{before}, *a{before}]\n"));
        }
        let tree = parse(&text);
        let mut writer = JsonWriter::new(&tree);
        let path = Path::default();
        let values: Vec<_> = tree.children(tree.first_root().unwrap()).collect();
        // each value alone would be small enough
        let written = values.iter().map(|value| writer.write(*value, &path));
        let written: Vec<_> = written.take_while(Result::is_ok).flatten().collect();
        let sum: usize = written.iter().map(String::len).sum();
        assert!((5 << 20..=11 << 20).contains(&sum), "{sum}");
        assert!(written.iter().all(|value| value.len() < 9 << 20));
        // maps that take over many others, all with the same key or with none
        for (map, count) in [("{a: 1}", 20_000), ("{}", 1500)] {
            let sources = format!("  - {map}\n").repeat(count);
            let users = "  - {<<: *all}\n".repeat(count);
            let found = write(&format!("all: &all\n{sources}users:\n{users}"), "users");
            assert!(
                found.contains("as JSON, the values would become more than 1"),
                "{found:.200}"
            );
        }
    }

    #[test]
    fn tags_inside_of_a_value_are_counted() {
        let tree = parse("a: !Sub {b: !Ref x, c: !GetAtt [y, !!str z], d: ! 1}\n");
        let mut writer = JsonWriter::new(&tree);
        let path = "a".parse().unwrap();
        let value = tree.find(0, &path).unwrap().value;
        for _ in 0..2 {
            assert_eq!(
                writer.write(value, &path).unwrap(),
                "{\"b\": \"x\", \"c\": [\"y\", \"z\"], \"d\": \"1\"}"
            );
            assert_eq!(writer.lost_tags(), 2);
        }
    }
}
