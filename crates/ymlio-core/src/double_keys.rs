//! Keys that are in a map twice.

use crate::problem::Problem;
use crate::reader::{Meaning, read};
use crate::text::excerpt;
use crate::tree::{Kind, NodeId, Tree};
use std::borrow::Cow;
use std::collections::HashMap;

/// Two keys of one map that mean the same.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DoubleKey {
    /// The first key.
    pub first: NodeId,
    /// The same key again. If a key is there three times, the third one is in a pair with the first one too.
    pub second: NodeId,
}

/// What makes two keys equal: `1` and `0x1` are the same, `1` and `"1"` are not.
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
    /// All keys that are in their map twice, in the order of the text. YAML does not allow it: some programs refuse the
    /// text, others take one of the two values without a word.
    ///
    /// Aliases are followed. Merge keys may be there more than once, and maps and lists as keys are not compared. In a
    /// template two keys can be right, if only one of them is written.
    ///
    /// ```
    /// let tree = ymlio_core::parse("port: 80\nname: web\n\"port\": 81\n").valid()?;
    /// let double = tree.double_keys();
    /// assert_eq!(tree.place(tree.node(double[0].first).span.start).line, 1);
    /// assert_eq!(tree.place(tree.node(double[0].second).span.start).line, 3);
    /// # Ok::<(), ymlio_core::Problem>(())
    /// ```
    pub fn double_keys(&self) -> Vec<DoubleKey> {
        let mut found = Vec::new();
        let mut known = HashMap::new();
        let roots = self.documents().iter().filter_map(|document| document.root);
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

    /// A problem for each of the [`double_keys`](Tree::double_keys), at the second key and with the line of the first.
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
        let [first, second] = [first, second].map(|key| self.place(self.node(key).span.start));
        let message = format!(
            "{what} is there twice, on line {} and on line {}",
            first.line, second.line
        );
        if self.is_template() {
            let message = format!("{message}, and only the template decides which one is written");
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
                "line 2, column 17: the key \"c\" is there twice, on line 2 and on line 2",
                "line 3, column 1: the key \"a\" is there twice, on line 1 and on line 3",
                "line 4, column 1: the key \"a\" is there twice, on line 1 and on line 4",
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
                "line 4, column 1: the key \"a\" is there twice, on line 2 and on line 4, and only the template decides which one is written"
            ]
        );
    }
}
