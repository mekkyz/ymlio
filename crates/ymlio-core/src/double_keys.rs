//! Duplicate keys.

use crate::problem::Problem;
use crate::reader::{Meaning, read};
use crate::text::excerpt;
use crate::tree::{Kind, NodeId, Tree};
use std::borrow::Cow;
use std::collections::HashMap;

/// Two equal keys of one map.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DoubleKey {
    /// The first key.
    pub first: NodeId,
    /// The repeated key. A third one is paired with the first one too.
    pub second: NodeId,
}

/// `1` and `0x1` are the same key, `1` and `"1"` are not.
#[derive(PartialEq, Eq, Hash, Debug)]
enum Identity<'tree> {
    Null,
    Boolean(bool),
    Integer(i128),
    Float(u64),
    Text(Cow<'tree, str>),
    Tagged(Cow<'static, str>, Cow<'tree, str>),
}

impl Tree<'_> {
    /// All duplicate keys in source order. Merge keys and collections as keys do not count.
    pub fn double_keys(&self) -> Vec<DoubleKey> {
        let mut found = Vec::new();
        let mut known = HashMap::new();
        let roots = self.roots();
        for map in roots.flat_map(|root| self.below(root)) {
            if self.node(map).kind != Kind::Map {
                continue;
            }
            known.clear();
            for (key, _) in self.entries(map) {
                let Some(identity) = self.identity(key) else { continue };
                let first = *known.entry(identity).or_insert(key);
                if first != key {
                    found.push(DoubleKey { first, second: key });
                }
            }
        }
        found.sort_by_key(|double| self.node(double.second).span.start);
        found
    }

    /// The keys of a map that are equal to one of them, in source order and without this one.
    pub(crate) fn twins(&self, map: NodeId, key: NodeId) -> Vec<NodeId> {
        let Some(identity) = self.identity(key) else {
            return Vec::new();
        };
        let keys = self.entries(map).map(|(other, _)| other);
        keys.filter(|other| *other != key && self.identity(*other).as_ref() == Some(&identity))
            .collect()
    }

    /// A problem for each of the [`double_keys`](Tree::double_keys).
    pub fn double_key_problems(&self) -> Vec<Problem> {
        let problem = |double: DoubleKey| {
            let name = match self.resolve(double.second) {
                Ok(key) => excerpt(&self.value(key)),
                Err(_) => String::new(),
            };
            self.double_key_problem(&format!("the key {name}"), double.first, double.second)
        };
        self.double_keys().into_iter().map(problem).collect()
    }

    pub(crate) fn double_key_problem(&self, what: &str, first: NodeId, second: NodeId) -> Problem {
        if let Some(problem) = self.key_and_section(first, second) {
            return problem;
        }
        let is_list = self.is_settings() && self.value(first).ends_with("[]");
        let [first, second] = [first, second].map(|key| self.place_of(key));
        if is_list {
            let message = format!(
                "{what} is on line {} and on line {}, because [] makes a list",
                first.line, second.line
            );
            return Problem::new("double-key", message, "'ymlio paths' shows all of its values").at(second);
        }
        let message = format!(
            "{what} appears twice, on line {} and on line {}",
            first.line, second.line
        );
        if self.is_template() {
            let message = format!("{message}, and only the template decides which one counts");
            return Problem::new("double-key", message, "change it in the template yourself").at(second);
        }
        Problem::new("double-key", message, "remove one of them").at(second)
    }

    fn identity(&self, key: NodeId) -> Option<Identity<'_>> {
        let key = self.resolve(key).ok()?;
        let node = self.node(key);
        if node.kind != Kind::Scalar || node.has_action || self.is_merge_key(key) {
            return None;
        }
        let (value, tag) = (self.value(key), self.tag(key));
        let meaning = read(&value).yaml12;
        if meaning.tag() != tag {
            return Some(if tag == Meaning::Text.tag() {
                Identity::Text(value)
            } else {
                Identity::Tagged(tag, value)
            });
        }
        Some(match meaning {
            Meaning::Null => Identity::Null,
            Meaning::Boolean(is_true) => Identity::Boolean(is_true),
            Meaning::Integer(Some(number)) => Identity::Integer(number),
            Meaning::Float(number) => Identity::Float(number.to_bits()),
            Meaning::Text => Identity::Text(value),
            _ => Identity::Tagged(tag, value),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::parse;

    fn doubles(text: &str) -> Vec<String> {
        let tree = parse(text).valid().unwrap();
        tree.double_key_problems().iter().map(ToString::to_string).collect()
    }

    #[test]
    fn double_keys_have_both_places() {
        assert_eq!(
            doubles("a: 1\nb: {c: 1, d: 2, c: 3}\n'a': 2\na: 3\n---\na: 4\n"),
            [
                "line 2, column 17: the key \"c\" appears twice, on line 2 and on line 2",
                "line 3, column 1: the key \"a\" appears twice, on line 1 and on line 3",
                "line 4, column 1: the key \"a\" appears twice, on line 1 and on line 4",
            ]
        );
        assert_eq!(doubles("a: 1\nb: 2\nc: [{a: 1}, {a: 1}]\n"), [""; 0]);
    }

    #[test]
    fn the_meaning_counts_and_not_the_writing() {
        for text in [
            "1: a\n0x1: b\n",
            "true: a\nTrue: b\n",
            "~: a\n: b\n",
            "1.0: a\n1.00: b\n",
            "a: &x 1\n? *x\n: 2\n1: 3\n",
            "&x a: 1\n*x : 2\n",
            "\"\\x61\": 1\na: 2\n",
            "!!str 1: a\n\"1\": b\n",
            "!own 1: a\n!own 1: b\n",
        ] {
            assert_eq!(doubles(text).len(), 1, "{text}");
        }
        for text in [
            "1: a\n\"1\": b\n",
            "1: a\n1.0: b\n",
            "true: a\nyes: b\n",
            "null: a\n\"null\": b\n",
            "a: 1\nA: 2\n",
            "a: &x {y: 1}\nb: &z {y: 2}\nc: {<<: *x, <<: *z}\n",
            "!own 1: a\n!other 1: b\n",
            "? *unknown\n: 1\n? *unknown\n: 2\n",
            "? [a]\n: 1\n? [b]\n: 2\n",
        ] {
            assert_eq!(doubles(text), [""; 0], "{text}");
        }
    }

    #[test]
    fn in_a_template_both_keys_can_be_right() {
        assert_eq!(doubles("{{- if .x }}\n{{ .y }}: 1\n{{ .y }}: 2\n{{- end }}\n"), [""; 0]);
        let text = "{{- if .x }}\na: 1\n{{- else }}\na: 2\n{{- end }}\n";
        assert_eq!(
            doubles(text),
            [
                "line 4, column 1: the key \"a\" appears twice, on line 2 and on line 4, and only the template decides which one counts"
            ]
        );
    }
}
