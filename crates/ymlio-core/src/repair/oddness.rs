//! How odd a repaired text looks. A text can be valid and still not be what somebody meant, for example if a key became a
//! part of the value above it.

use super::page::is_word;
use crate::tree::{Kind, NodeId, Style, Tree, Visit};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// The more lines were probably read in the wrong way, the larger the number. It only serves to compare two repairs of
/// the same text.
pub(super) fn oddness(tree: &Tree) -> u32 {
    let mut judge = Judge {
        tree,
        patterns: HashSet::new(),
        first_keys: HashSet::new(),
        columns: HashSet::new(),
        steps: HashMap::new(),
        points: 0,
    };
    for root in tree.documents().iter().filter_map(|document| document.root) {
        judge.look_at(root);
    }
    judge.add(judge.patterns.len(), 7);
    judge.add(judge.first_keys.len(), 5);
    judge.add(judge.columns.len(), 6);
    let usual = judge.steps.values().max().copied().unwrap_or(0);
    judge.add(judge.steps.values().sum::<usize>() - usual, 8);
    judge.add(tree.unknown_aliases().len(), 60);
    if !tree.is_template() {
        judge.add(tree.double_keys().len(), 100);
    }
    judge.points
}

struct Open<'tree> {
    /// The closest key above it.
    above: Cow<'tree, str>,
    is_map: bool,
    column: u32,
    /// It is an item of a list, and its first key has not come yet.
    is_new_item: bool,
    /// The last key, as long as its value has not come.
    key: Option<Cow<'tree, str>>,
    has_single: bool,
    has_collection: bool,
}

struct Judge<'tree, 'text> {
    tree: &'tree Tree<'text>,
    /// The key above, the key and what it holds. A right repair fits to the other parts of a file, so it needs fewer.
    patterns: HashSet<(Cow<'tree, str>, Cow<'tree, str>, Kind)>,
    /// The first keys of the items of a list. Items of the same kind mostly start with the same one.
    first_keys: HashSet<(Cow<'tree, str>, Cow<'tree, str>)>,
    /// How deep a map or a list is inside of others, and its column. One depth has few columns in a tidy file.
    columns: HashSet<(usize, u32)>,
    /// How often a map in a map starts so many columns further to the right.
    steps: HashMap<u32, usize>,
    points: u32,
}

impl<'tree> Judge<'tree, '_> {
    fn add(&mut self, count: usize, points: u32) {
        let count = u32::try_from(count).unwrap_or(u32::MAX);
        self.points = self.points.saturating_add(count.saturating_mul(points));
    }

    fn look_at(&mut self, root: NodeId) {
        let tree = self.tree;
        let mut open: Vec<Open<'tree>> = Vec::new();
        for visit in tree.walk(root) {
            let id = match visit {
                Visit::Enter(id) => id,
                Visit::Leave(_) => {
                    if let Some(list) = open.pop() {
                        self.add(usize::from(!list.is_map && list.has_single && list.has_collection), 25);
                    }
                    continue;
                }
            };
            let node = tree.node(id);
            if node.kind == Kind::Scalar {
                self.look_at_lines(id);
            }
            let above = match open.last_mut() {
                None => Cow::Borrowed(""),
                Some(list) if !list.is_map => {
                    list.has_collection |= node.is_collection();
                    list.has_single |= !node.is_collection();
                    list.above.clone()
                }
                Some(map) => match map.key.take() {
                    Some(key) => {
                        self.patterns.insert((map.above.clone(), key.clone(), node.kind));
                        let is_empty = node.style == Style::Empty && node.tag.is_none() && node.anchor.is_none();
                        self.add(usize::from(is_empty), 12);
                        key
                    }
                    None => {
                        let key = tree.value(id);
                        let is_odd = node.style == Style::Plain && (!is_word(&key) || key.starts_with('-'));
                        self.add(usize::from(is_odd), 25);
                        if std::mem::take(&mut map.is_new_item) {
                            self.first_keys.insert((map.above.clone(), key.clone()));
                        }
                        map.key = Some(key);
                        map.above.clone()
                    }
                },
            };
            if node.is_collection() {
                if node.style == Style::Block {
                    self.columns.insert((open.len(), node.indent));
                    let around = open.last().filter(|around| around.is_map && node.kind == Kind::Map);
                    if let Some(step) = around.and_then(|around| node.indent.checked_sub(around.column)) {
                        *self.steps.entry(step).or_default() += 1;
                    }
                }
                let is_new_item = open.last().is_some_and(|around| !around.is_map);
                open.push(Open {
                    above,
                    is_new_item,
                    is_map: node.kind == Kind::Map,
                    column: node.indent,
                    key: None,
                    has_single: false,
                    has_collection: false,
                });
            }
        }
    }

    /// Lines that look like keys or items, but belong to a text.
    fn look_at_lines(&mut self, id: NodeId) {
        let node = self.tree.node(id);
        // a block of text can hold YAML on purpose, but then it does so in all repairs
        let first_lines = match node.style {
            Style::Empty => return,
            Style::Literal | Style::Folded => 15,
            _ => 60,
        };
        let is_like_yaml = |line: &&str| {
            let line = line.trim_start();
            let is_key = line.split_once(':').is_some_and(|(key, value)| {
                is_word(key.trim_start_matches("- ")) && (value.is_empty() || value.starts_with(' '))
            });
            is_key || line.starts_with("- ")
        };
        let text = self.tree.raw(node.span);
        let count = text.lines().skip(1).filter(is_like_yaml).count();
        self.add(count.min(3), first_lines);
        // every line has to count for more than the pattern that is gone with it
        self.add(count, 15);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    #[test]
    fn the_text_that_was_meant_is_less_odd() {
        for (meant, odd) in [
            ("a: x\nb:\n  - 2\n", "a: x\n  - 2\nb:\n"),
            ("ports:\n  - 80\n  - 443\n", "ports:\n  - 80\n    - 443\n"),
            ("a: \"x\"\nb: 1\n", "a: \"x\nb: 1\"\n"),
            (
                "- name: a\n  port: 1\n- name: b\n  port: 2\n",
                "- name: a\n  port: 1\n- name: b\n- port: 2\n",
            ),
            ("a:\n  b: 1\nc: 2\n", "a:\nb: 1\nc: 2\n"),
            ("a: 1\nb: 2\n", "a: 1\na: 2\n"),
        ] {
            assert!(oddness(&parse(meant)) < oddness(&parse(odd)), "{odd}");
        }
    }
}
