//! The three texts of a merge, and what their values mean in numbers that can be compared between them.

use crate::entries::Places;
use crate::reader::Form;
use crate::tree::{Kind, NodeId, Style, Tree, Visit};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

/// One of the two texts that were changed.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Side {
    /// The own one.
    Ours,
    /// The other one.
    Theirs,
}

impl Side {
    /// The other side.
    pub fn other(self) -> Side {
        match self {
            Side::Ours => Side::Theirs,
            Side::Theirs => Side::Ours,
        }
    }
}

/// The same thing from each of the three texts.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub(super) struct Three<Thing> {
    pub(super) base: Thing,
    pub(super) ours: Thing,
    pub(super) theirs: Thing,
}

impl<Thing> Three<Thing> {
    pub(super) fn new(base: Thing, ours: Thing, theirs: Thing) -> Three<Thing> {
        Three { base, ours, theirs }
    }

    pub(super) fn map<Other>(self, mut change: impl FnMut(Thing) -> Other) -> Three<Other> {
        Three::new(change(self.base), change(self.ours), change(self.theirs))
    }

    pub(super) fn zip<Other>(self, other: Three<Other>) -> Three<(Thing, Other)> {
        Three::new(
            (self.base, other.base),
            (self.ours, other.ours),
            (self.theirs, other.theirs),
        )
    }

    pub(super) fn as_ref(&self) -> Three<&Thing> {
        Three::new(&self.base, &self.ours, &self.theirs)
    }

    /// The same with ours and theirs the other way round.
    pub(super) fn swapped(self) -> Three<Thing> {
        Three::new(self.base, self.theirs, self.ours)
    }

    pub(super) fn of(self, side: Side) -> Thing {
        match side {
            Side::Ours => self.ours,
            Side::Theirs => self.theirs,
        }
    }

    pub(super) fn into_iter(self) -> impl Iterator<Item = Thing> {
        [self.base, self.ours, self.theirs].into_iter()
    }
}

impl<Thing> Three<Option<Thing>> {
    /// All three, if none is missing.
    pub(super) fn all(self) -> Option<Three<Thing>> {
        Some(Three::new(self.base?, self.ours?, self.theirs?))
    }
}

impl<Thing: PartialEq> Three<Thing> {
    /// The side that counts: the one that changed something. `None` if both did, in different ways.
    pub(super) fn decide(&self) -> Option<Side> {
        if self.ours == self.theirs || self.theirs == self.base {
            Some(Side::Ours)
        } else if self.ours == self.base {
            Some(Side::Theirs)
        } else {
            None
        }
    }

    pub(super) fn are_same(&self) -> bool {
        self.base == self.ours && self.ours == self.theirs
    }
}

/// Everything that decides what a value is for a program. The layout does not count.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Shape {
    Single {
        tag: String,
        value: String,
        form: Form,
        anchor: Option<String>,
    },
    Alias(String),
    Collection {
        kind: Kind,
        tag: String,
        anchor: Option<String>,
        children: Vec<usize>,
    },
}

/// Gives the same number to all values that are the same, also in different texts.
#[derive(Debug, Default)]
pub(super) struct Meanings(HashMap<Shape, usize>);

impl Meanings {
    fn number(&mut self, shape: Shape) -> usize {
        let next = self.0.len();
        *self.0.entry(shape).or_insert(next)
    }

    fn read(&mut self, tree: &Tree) -> HashMap<NodeId, usize> {
        let mut found = HashMap::new();
        let mut open: Vec<Vec<usize>> = Vec::new();
        let roots = tree.documents().iter().filter_map(|document| document.root);
        for visit in roots.flat_map(|root| tree.walk(root)) {
            let (Visit::Enter(id) | Visit::Leave(id)) = visit;
            let node = tree.node(id);
            let anchor = || tree.anchor(id).map(String::from);
            let shape = match visit {
                Visit::Enter(_) if node.is_collection() => {
                    open.push(Vec::new());
                    continue;
                }
                Visit::Leave(_) => Shape::Collection {
                    kind: node.kind,
                    tag: tree.tag(id).into_owned(),
                    anchor: anchor(),
                    children: open.pop().unwrap_or_default(),
                },
                Visit::Enter(_) if node.kind == Kind::Alias => Shape::Alias(tree.alias(id).to_string()),
                Visit::Enter(_) => single(tree, id, anchor()),
            };
            let number = self.number(shape);
            found.insert(id, number);
            if let Some(around) = open.last_mut() {
                around.push(number);
            }
        }
        found
    }
}

fn single(tree: &Tree, id: NodeId, anchor: Option<String>) -> Shape {
    let tag = tree.tag(id).into_owned();
    // all ways to write nothing are the same
    let (value, form) = if tag.ends_with(":null") {
        (String::new(), Form::Null)
    } else {
        (tree.value(id).into_owned(), tree.reading(id).form)
    };
    Shape::Single {
        tag,
        value,
        form,
        anchor,
    }
}

/// What a key means, and how often it was in its map before. Some files have a key twice, and the changes of both sides
/// must not mix there.
pub(super) type Key = (usize, usize);

/// One text with its values in numbers.
#[derive(Debug)]
pub(super) struct Source<'a> {
    pub(super) tree: &'a Tree<'a>,
    pub(super) places: Places<'a>,
    pub(super) text: &'a str,
    meanings: HashMap<NodeId, usize>,
    parts: RefCell<HashMap<NodeId, Rc<[u64]>>>,
}

fn hash(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

impl<'a> Source<'a> {
    pub(super) fn new(tree: &'a Tree<'a>, meanings: &mut Meanings) -> Source<'a> {
        Source {
            tree,
            places: Places::new(tree),
            text: tree.text(),
            meanings: meanings.read(tree),
            parts: RefCell::default(),
        }
    }

    /// The entries of a map with their keys in numbers.
    pub(super) fn entries(&self, map: NodeId) -> Vec<(Key, NodeId, NodeId)> {
        let mut seen: HashMap<usize, usize> = HashMap::new();
        let entry = |(key, value)| {
            let meaning = self.meaning(key);
            let number = seen.entry(meaning).and_modify(|number| *number += 1).or_insert(0);
            ((meaning, *number), key, value)
        };
        self.tree.entries(map).map(entry).collect()
    }

    /// Every single value in an item with its key, and every line of its blocks of text, in a fixed order.
    pub(super) fn parts(&self, item: NodeId) -> Rc<[u64]> {
        if let Some(parts) = self.parts.borrow().get(&item) {
            return Rc::clone(parts);
        }
        let mut parts = Vec::new();
        let mut key = None;
        for id in self.tree.below(item) {
            let node = self.tree.node(id);
            let is_key = key.is_none() && node.parent.is_some_and(|map| self.tree.node(map).kind == Kind::Map);
            if is_key && id != item {
                key = Some(self.meaning(id));
                continue;
            }
            let key = key.take();
            if node.is_collection() {
                continue;
            }
            if node.style == Style::Literal {
                let value = self.tree.value(id);
                let lines = value.lines().map(str::trim).filter(|line| !line.is_empty());
                parts.extend(lines.map(|line| hash((key, line))));
            } else {
                parts.push(hash((key, self.meaning(id))));
            }
        }
        parts.sort_unstable();
        let parts: Rc<[u64]> = parts.into();
        self.parts.borrow_mut().insert(item, Rc::clone(&parts));
        parts
    }

    pub(super) fn meaning(&self, id: NodeId) -> usize {
        self.meanings.get(&id).copied().unwrap_or(usize::MAX)
    }

    pub(super) fn roots(&self) -> Vec<NodeId> {
        self.tree
            .documents()
            .iter()
            .filter_map(|document| document.root)
            .collect()
    }

    /// All comments between two places, word by word.
    pub(super) fn comments(&self, start: usize, end: usize) -> Vec<&'a str> {
        let comments = self.places.comments_between(start, end).iter();
        comments.map(|comment| self.places.comment_text(comment)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    #[test]
    fn the_side_that_changed_something_counts() {
        for (base, ours, theirs, expected) in [
            (1, 1, 1, Some(Side::Ours)),
            (1, 2, 1, Some(Side::Ours)),
            (1, 1, 2, Some(Side::Theirs)),
            (1, 2, 2, Some(Side::Ours)),
            (1, 2, 3, None),
        ] {
            let three = Three::new(base, ours, theirs);
            assert_eq!(three.decide(), expected, "{three:?}");
            assert_eq!(three.swapped().swapped(), three);
        }
    }

    #[test]
    fn equal_values_have_equal_numbers_in_all_texts() {
        let (one, two) = (
            parse("a: [1, 'x', ~]\nb: &q on\nc: *q\n"),
            parse("a:\n  - 1\n  - x\n  -\nb: &q \"on\"\nc: *q\n"),
        );
        let mut meanings = Meanings::default();
        let (one, two) = (Source::new(&one, &mut meanings), Source::new(&two, &mut meanings));
        let values = |source: &Source| -> Vec<usize> {
            let map = source.roots()[0];
            let entries = source.tree.entries(map).flat_map(|(key, value)| [key, value]);
            entries.map(|id| source.meaning(id)).collect()
        };
        let (one, two) = (values(&one), values(&two));
        assert_eq!(one[..3], two[..3]);
        assert_ne!(one[3], two[3], "on means something else without quotes");
        assert_eq!(one[4..], two[4..]);
    }
}
