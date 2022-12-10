//! What the values of a text are after aliases and merge keys are put in, in numbers that can be compared between texts.

use super::side::Source;
use crate::problem::{Problem, Result};
use crate::reader::Form;
use crate::tree::{Kind, NodeId, Tree, Visit};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Merge keys can make a file grow without end.
const MOST_MERGED_ENTRIES: usize = 1_000_000;

/// A value for a program that reads the file. The layout, the order of keys and the names of anchors do not count.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Shape {
    Single {
        tag: String,
        value: String,
        form: Form,
    },
    /// An alias that leads to nothing, or into itself.
    Unknown(String),
    Map(String, Vec<(Name, usize)>),
    List(String, Vec<usize>),
}

/// A key as a number, and how often it was in its map before.
pub(super) type Name = (usize, usize);

/// Gives the same number to all values that are the same, also in different texts.
#[derive(Debug, Default)]
pub(super) struct FullMeanings(HashMap<Shape, usize>);

/// An entry of a map, its own one or one behind a merge key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct FullEntry {
    pub(super) name: Name,
    pub(super) key: NodeId,
    pub(super) value: NodeId,
}

/// The values of one text.
#[derive(Debug)]
pub(super) struct Full<'a> {
    tree: &'a Tree<'a>,
    numbers: HashMap<NodeId, usize>,
    maps: HashMap<NodeId, Rc<[FullEntry]>>,
    /// The nodes with an alias or a merge key in them.
    with_aliases: HashSet<NodeId>,
}

impl<'a> Full<'a> {
    /// Refuses a text that would become too large.
    pub(super) fn new(source: &Source<'a>, meanings: &mut FullMeanings) -> Result<Full<'a>> {
        let tree = source.tree;
        let mut full = Full {
            tree,
            numbers: HashMap::new(),
            maps: HashMap::new(),
            with_aliases: HashSet::new(),
        };
        let mut merged = 0;
        for visit in source.roots().into_iter().flat_map(|root| tree.walk(root)) {
            let (Visit::Enter(id) | Visit::Leave(id)) = visit;
            let node = tree.node(id);
            let is_start = matches!(visit, Visit::Enter(_));
            if is_start && node.is_collection() {
                continue;
            }
            let tag = || tree.tag(id).into_owned();
            let shape = match node.kind {
                Kind::Map => {
                    let entries = full.read_entries(id, &mut merged)?;
                    let numbers = entries.iter().map(|entry| (entry.name, full.number(entry.value)));
                    let mut numbers: Vec<_> = numbers.collect();
                    numbers.sort_unstable();
                    full.maps.insert(id, entries);
                    Shape::Map(tag(), numbers)
                }
                Kind::List => Shape::List(tag(), tree.children(id).map(|item| full.number(item)).collect()),
                Kind::Alias => {
                    full.mark(id);
                    let target = full.resolve(id);
                    if let Some(number) = full.numbers.get(&target).copied() {
                        full.numbers.insert(id, number);
                        continue;
                    }
                    Shape::Unknown(tree.alias(id).to_string())
                }
                Kind::Scalar => {
                    let tag = tag();
                    // all ways to write nothing are the same
                    let (value, form) = if tag.ends_with(":null") {
                        (String::new(), Form::Null)
                    } else {
                        (tree.value(id).into_owned(), tree.reading(id).form)
                    };
                    Shape::Single { tag, value, form }
                }
            };
            let next = meanings.0.len();
            let number = *meanings.0.entry(shape).or_insert(next);
            full.numbers.insert(id, number);
        }
        Ok(full)
    }

    /// Notes that all values around this one have an alias or a merge key in them.
    fn mark(&mut self, id: NodeId) {
        let mut next = Some(id);
        while let Some(id) = next.filter(|id| self.with_aliases.insert(*id)) {
            next = self.tree.parent(id);
        }
    }

    /// The value behind an alias, or the value itself.
    pub(super) fn resolve(&self, id: NodeId) -> NodeId {
        let target = self.tree.anchors().target(id);
        target.filter(|target| self.numbers.contains_key(target)).unwrap_or(id)
    }

    pub(super) fn number(&self, id: NodeId) -> usize {
        self.numbers.get(&id).copied().unwrap_or(usize::MAX)
    }

    pub(super) fn has_aliases_in(&self, id: NodeId) -> bool {
        self.with_aliases.contains(&id)
    }

    pub(super) fn has_aliases(&self) -> bool {
        !self.with_aliases.is_empty()
    }

    /// The entries of a map with those behind its merge keys. Its own ones win, then the first merge key.
    pub(super) fn entries(&self, map: NodeId) -> Rc<[FullEntry]> {
        self.maps.get(&map).cloned().unwrap_or_default()
    }

    fn read_entries(&mut self, map: NodeId, merged: &mut usize) -> Result<Rc<[FullEntry]>> {
        let tree = self.tree;
        let mut seen: HashMap<usize, usize> = HashMap::new();
        let (mut entries, mut sources) = (Vec::new(), Vec::new());
        for (key, value) in tree.entries(map) {
            if tree.is_merge_key(key)
                && let Some(maps) = self.merge_sources(value)
            {
                self.mark(key);
                sources.extend(maps);
                continue;
            }
            let number = self.number(key);
            let before = seen.entry(number).and_modify(|before| *before += 1).or_insert(0);
            let name = (number, *before);
            entries.push(FullEntry { name, key, value });
        }
        for source in sources {
            for entry in self.entries(source).iter() {
                *merged += 1;
                if *merged > MOST_MERGED_ENTRIES {
                    let place = tree.place(tree.node(map).span.start);
                    let message = "the merge keys (<<) give too many values to compare them";
                    return Err(Problem::new("too-large", message, "").at(place));
                }
                if seen.insert(entry.name.0, 0).is_none() {
                    entries.push(*entry);
                }
            }
        }
        Ok(entries.into())
    }

    /// The maps behind `<<`. `None` if this is a normal key.
    fn merge_sources(&self, value: NodeId) -> Option<Vec<NodeId>> {
        let value = self.resolve(value);
        match self.tree.node(value).kind {
            Kind::Map => Some(vec![value]),
            Kind::List => {
                let items = self.tree.children(value).map(|item| self.resolve(item));
                let items: Vec<_> = items.collect();
                let is_map = |item: &NodeId| self.tree.node(*item).kind == Kind::Map;
                items.iter().all(is_map).then_some(items)
            }
            Kind::Scalar | Kind::Alias => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;
    use crate::three_way::side::Meanings;

    fn numbers(texts: &[&str]) -> Vec<Option<usize>> {
        let mut meanings = FullMeanings::default();
        let number = |text: &&str| {
            let tree = parse(text);
            let source = Source::new(&tree, &mut Meanings::default());
            let full = Full::new(&source, &mut meanings).ok()?;
            let last = source.tree.children(source.roots()[0]).last().unwrap();
            Some(full.number(last))
        };
        texts.iter().map(number).collect()
    }

    #[test]
    fn aliases_and_merge_keys_are_put_in() {
        for same in [
            &["a: &x 1\nb: *x\n", "b: 1\n", "a: &x 1\nc: &y 1\nb: &z 1\n"][..],
            &[
                "a: &x {k: 1, n: 2}\nb: {<<: *x, n: 3}\n",
                "b: {n: 3, k: 1}\n",
                "a: &x {n: 3}\nc: &y {n: 4, k: 1}\nb: {<<: [*x, *y]}\n",
            ],
        ] {
            let found = numbers(same);
            assert!(
                found[0].is_some() && found.iter().all(|number| *number == found[0]),
                "{same:?}"
            );
        }
        let other = numbers(&[
            "b: 1\n",
            "b: \"1\"\n",
            "b: [1]\n",
            "b: *x\n",
            "b: &x [*x]\n",
            "b: {<<: 1}\n",
        ]);
        assert_eq!(other.iter().collect::<HashSet<_>>().len(), other.len());
    }

    #[test]
    fn a_file_that_explodes_is_refused() {
        let start: String = (0..1500).map(|key| format!("k{key}: 1, ")).collect();
        let maps = (1..1000).map(|map| format!("a{map}: &a{map} {{<<: *a{}, n{map}: 1}}\n", map - 1));
        let text = format!("a0: &a0 {{{start}}}\n{}", maps.collect::<String>());
        assert_eq!(numbers(&[&text]), [None]);
    }
}
