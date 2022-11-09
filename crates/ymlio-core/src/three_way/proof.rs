//! The proof of a merge: the result is the base with exactly the changes of both sides. It reads the four texts again
//! and knows nothing about how the result was made.

use super::align::{pair_documents, pair_items};
use super::side::{Key, Side, Source, Three};
use super::steps::{Pairs, Step, divide_fully, steps};
use crate::entries::Entry;
use crate::expected::Checked;
use crate::lines::{lines, next_line, without_break};
use crate::problem::{Problem, Result};
use crate::proof::{MISTAKE, Proof};
use crate::sequence::common;
use crate::text::{Span, excerpt};
use crate::tree::{Kind, NodeId, Style};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::ops::Range;

/// Values that lie deeper are not compared entry by entry, because each level needs a piece of the stack.
pub(super) const DEEPEST: usize = 50;

/// A piece of the result with the places that it stands for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Covered {
    pub(super) from: Three<Span>,
    pub(super) after: Span,
}

/// What is said about a result, besides that both changes are in it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct Claims {
    /// Both sides changed these pieces, and one of them was taken.
    pub(super) undecided: Vec<Covered>,
    /// The side that was taken there.
    pub(super) taken: Option<Side>,
    /// Both sides changed something in these lines, and the result has both.
    pub(super) woven: Vec<Covered>,
    /// This side changed only the layout here, and the other one the data.
    pub(super) layout: Vec<(Covered, Side)>,
    /// Some lines have another indentation than before.
    pub(super) is_moved: bool,
}

/// Four texts and what is said about the last one.
pub(super) struct Merge<'a> {
    sources: Three<&'a Source<'a>>,
    after: &'a Source<'a>,
    claims: &'a Claims,
    /// The places of the conflicts, in their order.
    undecided: Three<Vec<Span>>,
    /// The nodes of the three texts with those that stand for them in the result.
    partners: RefCell<Three<HashMap<NodeId, NodeId>>>,
    /// A side has the same entries in another order.
    is_sorted_anew: Cell<bool>,
}

impl<'a> Merge<'a> {
    pub(super) fn new(sources: Three<&'a Source<'a>>, after: &'a Source<'a>, claims: &'a Claims) -> Merge<'a> {
        let spans = |find: fn(&Three<Span>) -> Span| -> Vec<Span> {
            let pieces = claims.undecided.iter().map(|piece| find(&piece.from));
            let mut spans: Vec<_> = pieces.filter(|span| !span.is_empty()).collect();
            spans.sort_unstable();
            spans
        };
        Merge {
            sources,
            after,
            claims,
            undecided: Three::new(
                spans(|from| from.base),
                spans(|from| from.ours),
                spans(|from| from.theirs),
            ),
            partners: RefCell::default(),
            is_sorted_anew: Cell::new(false),
        }
    }

    fn has_aliases(&self) -> bool {
        let anchors = self.after.tree.anchors();
        !anchors.are_unused() || !anchors.unknown().is_empty()
    }

    /// Notes which nodes a value of the result stands for, with everything in it.
    fn follow(&self, nodes: Three<Option<NodeId>>, after: NodeId) {
        if !self.has_aliases() {
            return;
        }
        let Three { base, ours, theirs } = &mut *self.partners.borrow_mut();
        let sources = self.sources;
        for (found, source, node) in [
            (base, sources.base, nodes.base),
            (ours, sources.ours, nodes.ours),
            (theirs, sources.theirs, nodes.theirs),
        ] {
            if let Some(node) = node {
                pair_up(source, node, self.after, after, found);
            }
        }
    }
}

/// Compares the result with the base and with both sides. A second parser has to read the same in all of them.
pub(super) fn prove(merge: &Merge) -> Result<Proof> {
    let trees = merge.sources.map(|source| source.tree).into_iter();
    let trees: Vec<_> = trees.chain([merge.after.tree]).collect();
    for tree in &trees {
        if let Some(problem) = tree.problems().first() {
            return Err(problem.clone());
        }
    }
    let documents = |side: Side| pair_documents(merge.sources.base, merge.sources.of(side));
    let pairs = (documents(Side::Ours), documents(Side::Theirs));
    merge.items(merge.sources.map(Source::roots), &pairs, &merge.after.roots(), 0)?;
    merge.aliases()?;
    merge.anchors()?;
    merge.pieces()?;
    let comments = merge.comments()?;
    merge.owners_of_comments()?;
    merge.lines()?;
    merge.places_of_lines()?;
    let nodes = merge.after.roots().into_iter();
    let nodes = nodes.map(|root| merge.after.tree.below(root).count()).sum();
    Proof::of(Checked { nodes, comments }, &trees)
}

/// Only counts the lines, for texts whose data nobody can read.
pub(super) fn prove_lines(merge: &Merge) -> Result<()> {
    merge.lines()
}

fn wrong(message: impl Into<String>) -> Problem {
    Problem::new("other-merge", message, MISTAKE)
}

/// How often something is in a text, and how often it was removed or added there compared with the base.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Number {
    now: usize,
    removed: usize,
    added: usize,
}

/// True if so many of something are right, where the three texts have it so often.
pub(super) fn is_right_sum(numbers: Three<usize>, after: usize) -> bool {
    let Three { base, ours, theirs } = numbers;
    let both = (ours + theirs).saturating_sub(base);
    // they can have added or removed the same or something else
    if ours == base || theirs == base {
        after == if ours == base { theirs } else { ours }
    } else if ours > base && theirs > base {
        (ours.max(theirs)..=both).contains(&after)
    } else if ours < base && theirs < base {
        (both..=ours.min(theirs)).contains(&after)
    } else {
        after == both
    }
}

/// The same for lines and words, which can be at several places.
fn is_right_number(numbers: Three<Number>, after: usize) -> bool {
    let is_right = is_right_sum(numbers.map(|number| number.now), after);
    let Three { base, ours, theirs } = numbers.map(|number| number.now);
    // a side can have removed it at one place and added it at another one
    let (one, two) = (numbers.ours, numbers.theirs);
    let added = one.added + two.added;
    let most = (base + added + one.removed.min(two.removed)).checked_sub(one.removed + two.removed);
    let fewest = (base + added).saturating_sub(one.removed + two.removed + one.added.min(two.added));
    let is_possible = most.is_some_and(|most| (fewest..=most).contains(&after));
    is_right || base > 1 && is_possible && (ours.min(theirs)..=ours.max(theirs)).contains(&after)
}

/// Counts words in their order, with what each side removed and added.
fn numbers<'w, Word: Eq + Hash + ?Sized>(all: &Three<Vec<&'w Word>>) -> Three<HashMap<&'w Word, Number>> {
    let side = |words: &[&'w Word], is_base: bool| {
        let mut found: HashMap<&'w Word, Number> = HashMap::new();
        for word in words {
            found.entry(word).or_default().now += 1;
        }
        if is_base {
            return found;
        }
        let same = common(&all.base, words);
        let (mut kept, mut kept_here) = (vec![false; all.base.len()], vec![false; words.len()]);
        for (one, two) in same {
            kept.get_mut(one).into_iter().for_each(|kept| *kept = true);
            kept_here.get_mut(two).into_iter().for_each(|kept| *kept = true);
        }
        for (word, _) in all.base.iter().zip(kept).filter(|(_, kept)| !kept) {
            found.entry(word).or_default().removed += 1;
        }
        for (word, _) in words.iter().zip(kept_here).filter(|(_, kept)| !kept) {
            found.entry(word).or_default().added += 1;
        }
        found
    };
    Three::new(side(&all.base, true), side(&all.ours, false), side(&all.theirs, false))
}

/// How often each item is there.
pub(super) fn count<Item: Eq + Hash>(items: impl Iterator<Item = Item>) -> HashMap<Item, usize> {
    let mut numbers = HashMap::new();
    items.for_each(|item| *numbers.entry(item).or_insert(0) += 1);
    numbers
}

/// True if one of these sorted pieces has a part of the range.
fn is_touched(pieces: &[Span], range: &Range<usize>) -> bool {
    let next = pieces.partition_point(|piece| piece.end as usize <= range.start);
    pieces.get(next).is_some_and(|piece| (piece.start as usize) < range.end)
}

impl<'a> Merge<'a> {
    fn taken(&self) -> Side {
        self.claims.taken.unwrap_or(Side::Ours)
    }

    /// True if one side was taken for these entries: each one that is there lies completely in such a piece.
    fn is_undecided(&self, entries: Three<Vec<Span>>) -> bool {
        let is_there = entries.as_ref().into_iter().any(|entries| !entries.is_empty());
        let all = entries.zip(self.undecided.as_ref());
        let is_inside = |(entries, pieces): (Vec<Span>, &Vec<Span>)| {
            let in_piece = |entry: &Span| {
                let next = pieces.partition_point(|piece| piece.end < entry.end);
                pieces.get(next).is_some_and(|piece| piece.contains(*entry))
            };
            entries.iter().all(in_piece)
        };
        is_there && all.into_iter().all(is_inside)
    }

    /// The places of some values in the three texts.
    fn outer(&self, nodes: &Three<Vec<NodeId>>) -> Three<Vec<Span>> {
        let outer = |source: &Source, nodes: &[NodeId]| nodes.iter().map(|id| source.tree.node(*id).outer()).collect();
        self.sources
            .zip(nodes.as_ref())
            .map(|(source, nodes)| outer(source, nodes))
    }

    fn has_undecided_inside(&self, nodes: Three<NodeId>) -> bool {
        let found = self.sources.zip(nodes).zip(self.undecided.as_ref());
        found
            .map(|((source, node), spans)| is_touched(spans, &source.tree.node(node).outer().range()))
            .into_iter()
            .any(|is_touched| is_touched)
    }

    // ---- the data

    /// Compares one value that all three texts have with the one of the result.
    fn values(&self, nodes: Three<NodeId>, after: NodeId, depth: usize) -> Result<()> {
        let meanings = self.sources.zip(nodes).map(|(source, node)| source.meaning(node));
        if !self.has_undecided_inside(nodes)
            && let Some(side) = meanings.decide()
        {
            self.follow(nodes.map(Some), after);
            return self.is_same(side, nodes.of(side), after);
        }
        if self.has_aliases() {
            let Three { base, ours, theirs } = &mut *self.partners.borrow_mut();
            base.insert(nodes.base, after);
            ours.insert(nodes.ours, after);
            theirs.insert(nodes.theirs, after);
        }
        let found = self.sources.zip(nodes).map(|(source, node)| source.tree.node(node));
        let new = self.after.tree.node(after);
        let has_kind = |kind: Kind| new.kind == kind && found.into_iter().all(|node| node.kind == kind);
        if depth > DEEPEST + 2 || !has_kind(new.kind) {
            return Err(self.both_changed(nodes));
        }
        let mark = |source: &Source, node: NodeId| {
            let anchor = source.tree.anchor(node).map(String::from);
            (source.tree.tag(node).into_owned(), anchor)
        };
        let marks = self.sources.zip(nodes).map(|(source, node)| mark(source, node));
        let side = marks.decide().ok_or_else(|| self.both_changed(nodes))?;
        if marks.of(side) != mark(self.after, after) {
            return Err(wrong("a tag or an anchor would be lost"));
        }
        match new.kind {
            Kind::Map => self.entries(nodes, after, depth),
            Kind::List => {
                let items = |source: &Source, node| source.tree.children(node).collect::<Vec<_>>();
                let three = self.sources.zip(nodes).map(|(source, node)| items(source, node));
                let pairs = |side: Side| {
                    let (other, items) = (self.sources.of(side), three.as_ref().of(side));
                    pair_items(self.sources.base, &three.base, other, items)
                };
                let pairs = (pairs(Side::Ours), pairs(Side::Theirs));
                self.items(three, &pairs, &items(self.after, after), depth)
            }
            Kind::Scalar if new.style == Style::Literal => self.text(nodes, after),
            Kind::Scalar | Kind::Alias => Err(self.both_changed(nodes)),
        }
    }

    fn both_changed(&self, nodes: Three<NodeId>) -> Problem {
        let place = self
            .sources
            .ours
            .tree
            .place(self.sources.ours.tree.node(nodes.ours).span.start);
        wrong("both sides changed this value in different ways").at(place)
    }

    fn is_same(&self, side: Side, expected: NodeId, after: NodeId) -> Result<()> {
        let source = self.sources.of(side);
        if source.meaning(expected) == self.after.meaning(after) {
            return Ok(());
        }
        let place = self.after.tree.place(self.after.tree.node(after).span.start);
        Err(wrong(format!("this value is not the one of {side:?}").to_lowercase()).at(place))
    }

    /// The entries of one map by their keys.
    fn entries_of(source: &Source, map: NodeId) -> HashMap<Key, (NodeId, NodeId)> {
        let entries = source.entries(map).into_iter();
        entries.map(|(key, name, value)| (key, (name, value))).collect()
    }

    fn entries(&self, maps: Three<NodeId>, after: NodeId, depth: usize) -> Result<()> {
        let all = self
            .sources
            .zip(maps)
            .map(|(source, map)| Self::entries_of(source, map));
        let found = Self::entries_of(self.after, after);
        let keys: HashSet<Key> = all.as_ref().into_iter().flat_map(HashMap::keys).copied().collect();
        let mut expected = 0;
        let mut undecided = HashSet::new();
        for key in keys {
            let entries = all.as_ref().map(|entries| entries.get(&key).copied());
            let new = found.get(&key).map(|(_, value)| *value);
            if let Some((name, _)) = found.get(&key) {
                self.follow(entries.map(|entry| entry.map(|(key, _)| key)), *name);
            }
            let values = entries.map(|entry| entry.map(|(_, value)| value));
            let meanings = self
                .sources
                .zip(values)
                .map(|(source, value)| value.map(|value| source.meaning(value)));
            let whole = |(source, entry): (&Source, Option<(NodeId, NodeId)>)| {
                let place = |(key, value)| Span {
                    start: source.tree.node(key).outer_start,
                    end: source.tree.node(value).span.end.max(source.tree.node(key).span.end),
                };
                entry.map(place).into_iter().collect::<Vec<_>>()
            };
            let is_undecided = self.is_undecided(self.sources.zip(entries).map(whole));
            if is_undecided {
                undecided.insert(key);
            }
            if let (Some(values), false) = (values.all(), is_undecided) {
                let new = new.ok_or_else(|| self.lost(key, &all))?;
                self.values(values, new, depth + 1)?;
                expected += 1;
                continue;
            }
            let side = if is_undecided {
                self.taken()
            } else {
                let both = || wrong("one side changed an entry, and the other one changed or removed it");
                meanings.decide().ok_or_else(both)?
            };
            match (values.of(side), new) {
                (Some(value), Some(new)) => {
                    self.follow(values, new);
                    self.is_same(side, value, new)?;
                    expected += 1;
                }
                (None, None) => {}
                (Some(_), None) => return Err(self.lost(key, &all)),
                (None, Some(new)) => {
                    let place = self.after.tree.place(self.after.tree.node(new).span.start);
                    return Err(wrong("an entry is there that should be gone").at(place));
                }
            }
        }
        if expected != found.len() {
            return Err(wrong("an entry comes from none of the two sides"));
        }
        self.order(maps, after, &undecided)
    }

    fn lost(&self, key: Key, all: &Three<HashMap<Key, (NodeId, NodeId)>>) -> Problem {
        let names = self.sources.zip(all.as_ref()).map(|(source, entries)| {
            let (key, _) = entries.get(&key)?;
            Some(excerpt(&source.tree.value(*key)))
        });
        let name = names.into_iter().flatten().next().unwrap_or_default();
        wrong(format!("the entry {name} would be lost"))
    }

    /// The keys have to stand in the order of the side that changed it.
    fn order(&self, maps: Three<NodeId>, after: NodeId, undecided: &HashSet<Key>) -> Result<()> {
        let keys = |source: &Source, map: NodeId| -> Vec<Key> {
            let keys = source.entries(map).into_iter().map(|(key, ..)| key);
            keys.filter(|key| !undecided.contains(key)).collect()
        };
        let all = self.sources.zip(maps).map(|(source, map)| keys(source, map));
        let new = keys(self.after, after);
        // a key that both added may stand where one of them has it
        let in_base: HashSet<Key> = all.base.iter().copied().collect();
        let in_ours: HashSet<Key> = all.ours.iter().copied().collect();
        let is_own = |key: &&Key| in_base.contains(key) || !in_ours.contains(key);
        let their_own: Vec<Key> = all.theirs.iter().filter(is_own).copied().collect();
        let is_like = |one: &[Key], two: &[Key]| {
            let [first, second] = [one, two].map(|keys| keys.iter().copied().collect::<HashSet<_>>());
            let one = one.iter().filter(|key| second.contains(key));
            one.eq(two.iter().filter(|key| first.contains(key)))
        };
        let changed = Three::new(false, !is_like(&all.ours, &all.base), !is_like(&all.theirs, &all.base));
        self.is_sorted_anew
            .set(self.is_sorted_anew.get() || changed.ours || changed.theirs);
        let is_right = match (changed.ours, changed.theirs) {
            (true, false) => is_like(&new, &all.ours),
            (false, true) => is_like(&new, &all.theirs),
            (false, false) | (true, true) => is_like(&new, &all.ours) && is_like(&new, &their_own),
        };
        if is_right {
            Ok(())
        } else {
            Err(wrong("the entries would stand in another order"))
        }
    }

    fn items(
        &self,
        lists: Three<Vec<NodeId>>,
        (ours, theirs): &(Pairs, Pairs),
        after: &[NodeId],
        depth: usize,
    ) -> Result<()> {
        let item = |side: Three<Option<&NodeId>>| side.map(Option::<&NodeId>::copied);
        let mut new = after.iter().copied();
        let mut gaps: Three<Vec<NodeId>> = Three::default();
        let mut in_gaps = Vec::new();
        let mut next = || new.next().ok_or_else(|| wrong("an item of a list would be lost"));
        for step in steps(lists.as_ref().map(Vec::len), ours, theirs) {
            let gap = match step {
                Step::Same(place) => {
                    let nodes = item(lists.as_ref().zip(place).map(|(list, place)| list.get(place)));
                    if let Some(nodes) = nodes.all() {
                        let after = next()?;
                        if self.is_undecided(self.outer(&nodes.map(|node| vec![node]))) {
                            self.follow(nodes.map(Some), after);
                            self.is_same(self.taken(), nodes.of(self.taken()), after)?;
                        } else {
                            self.values(nodes, after, depth + 1)?;
                        }
                    }
                    continue;
                }
                Step::Gap(gap) => gap,
            };
            for part in divide_fully(&gap, ours, theirs) {
                let items = lists
                    .as_ref()
                    .zip(part)
                    .map(|(list, range)| list.get(range).unwrap_or_default());
                let all = self.sources.zip(items);
                let meanings =
                    all.map(|(source, items)| items.iter().map(|item| source.meaning(*item)).collect::<Vec<_>>());
                let is_undecided = self.is_undecided(self.outer(&items.map(<[_]>::to_vec)));
                if !is_undecided {
                    let Three { base, ours, theirs } = &mut gaps;
                    base.extend(items.base);
                    ours.extend(items.ours);
                    theirs.extend(items.theirs);
                }
                let side = if is_undecided {
                    self.taken()
                } else {
                    let both = || wrong("both sides changed the same place of a list");
                    meanings.decide().ok_or_else(both)?
                };
                for item in items.of(side) {
                    let after = next()?;
                    if !is_undecided {
                        in_gaps.push(after);
                    }
                    let own = match side {
                        Side::Ours => Three::new(None, Some(*item), None),
                        Side::Theirs => Three::new(None, None, Some(*item)),
                    };
                    // the other side still has these items as they were in the base
                    let place = items.of(side).iter().position(|other| other == item).unwrap_or(0);
                    let others = items.map(|items| items.get(place).copied());
                    let is_one_by_one = items.map(|items| items.len()).are_same();
                    self.follow(if is_one_by_one { others } else { own }, after);
                    self.is_same(side, *item, after)?;
                }
            }
        }
        if new.next().is_some() {
            return Err(wrong("an item of a list comes from none of the two sides"));
        }
        self.no_item_twice(&lists, after)?;
        self.no_item_back(&gaps, &in_gaps)
    }

    /// An item that each side has once must not be there twice, such as two containers with the same name.
    fn no_item_twice(&self, lists: &Three<Vec<NodeId>>, after: &[NodeId]) -> Result<()> {
        let names = |(source, items): (&Source, &Vec<NodeId>)| count(items.iter().map(|item| source.identity(*item)));
        let before = self.sources.zip(lists.as_ref()).map(names);
        for (item, number) in count(after.iter().map(|item| self.after.identity(*item))) {
            let most = [&before.ours, &before.theirs].map(|names| names.get(&item).copied().unwrap_or(0));
            if number > 1 && most.into_iter().max() < Some(number) {
                return Err(wrong(format!("{item} would be there twice")));
            }
        }
        Ok(())
    }

    /// What one side moved, and the other one removed or moved too, is for a person.
    fn no_item_back(&self, gaps: &Three<Vec<NodeId>>, after: &[NodeId]) -> Result<()> {
        let names = |(source, items): (&Source, &Vec<NodeId>)| count(items.iter().map(|item| source.identity(*item)));
        let before = self.sources.zip(gaps.as_ref()).map(names);
        let found = count(after.iter().map(|item| self.after.identity(*item)));
        let items = before.as_ref().into_iter().flat_map(HashMap::keys).chain(found.keys());
        for item in items.collect::<HashSet<_>>() {
            let numbers = before.as_ref().map(|names| names.get(item).copied().unwrap_or(0));
            if !is_right_sum(numbers, found.get(item).copied().unwrap_or(0)) {
                return Err(wrong(format!(
                    "one side moved {item}, and the other one removed or moved it too"
                )));
            }
        }
        Ok(())
    }

    /// An anchor with the same name at two places could give an alias another value.
    fn anchors(&self) -> Result<()> {
        let names = |source: &Source| -> HashMap<String, usize> {
            let nodes = source
                .roots()
                .into_iter()
                .flat_map(|root| source.tree.below(root).collect::<Vec<_>>());
            count(nodes.filter_map(|id| source.tree.anchor(id).map(String::from)))
        };
        let (ours, theirs) = (names(self.sources.ours), names(self.sources.theirs));
        for (name, number) in names(self.after) {
            let most = [&ours, &theirs].map(|names| names.get(&name).copied().unwrap_or(0));
            if number > 1 && self.claims.taken.is_none() && most.into_iter().max() < Some(number) {
                return Err(wrong(format!("the anchor {} would be there twice", excerpt(&name))));
            }
        }
        Ok(())
    }

    /// Both changed a text below `|`: the lines of the base with the changes of both, which do not touch.
    fn text(&self, nodes: Three<NodeId>, after: NodeId) -> Result<()> {
        let is_literal = |source: &Source, node: NodeId| source.tree.node(node).style == Style::Literal;
        if self.sources.zip(nodes).map(|(source, node)| is_literal(source, node)) != Three::new(true, true, true) {
            return Err(self.both_changed(nodes));
        }
        let values = self.sources.zip(nodes).map(|(source, node)| source.tree.value(node));
        let all = values.as_ref().map(|value| lines(value).collect::<Vec<_>>());
        let (ours, theirs) = (common(&all.base, &all.ours), common(&all.base, &all.theirs));
        let mut expected = String::new();
        for step in steps(all.as_ref().map(Vec::len), &ours, &theirs) {
            match step {
                Step::Same(place) => expected.push_str(all.base.get(place.base).copied().unwrap_or_default()),
                Step::Gap(gap) => {
                    let parts = all
                        .as_ref()
                        .zip(gap.clone())
                        .map(|(all, range)| all.get(range).unwrap_or_default());
                    let side = match parts.decide() {
                        Some(side) => side,
                        None if self.has_undecided_lines(nodes, &gap) => self.taken(),
                        None => return Err(self.both_changed(nodes)),
                    };
                    parts.of(side).iter().for_each(|line| expected.push_str(line));
                }
            }
        }
        if expected == self.after.tree.value(after) {
            Ok(())
        } else {
            Err(wrong("a line of a block of text would be lost or changed"))
        }
    }

    fn has_undecided_lines(&self, nodes: Three<NodeId>, gap: &Three<Range<usize>>) -> bool {
        let found = self.sources.zip(nodes).zip(gap.clone()).zip(self.undecided.as_ref());
        found.into_iter().any(|(((source, node), range), spans)| {
            let mut start = source.tree.node(node).text_start as usize;
            for _ in 0..range.start {
                start = next_line(source.text, start);
            }
            !range.is_empty() && is_touched(spans, &(start..start + 1))
        })
    }

    // ---- aliases

    /// Every alias has to lead to the value that it led to in the side that wrote it.
    fn aliases(&self) -> Result<()> {
        let anchors = self.after.tree.anchors();
        let roots = self.after.roots();
        let nodes = roots.iter().flat_map(|root| self.after.tree.below(*root));
        let aliases: Vec<_> = nodes
            .filter(|id| self.after.tree.node(*id).kind == Kind::Alias)
            .collect();
        if aliases.is_empty() {
            return Ok(());
        }
        let partners = self.partners.borrow();
        let back = partners.as_ref().map(|partners| {
            partners
                .iter()
                .map(|(old, new)| (*new, *old))
                .collect::<HashMap<_, _>>()
        });
        for alias in aliases {
            let name = self.after.tree.alias(alias);
            let targets = self
                .sources
                .zip(back.as_ref())
                .zip(partners.as_ref())
                .map(|((source, back), partners)| {
                    let old = back.get(&alias).filter(|old| source.tree.alias(**old) == name)?;
                    let target = source.tree.anchors().target(*old);
                    Some(target.map(|target| partners.get(&target).copied()))
                });
            let side = targets.decide();
            let expected = side.and_then(|side| targets.of(side));
            let is_right = match (expected, anchors.target(alias)) {
                (Some(None), None) => true,
                (Some(Some(Some(expected))), Some(found)) => expected == found,
                _ => false,
            };
            if !is_right {
                let place = self.after.tree.place(self.after.tree.node(alias).span.start);
                return Err(wrong(format!("the alias *{name} would get another value")).at(place));
            }
        }
        Ok(())
    }

    // ---- the bytes

    /// Pieces where one side was taken, and lines with the changes of both.
    fn pieces(&self) -> Result<()> {
        let words = |source: &Source<'a>, span: Span| -> Vec<&'a str> {
            let tokens = source.tree.tokens();
            let first = tokens.partition_point(|token| token.span.end <= span.start);
            let inside = tokens.get(first..).unwrap_or_default().iter();
            let inside = inside.take_while(|token| token.span.start < span.end);
            let text = |token: &crate::tree::Token| source_text(source, token.span).trim();
            inside.map(text).filter(|word| !word.is_empty()).collect()
        };
        for piece in &self.claims.woven {
            let all = self.sources.zip(piece.from).map(|(source, span)| words(source, span));
            self.compare_numbers(&all, &words(self.after, piece.after), "a word")?;
        }
        let comments = |source: &Source<'a>, span: Span| source.comments(span.start as usize, span.end as usize);
        for (piece, lost) in &self.claims.layout {
            let all = self
                .sources
                .zip(piece.from)
                .map(|(source, span)| comments(source, span));
            let after = comments(self.after, piece.after);
            if all.as_ref().of(*lost) != &all.base || all.as_ref().of(lost.other()) != &after {
                return Err(wrong("a comment would be lost"));
            }
        }
        for piece in &self.claims.undecided {
            let side = self.taken();
            let expected = source_text(self.sources.of(side), piece.from.of(side));
            let trimmed = |text: &str| -> Vec<String> { lines(text).map(|line| line.trim().to_string()).collect() };
            let after = source_text(self.after, piece.after);
            if trimmed(expected) != trimmed(after) {
                return Err(wrong("a conflict would not show what the side has"));
            }
        }
        Ok(())
    }

    fn compare_numbers(&self, all: &Three<Vec<&str>>, after: &[&str], what: &str) -> Result<()> {
        let all = numbers(all);
        let after = count(after.iter().copied());
        let words: HashSet<&str> = all
            .as_ref()
            .into_iter()
            .flat_map(HashMap::keys)
            .chain(after.keys())
            .copied()
            .collect();
        for word in words {
            let numbers = all
                .as_ref()
                .map(|numbers| numbers.get(word).copied().unwrap_or_default());
            let found = after.get(word).copied().unwrap_or(0);
            if !is_right_number(numbers, found) {
                let Three { base, ours, theirs } = numbers.map(|number| number.now);
                return Err(wrong(format!(
                    "{what} would be lost, changed or doubled: {} is there {found} times, and {base}, {ours} and {theirs} \
                     times in the three files",
                    excerpt(word)
                )));
            }
        }
        Ok(())
    }

    /// The pieces that have their own rules, in the three texts and in the result.
    fn special(&self) -> (Three<Vec<Span>>, Vec<Span>) {
        let layout = self.claims.layout.iter().map(|(piece, _)| piece);
        let pieces: Vec<_> = self
            .claims
            .undecided
            .iter()
            .chain(&self.claims.woven)
            .chain(layout)
            .collect();
        let spans = |find: fn(&Covered) -> Span| -> Vec<Span> {
            let mut spans: Vec<_> = pieces
                .iter()
                .map(|piece| find(piece))
                .filter(|span| !span.is_empty())
                .collect();
            spans.sort_unstable();
            spans
        };
        let from = Three::new(
            spans(|piece| piece.from.base),
            spans(|piece| piece.from.ours),
            spans(|piece| piece.from.theirs),
        );
        (from, spans(|piece| piece.after))
    }

    /// Every comment is there as often as it should be.
    fn comments(&self) -> Result<usize> {
        let (spans, after) = self.special();
        let comments = |source: &Source<'a>, spans: &[Span]| -> Vec<&'a str> {
            let all = source.places.comments.iter();
            let outside = all.filter(|comment| !is_inside(spans, comment.span.start as usize));
            outside
                .map(|comment| source_text(source, comment.span).trim_end())
                .collect()
        };
        let all = self
            .sources
            .zip(spans.as_ref())
            .map(|(source, spans)| comments(source, spans));
        self.compare_numbers(&all, &comments(self.after, &after), "a comment")?;
        Ok(self.after.places.comments.len())
    }

    /// A comment directly above an entry has to be above this entry in one of the sides too.
    fn owners_of_comments(&self) -> Result<()> {
        let [ours, theirs] = [self.sources.ours, self.sources.theirs].map(|source| owners(source));
        for (comment, owner) in owners(self.after) {
            let pair = (comment, owner);
            if !ours.contains(&pair) && !theirs.contains(&pair) {
                return Err(wrong(format!(
                    "the comment {} would belong to something else",
                    excerpt(comment)
                )));
            }
        }
        Ok(())
    }

    /// On the way from one side to the result, a line comes or goes only if the other side did this. If a side sorted its
    /// entries, the lines move with them, and only [`Self::owners_of_comments`] can tell.
    fn places_of_lines(&self) -> Result<()> {
        if self.is_sorted_anew.get() {
            return Ok(());
        }
        let (spans, after) = self.special();
        let all = self.sources.zip(spans.as_ref());
        let all = all.map(|(source, spans)| self.lines_outside(source, spans, true));
        let after = self.lines_outside(self.after, &after, true);
        for side in [Side::Ours, Side::Theirs] {
            let (own, other) = (all.as_ref().of(side), all.as_ref().of(side.other()));
            let ((_, own_new), (mut gone, new)) = (changed_lines(&all.base, own), changed_lines(&all.base, other));
            for (line, number) in own_new {
                // both added it, and the result has it only once
                *gone.entry(line).or_insert(0) += number.min(new.get(line).copied().unwrap_or(0));
            }
            let (gone_here, new_here) = changed_lines(own, &after);
            for (found, allowed) in [(&gone_here, &gone), (&new_here, &new)] {
                for (line, number) in found {
                    if allowed.get(line).copied().unwrap_or(0) < *number {
                        let message = format!("the line {} would stand somewhere else", excerpt(line));
                        return Err(wrong(message));
                    }
                }
            }
        }
        Ok(())
    }

    /// Every line is there as often as it should be, byte for byte if nothing moved.
    fn lines(&self) -> Result<()> {
        let (spans, after) = self.special();
        let all = self
            .sources
            .zip(spans.as_ref())
            .map(|(source, spans)| self.lines_outside(source, spans, self.claims.is_moved));
        self.compare_numbers(
            &all,
            &self.lines_outside(self.after, &after, self.claims.is_moved),
            "a line",
        )
    }

    /// The lines that are in none of these pieces and not empty.
    fn lines_outside(&self, source: &Source<'a>, spans: &[Span], is_moved: bool) -> Vec<&'a str> {
        let mut found = Vec::new();
        let (mut at, mut next_span) = (0, 0);
        for line in lines(source.text) {
            let range = at..at + line.len();
            at = range.end;
            while spans
                .get(next_span)
                .is_some_and(|span| span.end as usize <= range.start)
            {
                next_span += 1;
            }
            let is_special = spans
                .get(next_span)
                .is_some_and(|span| (span.start as usize) < range.end);
            let mut rest = without_break(line);
            if is_special || rest.trim().is_empty() {
                continue;
            }
            if is_moved {
                rest = rest.trim_start();
                while let Some(inner) = rest.strip_prefix("- ") {
                    found.push("-");
                    rest = inner.trim_start();
                }
            }
            found.push(rest);
        }
        found
    }
}

/// The lines that go and those that come on the way from one text to another one.
fn changed_lines<'t>(old: &[&'t str], new: &[&'t str]) -> (HashMap<&'t str, usize>, HashMap<&'t str, usize>) {
    let same = common(old, new);
    let without = |lines: &[&'t str], mut kept: Vec<usize>| {
        kept.reverse();
        let mut found = HashMap::new();
        for (place, line) in lines.iter().enumerate() {
            if kept.last() == Some(&place) {
                kept.pop();
            } else {
                *found.entry(*line).or_insert(0) += 1;
            }
        }
        found
    };
    let (old_places, new_places) = same.into_iter().unzip();
    (without(old, old_places), without(new, new_places))
}

/// True if a place is in one of these sorted pieces.
fn is_inside(spans: &[Span], at: usize) -> bool {
    let next = spans.partition_point(|span| span.end as usize <= at);
    spans.get(next).is_some_and(|span| span.start as usize <= at)
}

fn source_text<'a>(source: &Source<'a>, span: Span) -> &'a str {
    source.text.get(span.range()).unwrap_or_default()
}

/// All comments on lines of their own with the name of the entry directly below them.
fn owners<'a>(source: &Source<'a>) -> HashSet<(&'a str, String)> {
    let places = &source.places;
    let starts = entry_starts(source);
    let mut found = HashSet::new();
    for comment in places.comments.iter().filter(|comment| comment.has_own_line) {
        let mut next = next_line(source.text, comment.span.end as usize);
        while places
            .comments_between(next, next_line(source.text, next))
            .first()
            .is_some_and(|next| next.has_own_line)
        {
            next = next_line(source.text, next);
        }
        let line = next..next_line(source.text, next);
        let first = starts.partition_point(|(start, _)| *start < line.start);
        if let Some((_, name)) = starts.get(first).filter(|(start, _)| line.contains(start)) {
            found.insert((places.comment_text(comment), name.clone()));
        }
    }
    found
}

/// The starts of all entries with their keys, or with the names of items.
fn entry_starts(source: &Source) -> Vec<(usize, String)> {
    let nodes = source.roots().into_iter().flat_map(|root| source.tree.below(root));
    let blocks = nodes.filter(|id| source.places.is_block_collection(*id));
    let name = |entry: &Entry| match entry.key {
        Some(key) => source.tree.value(key).into_owned(),
        None => format!("- {}", source.name(entry.value).unwrap_or_default().join(" ")),
    };
    let mut starts: Vec<_> = blocks
        .flat_map(|block| {
            source
                .places
                .entries(block)
                .iter()
                .map(|entry| (entry.start, name(entry)))
                .collect::<Vec<_>>()
        })
        .collect();
    starts.sort();
    starts
}

/// Adds a node and everything in it with the nodes that stand for them in the result.
fn pair_up(old: &Source, one: NodeId, new: &Source, two: NodeId, found: &mut HashMap<NodeId, NodeId>) {
    let mut open = vec![(one, two)];
    while let Some((one, two)) = open.pop() {
        found.insert(one, two);
        let (old_node, new_node) = (old.tree.node(one), new.tree.node(two));
        if old_node.kind != new_node.kind {
            continue;
        }
        if old_node.kind == Kind::List {
            let items = |source: &Source, list| source.tree.children(list).collect::<Vec<_>>();
            open.extend(pair_lists(old, &items(old, one), new, &items(new, two)));
        } else {
            let entries = Merge::entries_of(new, two);
            for (key, name, value) in old.entries(one) {
                if let Some((new_key, new_value)) = entries.get(&key) {
                    open.extend([(name, *new_key), (value, *new_value)]);
                }
            }
        }
    }
}

/// Pairs of items, also of what is left between them if it is the same number in both.
fn pair_lists(old: &Source, old_items: &[NodeId], new: &Source, new_items: &[NodeId]) -> Vec<(NodeId, NodeId)> {
    let pairs = pair_items(old, old_items, new, new_items);
    let pair = |(one, two): (usize, usize)| Some((*old_items.get(one)?, *new_items.get(two)?));
    let mut found: Vec<_> = pairs.iter().copied().filter_map(pair).collect();
    for (one, two) in super::align::gaps(&pairs, old_items.len(), new_items.len()) {
        if one.len() == two.len() {
            found.extend(one.zip(two).filter_map(pair));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;
    use crate::three_way::side::Meanings;

    /// Proves a result without any claim.
    fn check(base: &str, ours: &str, theirs: &str, after: &str) -> Result<Proof> {
        claim(base, ours, theirs, after, &Claims::default())
    }

    fn claim(base: &str, ours: &str, theirs: &str, after: &str, claims: &Claims) -> Result<Proof> {
        let trees = Three::new(parse(base), parse(ours), parse(theirs));
        let after = parse(after);
        let mut meanings = Meanings::default();
        let sources = trees.as_ref().map(|tree| Source::new(tree, &mut meanings));
        let after = Source::new(&after, &mut meanings);
        prove(&Merge::new(sources.as_ref(), &after, claims))
    }

    fn span(text: &str, part: &str) -> Span {
        let start = text.find(part).unwrap();
        Span::new(start, start + part.len())
    }

    const BASE: &str = "# top\na: 1 # one\n# two\nb:\n  - x\n  - y\nc:\n  d: 1\n  e: 2\n";

    #[test]
    fn the_changes_of_both_sides_are_accepted() {
        let ours = BASE.replace("a: 1", "a: 2").replace("  - y\n", "  - y\n  - z\n");
        let theirs = BASE.replace("  e: 2\n", "  e: 3\n  f: 4\n");
        let after = ours.replace("  e: 2\n", "  e: 3\n  f: 4\n");
        let proof = check(BASE, &ours, &theirs, &after).unwrap();
        assert_eq!((proof.nodes(), proof.comments()), (16, 3));
        check(BASE, &ours, &ours, &ours).unwrap();
        check(BASE, BASE, &theirs, &theirs).unwrap();
    }

    /// Each of these is a result that some other program wrote without a word.
    #[test]
    fn wrong_results_are_found() {
        let ours = BASE.replace("a: 1", "a: 2");
        let theirs = BASE.replace("  e: 2\n", "  e: 3\n");
        let right = ours.replace("  e: 2\n", "  e: 3\n");
        check(BASE, &ours, &theirs, &right).unwrap();
        for (old, new, expected) in [
            ("a: 2", "a: 1", "not the one of ours"),
            ("e: 3", "e: 2", "not the one of theirs"),
            ("e: 3", "e: 4", "not the one of theirs"),
            ("  e: 3\n", "", "not the one of theirs"),
            ("a: 2 # one\n", "", "\"a\" would be lost"),
            ("  - x\n", "", "not the one of"),
            ("  - x\n  - y\n", "  - y\n  - x\n", "not the one of"),
            ("  e: 3\n", "  e: 3\ng: 1\n", "none of the two sides"),
            ("  e: 3\n", "  e: 3\na: 2\n", "none of the two sides"),
            (
                "b:\n  - x\n  - y\nc:\n  d: 1\n  e: 3\n",
                "c:\n  d: 1\n  e: 3\nb:\n  - x\n  - y\n",
                "another order",
            ),
            ("# two\n", "", "a comment would be lost"),
            ("# one", "# One", "a comment would be lost"),
            (
                "# top\n",
                "# top\n# top\n",
                "a comment would be lost, changed or doubled",
            ),
            ("b:\n  - x\n  - y\n", "b: [x, y]\n", "a line would be lost"),
            ("  d: 1\n", "  d:  1\n", "a line would be lost"),
            (
                "# top\na: 2 # one\n# two\n",
                "# two\na: 2 # one\n# top\n",
                "belong to something else",
            ),
            ("a: 2", "a: [2", "not closed"),
        ] {
            let after = right.replacen(old, new, 1);
            assert_ne!(after, right, "{old}");
            let problem = check(BASE, &ours, &theirs, &after).unwrap_err();
            assert!(problem.message.contains(expected), "{new}: {problem}");
        }
    }

    #[test]
    fn what_both_changed_is_never_accepted() {
        for (base, ours, theirs) in [
            ("a: 1\n", "a: 2\n", "a: 3\n"),
            ("a: 1\nb: 2\n", "b: 2\n", "a: 3\nb: 2\n"),
            ("a: 1\n", "a: 1\nb: 2\n", "a: 1\nb: 3\n"),
            ("a: [1]\n", "a: [1, 2]\n", "a: [1, 3]\n"),
            ("a: [1]\n", "a: [2]\n", "a: {b: 1}\n"),
            ("a: |\n  x\n", "a: |\n  x\n  y\n", "a: |\n  x\n  z\n"),
            ("a: &x 1\n", "a: &y 1\n", "a: &z 1\n"),
            (
                "- {name: a, v: 1, w: 1}\n",
                "- {name: b, v: 1, w: 1}\n",
                "- {name: a, v: 2, w: 1}\n",
            ),
        ] {
            for after in [base, ours, theirs] {
                assert!(check(base, ours, theirs, after).is_err(), "{ours} {theirs} {after}");
            }
        }
    }

    #[test]
    fn nothing_is_there_twice() {
        let base = "- name: a\n- name: b\n- name: c\n";
        let (ours, theirs) = (
            base.replace("- name: a\n", "- name: n\n- name: a\n"),
            format!("{base}- name: n\n"),
        );
        let after = format!("{ours}- name: n\n");
        let problem = check(base, &ours, &theirs, &after).unwrap_err();
        assert!(problem.message.contains("\"n\" would be there twice"), "{problem}");
        let problem = check("[a, b, c]", "[n, a, b, c]", "[a, b, c, n]", "[n, a, b, c, n]").unwrap_err();
        assert!(problem.message.contains("twice"), "{problem}");
        let (ours, theirs) = ("k: 1\na: 1\nb: 2\n", "a: 1\nb: 2\nk: 2\n");
        let problem = check("a: 1\nb: 2\n", ours, theirs, "k: 1\na: 1\nb: 2\nk: 2\n").unwrap_err();
        assert!(problem.message.contains("one side changed an entry"), "{problem}");
    }

    #[test]
    fn a_comment_stays_at_its_place() {
        let base = "a: 1\n# one\n# two\n\n# three\nb: 1\n\n# four\n\nc: 1\nd: 1\n";
        let (ours, theirs) = (base.replace("a: 1", "a: 2"), base.replace("d: 1\n", "# new\nd: 2\n"));
        let right = ours.replace("d: 1\n", "# new\nd: 2\n");
        check(base, &ours, &theirs, &right).unwrap();
        for (old, new) in [
            ("# one\n# two\n", "# two\n# one\n"),
            ("# two\n\n# three\n", "\n# three\n# two\n"),
            ("b: 1\n\n# four\n", "\n# four\n\nb: 1\n"),
            ("c: 1\n# new\n", "# new\n\nc: 1\n"),
        ] {
            let wrong = right.replace(old, new);
            assert_ne!(wrong, right);
            assert!(check(base, &ours, &theirs, &wrong).is_err(), "{wrong}");
        }
    }

    /// One side moved an item, and the other one removed it or moved it to another place.
    #[test]
    fn a_moved_item_is_not_taken_back_without_a_word() {
        let list = |items: &str| items.chars().map(|item| format!("- {item}\n")).collect::<String>();
        let check = |texts: [&str; 4]| {
            let [base, ours, theirs, after] = texts.map(list);
            check(&base, &ours, &theirs, &after)
        };
        let problem = check(["abcd", "bcad", "bcd", "bcad"]).unwrap_err();
        assert!(problem.message.contains("moved"), "{problem}");
        let problem = check(["abcd", "bacd", "bcad", "bacad"]).unwrap_err();
        assert!(problem.message.contains("twice"), "{problem}");
        check(["abcd", "bcad", "abcde", "bcade"]).unwrap();
        check(["abcd", "bcad", "bcade", "bcade"]).unwrap();
        check(["abcd", "bcd", "abcde", "bcde"]).unwrap();
    }

    #[test]
    fn an_anchor_is_not_there_twice() {
        let (base, ours, theirs) = ("a: 1\nb: 2\nc: 3\n", "a: &x 1\nb: 2\nc: 3\n", "a: 1\nb: 2\nc: &x 3\n");
        let problem = check(base, ours, theirs, "a: &x 1\nb: 2\nc: &x 3\n").unwrap_err();
        assert!(problem.message.contains("the anchor \"x\""), "{problem}");
    }

    #[test]
    fn lines_in_a_block_of_text_are_counted() {
        let base = "run: |\n  one\n  two\n  three\n  four\nb: 1\n";
        let (ours, theirs) = (base.replace("one", "ONE"), base.replace("  four\n", "  four\n  five\n"));
        let after = ours.replace("  four\n", "  four\n  five\n");
        check(base, &ours, &theirs, &after).unwrap();
        for wrong in [
            &ours,
            &theirs,
            &after.replace("  two\n", ""),
            &after.replace("  five\n", "  five\n  five\n"),
        ] {
            assert!(check(base, &ours, &theirs, wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn an_alias_leads_to_the_value_of_its_side() {
        let base = "a: &x 1\nb: 2\nc: 3\nd: 4\n";
        let (ours, theirs) = (base.replace("c: 3", "c: &x 3"), base.replace("d: 4", "d: *x"));
        let after = ours.replace("d: 4", "d: *x");
        let problem = check(base, &ours, &theirs, &after).unwrap_err();
        assert!(problem.message.contains("*x would get another value"), "{problem}");
        let ours = base.replace("b: 2", "b: 5");
        check(base, &ours, &theirs, &ours.replace("d: 4", "d: *x")).unwrap();
        let ours = base.replace("&x ", "");
        assert!(check(base, &ours, &theirs, &ours.replace("d: 4", "d: *x")).is_err());
    }

    #[test]
    fn removed_and_added_lines_are_counted() {
        let number = |now, removed, added| Number { now, removed, added };
        for (base, ours, theirs, right) in [
            (1, number(1, 0, 0), number(2, 0, 1), 2..=2),
            (1, number(0, 1, 0), number(1, 0, 0), 0..=0),
            (0, number(1, 0, 1), number(1, 0, 1), 1..=2),
            (3, number(2, 1, 0), number(2, 1, 0), 1..=2),
            (6, number(0, 6, 0), number(8, 1, 3), 2..=3),
            // ours moved the only one, and theirs removed it
            (1, number(1, 1, 1), number(0, 1, 0), 0..=0),
            // both moved the same line to another place
            (1, number(1, 1, 1), number(1, 1, 1), 1..=1),
        ] {
            let numbers = Three::new(number(base, 0, 0), ours, theirs);
            let found: Vec<_> = (0..10).filter(|after| is_right_number(numbers, *after)).collect();
            assert_eq!(found, right.collect::<Vec<_>>(), "{numbers:?}");
        }
    }

    #[test]
    fn a_claim_covers_only_its_own_piece() {
        let base = "a: 1\nb: 1\nc: {d: 1, e: 1}\nf: 1\n";
        let (ours, theirs) = (
            "a: 2\nb: 1\nc: {d: 2, e: 1}\nf: 1\n",
            "a: 3\nb: 1\nc: {d: 1, e: 3}\nf: 4\n",
        );
        let covered = |part: &str, after: &str| {
            let place = |text: &str| {
                let start = text.find(part).unwrap();
                Span::new(start, next_line(text, start))
            };
            Covered {
                from: Three::new(place(base), place(ours), place(theirs)),
                after: place(after),
            }
        };
        let after = "a: 2\nb: 1\nc: {d: 2, e: 3}\nf: 4\n";
        let claims = |after: &str, taken: Side| Claims {
            undecided: vec![covered("a:", after)],
            taken: Some(taken),
            woven: vec![covered("c:", after)],
            ..Claims::default()
        };
        claim(base, ours, theirs, after, &claims(after, Side::Ours)).unwrap();
        let other = after.replace("a: 2", "a: 3");
        claim(base, ours, theirs, &other, &claims(&other, Side::Theirs)).unwrap();
        assert!(claim(base, ours, theirs, &other, &claims(&other, Side::Ours)).is_err());
        for wrong in [
            "a: 2\nb: 1\nc: {d: 2, e: 3}\nf: 1\n",
            "a: 2\nb: 1\nc: {d: 2, e: 1}\nf: 4\n",
        ] {
            assert!(
                claim(base, ours, theirs, wrong, &claims(wrong, Side::Ours)).is_err(),
                "{wrong}"
            );
        }
        assert!(check(base, ours, theirs, after).is_err());
        assert_eq!(span(base, "b: 1"), Span::new(5, 9));
    }

    #[test]
    fn layout_gives_way_only_to_a_change_of_the_data() {
        let (base, ours, theirs) = ("a: 'x'\nb: 1\n", "a: \"x\"\nb: 1\n", "a: 'y'\nb: 1\n");
        let claims = |after: &str, lost: Side| Claims {
            layout: vec![(
                Covered {
                    from: Three::new(base, ours, theirs).map(|text| Span::new(0, next_line(text, 0))),
                    after: Span::new(0, next_line(after, 0)),
                },
                lost,
            )],
            ..Claims::default()
        };
        claim(base, ours, theirs, theirs, &claims(theirs, Side::Ours)).unwrap();
        assert!(check(base, ours, theirs, theirs).is_err());
        assert!(claim(base, ours, theirs, ours, &claims(ours, Side::Theirs)).is_err());
        let with_comment = "a: \"x\" # new\nb: 1\n";
        let claims = claims(theirs, Side::Ours);
        assert!(
            claim(base, with_comment, theirs, theirs, &claims).is_err(),
            "a comment is no layout"
        );
    }
}
