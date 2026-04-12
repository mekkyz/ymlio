//! Finds out if two values are the same data, however they are written.

use super::number::Decimal;
use crate::reader::Meaning;
use crate::tree::{Kind, NodeId, Tree};
use std::borrow::Cow;
use std::collections::HashMap;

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
    /// Contains itself, or is too deep.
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
        let number = self.at_depth(tree, node, &mut known, 0);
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

    fn at_depth(&mut self, tree: &Tree, node: NodeId, known: &mut HashMap<NodeId, Number>, depth: usize) -> Number {
        let node = tree.resolve(node).unwrap_or(node);
        if let Some(number) = known.get(&node) {
            return *number;
        }
        let unknown = self.of_shape(Shape::Unknown);
        if depth > super::DEEPEST {
            return unknown;
        }
        // so that a value which contains itself comes to an end
        known.insert(node, unknown);
        let number = match tree.node(node).kind {
            Kind::Alias => unknown,
            Kind::Scalar => self.of_single(Single::of(tree, node, tree.reading(node).yaml12)),
            Kind::List => {
                let items: Vec<_> = tree.children(node).collect();
                let items = items
                    .into_iter()
                    .map(|item| self.at_depth(tree, item, known, depth + 1));
                let items = items.collect();
                self.of_shape(Shape::List(items))
            }
            Kind::Map => {
                let mut entries: Vec<(String, Number)> = Vec::new();
                for (key, value) in tree.entries(node) {
                    entries.push((
                        tree.value(key).into_owned(),
                        self.at_depth(tree, value, known, depth + 1),
                    ));
                }
                entries.sort();
                self.of_shape(Shape::Map(entries))
            }
        };
        let number = match tree.explicit_tag(node).filter(|_| tree.has_own_tag(node)) {
            Some(tag) => self.of_shape(Shape::Map(vec![(tag, number)])),
            None => number,
        };
        known.insert(node, number);
        number
    }
}
