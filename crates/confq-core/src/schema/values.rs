//! Finds out if two values are the same data, however they are written.

use super::number::Decimal;
use crate::reader::Meaning;
use crate::tree::{Kind, NodeId, Tree};
use std::borrow::Cow;
use std::collections::{HashMap, hash_map::Entry};

/// What a program gets for a single value.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum Single<'a> {
    Null,
    Boolean(bool),
    /// Without its value if that cannot be worked out, as for `.inf`.
    Number {
        is_whole: bool,
        value: Option<Decimal>,
    },
    Text(Cow<'a, str>),
}

impl<'a> Single<'a> {
    pub(super) fn of(tree: &'a Tree, node: NodeId, meaning: Meaning) -> Single<'a> {
        let text = tree.value(node);
        let number = |text: &str| Decimal::read(&text.replace('_', ""));
        match meaning {
            Meaning::Null => Single::Null,
            Meaning::Boolean(value) => Single::Boolean(value),
            Meaning::Integer(value) => {
                let value = value.map(|value| value.to_string());
                Single::Number {
                    is_whole: true,
                    value: number(value.as_deref().unwrap_or(&text)),
                }
            }
            Meaning::Float(rounded) => {
                let value = number(&text).or_else(|| Decimal::read(&rounded.to_string()));
                Single::Number {
                    is_whole: value.as_ref().is_some_and(Decimal::is_whole),
                    value,
                }
            }
            Meaning::Text | Meaning::Date | Meaning::Merge | Meaning::Default => Single::Text(text),
        }
    }
}

/// The same number for the same data.
pub(super) type Number = usize;

#[derive(PartialEq, Eq, Hash, Debug)]
enum Shape {
    Single(Single<'static>),
    List(Vec<Number>),
    Map(Vec<(String, Number)>),
    /// Contains itself.
    Unknown,
}

/// Gives every value a number. An alias costs no more than its name.
#[derive(Debug, Default)]
pub(super) struct Values {
    numbers: HashMap<Shape, Number>,
    /// For each file the numbers of its nodes.
    known: HashMap<usize, HashMap<NodeId, Number>>,
}

impl Values {
    pub(super) fn number(&mut self, tree: &Tree, file: usize, node: NodeId) -> Number {
        let mut known = self.known.remove(&file).unwrap_or_default();
        let unknown = self.of_shape(Shape::Unknown);
        let target = |node| tree.resolve(node).unwrap_or(node);
        let mut open = vec![(target(node), false)];
        while let Some((node, has_parts)) = open.pop() {
            if has_parts {
                let parts = parts(tree, node).map(|part| known.get(&target(part)).copied().unwrap_or(unknown));
                let parts = parts.collect();
                let number = self.of_node(tree, node, parts);
                known.insert(node, number);
            } else if let Entry::Vacant(entry) = known.entry(node) {
                // so that a value which contains itself comes to an end
                entry.insert(unknown);
                open.push((node, true));
                let first = open.len();
                open.extend(parts(tree, node).map(|part| (target(part), false)));
                open.get_mut(first..).unwrap_or_default().reverse();
            }
        }
        let number = known.get(&target(node)).copied().unwrap_or(unknown);
        self.known.insert(file, known);
        number
    }

    pub(super) fn forget(&mut self, file: usize) {
        self.known.remove(&file);
    }

    pub(super) fn of_single(&mut self, single: Single) -> Number {
        let single = match single {
            Single::Null => Single::Null,
            Single::Boolean(value) => Single::Boolean(value),
            Single::Number { is_whole, value } => Single::Number { is_whole, value },
            Single::Text(text) => Single::Text(Cow::Owned(text.into_owned())),
        };
        self.of_shape(Shape::Single(single))
    }

    fn of_shape(&mut self, shape: Shape) -> Number {
        let next = self.numbers.len();
        *self.numbers.entry(shape).or_insert(next)
    }

    /// The number of a value whose parts have theirs.
    fn of_node(&mut self, tree: &Tree, node: NodeId, parts: Vec<Number>) -> Number {
        let number = match tree.node(node).kind {
            Kind::Alias => self.of_shape(Shape::Unknown),
            Kind::Scalar => self.of_single(Single::of(tree, node, tree.reading(node).yaml12)),
            Kind::List => self.of_shape(Shape::List(parts)),
            Kind::Map => {
                let names = tree.entries(node).map(|(key, _)| tree.value(key).into_owned());
                let mut entries: Vec<(String, Number)> = names.zip(parts).collect();
                entries.sort();
                self.of_shape(Shape::Map(entries))
            }
        };
        match tree.explicit_tag(node).filter(|_| tree.has_own_tag(node)) {
            Some(tag) => self.of_shape(Shape::Map(vec![(tag, number)])),
            None => number,
        }
    }
}

/// The items of a list or the values of a map.
fn parts<'t>(tree: &'t Tree, node: NodeId) -> impl Iterator<Item = NodeId> + 't {
    let is_map = tree.node(node).kind == Kind::Map;
    let values = tree.entries(node).filter(move |_| is_map).map(|(_, value)| value);
    let is_list = tree.node(node).kind == Kind::List;
    values.chain(tree.children(node).filter(move |_| is_list))
}
