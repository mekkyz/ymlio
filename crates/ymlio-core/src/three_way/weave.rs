//! Puts the result together, entry by entry: what one side changed comes from there, and what both changed at the same
//! place is a conflict.

use super::align::{Name, fill, in_order, pair_items, pair_once};
use super::outline::{Element, Region, content_end};
use super::proof::DEEPEST;
use super::side::{Side, Source, Three};
use super::steps::{Pairs, Step, divide, steps};
use super::writer::{Piece, Writer};
use crate::lines::{line_start_of_text, lines, move_left, move_lines, next_line, slice, spaces, without_break};
use crate::sequence::common;
use crate::text::Span;
use crate::tree::{Kind, NodeId, Style, TokenKind};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// The changes of both sides have no clear place here, so the entry around has to decide.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Unclear;

type Result<Value = ()> = std::result::Result<Value, Unclear>;

#[derive(Clone, Copy)]
pub(super) struct Weaver<'s, 'a> {
    pub(super) sources: Three<&'s Source<'a>>,
}

/// A line between entries, or an entry that has no partner.
#[derive(PartialEq, Eq, Hash)]
enum Word<'a> {
    Line(&'a str),
    Entry { is_old: bool, place: usize },
}

/// An entry with the lines above it, as places in the elements of a region.
#[derive(Clone, Debug)]
struct Unit {
    key: usize,
    lead: Range<usize>,
    entry: usize,
}

impl Unit {
    fn range(&self) -> Range<usize> {
        self.lead.start..self.entry + 1
    }
}

/// A region with the text that it comes from.
#[derive(Clone, Copy)]
struct Place<'p, 'a> {
    source: &'p Source<'a>,
    region: &'p Region,
}

impl<'a> Place<'_, 'a> {
    fn element(&self, index: usize) -> Result<&Element> {
        self.region.elements.get(index).ok_or(Unclear)
    }

    fn elements(&self, range: Range<usize>) -> &[Element] {
        self.region.elements.get(range).unwrap_or_default()
    }

    /// The elements as they would be at the left border, without empty lines if they do not count.
    fn normal(&self, range: Range<usize>, counts_empty: bool) -> Vec<(bool, Cow<'a, str>)> {
        let elements = self.elements(range).iter();
        elements
            .map(|element| (element.entry.is_some(), self.region.normal(self.source, element)))
            .filter(|(_, text)| counts_empty || !text.is_empty())
            .collect()
    }

    /// The places of all entries among the elements.
    fn entries(&self) -> Vec<usize> {
        let elements = self.region.elements.iter().enumerate();
        elements
            .filter(|(_, element)| element.entry.is_some())
            .map(|(place, _)| place)
            .collect()
    }

    fn key(&self, index: usize) -> Option<usize> {
        let key = self.region.elements.get(index)?.entry?.key?;
        Some(self.source.meaning(key))
    }

    fn span(&self, range: Range<usize>) -> Span {
        let elements = self.elements(range);
        let (Some(first), Some(last)) = (elements.first(), elements.last()) else {
            return Span::default();
        };
        let is_inline = self.region.is_inline && first.start == self.region.start;
        let start = if is_inline {
            first.start
        } else {
            line_start_of_text(self.source.text, first.start)
        };
        Span::new(start, last.end)
    }

    /// The text of some elements at another column.
    fn text(&self, range: Range<usize>, column: usize, is_inline: bool) -> Result<String> {
        let mut text = String::new();
        for (number, element) in self.elements(range).iter().enumerate() {
            let raw = slice(self.source.text, element.start, element.end);
            let is_behind = is_inline && number == 0;
            if element.entry.is_none() {
                if is_behind {
                    return Err(Unclear);
                }
                text.push_str(&move_lines(raw, self.region.column, column, true));
                continue;
            }
            if !is_behind {
                text.push_str(&spaces(column));
            }
            text.push_str(&move_lines(raw, self.region.column, column, false));
        }
        Ok(text)
    }

    /// The entries of a range with the lines above each, and the lines behind the last one.
    fn units(&self, range: Range<usize>) -> Result<(Vec<Unit>, Range<usize>)> {
        let mut units = Vec::new();
        let mut start = range.start;
        for place in range.clone() {
            if self.element(place)?.entry.is_some() {
                units.push(Unit {
                    key: self.key(place).ok_or(Unclear)?,
                    lead: start..place,
                    entry: place,
                });
                start = place + 1;
            }
        }
        Ok((units, start..range.end))
    }
}

impl<'s, 'a> Weaver<'s, 'a> {
    fn places<'p>(&self, regions: Three<&'p Region>) -> Three<Place<'p, 'a>>
    where
        's: 'p,
    {
        self.sources
            .zip(regions)
            .map(|(source, region)| Place { source, region })
    }

    /// Merges everything in three maps or three lists.
    pub(super) fn region(&self, regions: Three<&Region>, column: usize, writer: &mut Writer, depth: usize) -> Result {
        let is_map = regions.base.kind == Kind::Map;
        if depth > DEEPEST || !regions.map(|region| region.kind).are_same() {
            return Err(Unclear);
        }
        writer.is_moved |= regions
            .map(|region| region.column != column)
            .into_iter()
            .any(|moves| moves);
        if is_map {
            self.map(regions, column, writer, depth)
        } else {
            self.list(regions, column, writer, depth)
        }
    }

    fn map(&self, regions: Three<&Region>, column: usize, writer: &mut Writer, depth: usize) -> Result {
        let places = self.places(regions);
        let keys = places.map(|place| {
            let keys: Vec<_> = (0..place.region.elements.len()).map(|index| place.key(index)).collect();
            let number = keys.iter().flatten().count();
            let pairs = pair_once(keys.iter().copied(), keys.iter().copied());
            (pairs.len() == number).then_some(keys)
        });
        let keys = keys.all().ok_or(Unclear)?;
        let pairs = |one: &[Option<usize>], two: &[Option<usize>]| pair_once(one.iter().copied(), two.iter().copied());
        let (ours, theirs) = (pairs(&keys.base, &keys.ours), pairs(&keys.base, &keys.theirs));
        let is_sorted = |pairs: &Pairs| in_order(pairs).len() == pairs.len();
        let all = places.map(|place| 0..place.region.elements.len());
        match (is_sorted(&ours), is_sorted(&theirs)) {
            (true, true) if has_same_new_key(&keys, &ours, &theirs) => {
                self.by_keys_of(Side::Ours, regions, all, column, writer, depth)
            }
            (true, true) => {
                let ours = with_lines(places.base, places.ours, ours);
                let theirs = with_lines(places.base, places.theirs, theirs);
                for step in steps(all.map(|range| range.end), &ours, &theirs) {
                    match step {
                        Step::Same(place) => self.same(regions, place, column, writer, depth)?,
                        Step::Gap(gap) => self.gap(regions, gap, column, writer, depth)?,
                    }
                }
                Ok(())
            }
            (true, false) => self.by_keys_of(Side::Theirs, regions, all, column, writer, depth),
            (false, true) => self.by_keys_of(Side::Ours, regions, all, column, writer, depth),
            (false, false) if is_sorted(&pairs(&keys.ours, &keys.theirs)) => {
                self.by_keys_of(Side::Ours, regions, all, column, writer, depth)
            }
            (false, false) => Err(Unclear),
        }
    }

    fn list(&self, regions: Three<&Region>, column: usize, writer: &mut Writer, depth: usize) -> Result {
        let places = self.places(regions);
        let entries = places.map(|place| place.entries());
        let items = places.zip(entries.as_ref()).map(|(place, entries)| {
            let item = |index: &usize| Some(place.region.elements.get(*index)?.entry?.value);
            entries.iter().filter_map(item).collect::<Vec<NodeId>>()
        });
        let pairs = |side: Side| -> Pairs {
            let (other, places_of) = (places.of(side), entries.as_ref().of(side));
            let pairs = pair_items(places.base.source, &items.base, other.source, items.as_ref().of(side));
            let place = |(one, two): (usize, usize)| Some((*entries.base.get(one)?, *places_of.get(two)?));
            with_lines(places.base, other, pairs.into_iter().filter_map(place).collect())
        };
        let (ours, theirs) = (pairs(Side::Ours), pairs(Side::Theirs));
        let mut chosen = Chosen::default();
        for step in steps(places.map(|place| place.region.elements.len()), &ours, &theirs) {
            let gap = match step {
                Step::Same(place) => {
                    let names = places.zip(place).map(|(place, index)| self.identity(place, index));
                    // an item that both changed is new, if it has no name
                    if let Some(side) = names.decide() {
                        chosen.add(names.of(side));
                    }
                    self.same(regions, place, column, writer, depth)?;
                    continue;
                }
                Step::Gap(gap) => gap,
            };
            for part in divide(&gap, &ours, &theirs) {
                match decide(&places, &part) {
                    Some(side) => {
                        let range = part.of(side);
                        let place = places.of(side);
                        range.clone().for_each(|index| chosen.add(self.identity(place, index)));
                        self.take(place, range, column, writer)?;
                    }
                    None => self.conflict(places, part, column, writer)?,
                }
            }
        }
        // both sides can have added the same item at different places
        let most = |place: Place| {
            let mut numbers = Chosen::default();
            (0..place.region.elements.len()).for_each(|index| numbers.add(self.identity(place, index)));
            numbers
        };
        let (ours, theirs) = (most(places.ours), most(places.theirs));
        let is_doubled = chosen
            .0
            .iter()
            .any(|(item, number)| *number > 1 && ours.number(item).max(theirs.number(item)) < *number);
        if is_doubled { Err(Unclear) } else { Ok(()) }
    }

    fn identity(&self, place: Place, index: usize) -> Option<Identity> {
        let item = place.region.elements.get(index)?.entry?.value;
        Some(match place.source.name(item) {
            Some(name) => Identity::Name(name),
            None => Identity::Meaning(place.source.meaning(item)),
        })
    }

    /// Takes some elements as one side has them.
    fn take(&self, place: Place, range: Range<usize>, column: usize, writer: &mut Writer) -> Result {
        let Some(first) = place.elements(range.clone()).first() else {
            return Ok(());
        };
        let was_inline = place.region.is_inline && first.start == place.region.start;
        writer.is_moved |= place.region.column != column || was_inline != writer.is_inline;
        let text = place.text(range, column, writer.is_inline)?;
        writer.push(Piece::Text(text));
        Ok(())
    }

    /// Writes down what each side has. The markers need lines of their own.
    fn conflict(
        &self,
        places: Three<Place>,
        ranges: Three<Range<usize>>,
        column: usize,
        writer: &mut Writer,
    ) -> Result {
        if writer.is_inline {
            return Err(Unclear);
        }
        let texts = places
            .zip(ranges.clone())
            .map(|(place, range)| place.text(range, column, false).ok());
        let from = places.zip(ranges).map(|(place, range)| place.span(range));
        writer.push(Piece::Undecided {
            texts: texts.all().ok_or(Unclear)?,
            from,
        });
        Ok(())
    }

    /// A place of a map where not all three have the same entries and comments.
    fn gap(
        &self,
        regions: Three<&Region>,
        gap: Three<Range<usize>>,
        column: usize,
        writer: &mut Writer,
        depth: usize,
    ) -> Result {
        let places = self.places(regions);
        match decide(&places, &gap) {
            Some(side) => self.take(places.of(side), gap.of(side), column, writer),
            None => self.by_keys(regions, gap, column, writer, depth),
        }
    }

    /// An element that all three have.
    fn same(
        &self,
        regions: Three<&Region>,
        place: Three<usize>,
        column: usize,
        writer: &mut Writer,
        depth: usize,
    ) -> Result {
        let places = self.places(regions);
        let elements = places
            .zip(place)
            .map(|(place, index)| place.element(index).copied().ok());
        let elements = elements.all().ok_or(Unclear)?;
        if elements.base.entry.is_some() {
            return self.entry(regions, elements, place, column, writer, depth);
        }
        let lines = places
            .zip(elements)
            .map(|(place, element)| slice(place.source.text, element.start, element.end));
        let side = lines.decide().unwrap_or(Side::Ours);
        self.take(places.of(side), place.of(side)..place.of(side) + 1, column, writer)
    }

    fn entry(
        &self,
        regions: Three<&Region>,
        elements: Three<Element>,
        index: Three<usize>,
        column: usize,
        writer: &mut Writer,
        depth: usize,
    ) -> Result {
        let places = self.places(regions);
        let normal = places
            .zip(elements)
            .map(|(place, element)| place.region.normal(place.source, &element));
        if let Some(side) = normal.decide() {
            let index = index.of(side);
            return self.take(places.of(side), index..index + 1, column, writer);
        }
        let mark = writer.mark();
        if self.inside(regions, elements, column, writer, depth).is_ok() {
            return Ok(());
        }
        writer.go_back(mark);
        if self.text(regions, elements, column, writer).is_ok() {
            return Ok(());
        }
        writer.go_back(mark);
        self.leaf(regions, elements, index, column, writer)
    }

    /// Merges the map or the list behind a key or a dash.
    fn inside(
        &self,
        regions: Three<&Region>,
        elements: Three<Element>,
        column: usize,
        writer: &mut Writer,
        depth: usize,
    ) -> Result {
        let places = self.places(regions);
        let nested = places
            .zip(elements)
            .map(|(place, element)| nested(place.source, &element));
        let nested = nested.all().ok_or(Unclear)?;
        let heads = places
            .zip(elements)
            .zip(nested.as_ref())
            .map(|((place, element), nested)| {
                let text = slice(place.source.text, element.start, nested.start);
                move_left(text, place.region.column, false)
            });
        let side = self.head(
            places,
            elements,
            nested.as_ref().map(|nested| nested.start),
            &heads,
            column,
            writer,
        )?;
        let chosen = nested.as_ref().of(side);
        writer.is_inline = chosen.is_inline;
        let deeper = places.zip(nested.as_ref());
        let deeper = deeper.map(|(place, nested)| nested.column.checked_sub(place.region.column));
        let deeper = deeper.all().ok_or(Unclear)?;
        let side = if chosen.is_inline {
            side
        } else {
            deeper.decide().unwrap_or(Side::Ours)
        };
        self.region(nested.as_ref(), column + deeper.of(side), writer, depth + 1)
    }

    /// Writes the key with everything before its entries or its text, and returns the side that it comes from.
    fn head(
        &self,
        places: Three<Place>,
        elements: Three<Element>,
        ends: Three<usize>,
        heads: &Three<String>,
        column: usize,
        writer: &mut Writer,
    ) -> Result<Side> {
        let meaning = |((place, element), end): ((Place, Element), usize)| {
            let entry = element.entry?;
            let (tree, value) = (place.source.tree, entry.value);
            let key = entry.key.map(|key| place.source.meaning(key));
            let anchor = tree.anchor(value).map(String::from);
            let comments = place.source.comments(element.start, end).join("\n");
            Some((key, anchor, tree.tag(value).into_owned(), comments))
        };
        let side = heads.decide();
        let is_layout = side.is_none();
        let meanings = || places.zip(elements).zip(ends).map(meaning).decide();
        let side = side.or_else(meanings).ok_or(Unclear)?;
        let mut text = if writer.is_inline {
            String::new()
        } else {
            spaces(column)
        };
        text.push_str(&move_lines(heads.as_ref().of(side), 0, column, false));
        let from = places.zip(elements).zip(ends);
        let from = from.map(|((place, element), end)| {
            let start = if place.region.is_inline && element.start == place.region.start {
                element.start
            } else {
                line_start_of_text(place.source.text, element.start)
            };
            Span::new(start, end)
        });
        writer.push(if is_layout {
            Piece::Layout {
                text,
                from,
                lost: side.other(),
            }
        } else {
            Piece::Text(text)
        });
        Ok(side)
    }

    /// Merges a block of text below `|` line by line, as git does.
    fn text(&self, regions: Three<&Region>, elements: Three<Element>, column: usize, writer: &mut Writer) -> Result {
        let places = self.places(regions);
        let values = elements
            .map(|element| Some(element.entry?.value))
            .all()
            .ok_or(Unclear)?;
        let nodes = places.zip(values).map(|(place, value)| *place.source.tree.node(value));
        if nodes.map(|node| node.style) != Three::new(Style::Literal, Style::Literal, Style::Literal) {
            return Err(Unclear);
        }
        let is_whole = |(place, element): (Place, Element)| {
            let entry = element.entry?;
            (content_end(place.source, &entry) == element.end).then_some(())
        };
        places.zip(elements).map(is_whole).all().ok_or(Unclear)?;
        let starts = nodes.map(|node| node.text_start as usize);
        let heads = places.zip(elements).zip(starts).map(|((place, element), end)| {
            let text = slice(place.source.text, element.start, end);
            move_left(text, place.region.column, false)
        });
        self.head(places, elements, starts, &heads, column, writer)?;
        let deeper = places
            .zip(nodes)
            .map(|(place, node)| (node.indent as usize).checked_sub(place.region.column));
        let deeper = deeper.all().ok_or(Unclear)?;
        let target = column + deeper.of(deeper.decide().unwrap_or(Side::Ours));
        let texts = places
            .zip(elements)
            .zip(starts)
            .map(|((place, element), start)| slice(place.source.text, start, element.end));
        let indents = nodes.map(|node| node.indent as usize);
        writer.is_moved |= indents.into_iter().any(|indent| indent != target);
        self.lines(texts, starts, indents, target, writer);
        Ok(())
    }

    /// Merges lines without looking at what they mean. Changes that touch are a conflict.
    pub(super) fn lines(
        &self,
        texts: Three<&str>,
        starts: Three<usize>,
        indents: Three<usize>,
        column: usize,
        writer: &mut Writer,
    ) {
        let all = texts.map(|text| lines(text).collect::<Vec<_>>());
        let normal = all.as_ref().zip(indents).map(|(lines, indent)| {
            let normal = |line: &&str| move_left(without_break(line), indent, true);
            lines.iter().map(normal).collect::<Vec<_>>()
        });
        let offsets = all.as_ref().zip(starts).map(|(lines, start)| {
            let ends = lines.iter().scan(start, |at, line| {
                *at += line.len();
                Some(*at)
            });
            [start].into_iter().chain(ends).collect::<Vec<_>>()
        });
        let taken = |side: Three<(&Vec<&str>, usize)>, range: Three<Range<usize>>| {
            side.zip(range).map(|((lines, indent), range)| {
                let lines = lines.get(range).unwrap_or_default().iter();
                lines
                    .map(|line| move_lines(line, indent, column, true))
                    .collect::<String>()
            })
        };
        let sides = all.as_ref().zip(indents);
        let (ours, theirs) = (common(&normal.base, &normal.ours), common(&normal.base, &normal.theirs));
        for step in steps(all.as_ref().map(Vec::len), &ours, &theirs) {
            let range = match step {
                Step::Same(place) => place.map(|place| place..place + 1),
                Step::Gap(gap) => gap,
            };
            let parts = normal
                .as_ref()
                .zip(range.clone())
                .map(|(lines, range)| lines.get(range).unwrap_or_default());
            let texts = taken(sides, range.clone());
            let piece = match parts.decide() {
                Some(side) => Piece::Text(texts.of(side)),
                None => {
                    let place = |(offsets, at): (&Vec<usize>, usize)| offsets.get(at).copied().unwrap_or(0);
                    let from = offsets.as_ref().zip(range);
                    let from = from
                        .map(|(offsets, range)| Span::new(place((offsets, range.start)), place((offsets, range.end))));
                    Piece::Undecided { texts, from }
                }
            };
            if !piece.text(Side::Ours).is_empty() || !piece.text(Side::Theirs).is_empty() {
                writer.push(piece);
            }
        }
    }

    /// Merges an entry whose value cannot be divided, or only in brackets.
    fn leaf(
        &self,
        regions: Three<&Region>,
        elements: Three<Element>,
        index: Three<usize>,
        column: usize,
        writer: &mut Writer,
    ) -> Result {
        let places = self.places(regions);
        let ranges = index.map(|index| index..index + 1);
        let from = || places.zip(ranges.clone()).map(|(place, range)| place.span(range));
        let entries = elements.map(|element| element.entry).all().ok_or(Unclear)?;
        let comments = places
            .zip(elements)
            .map(|(place, element)| place.source.comments(element.start, element.end));
        let meanings = places
            .zip(entries)
            .zip(comments.as_ref())
            .map(|((place, entry), comments)| {
                let key = entry.key.map(|key| place.source.meaning(key));
                (key, place.source.meaning(entry.value), comments)
            });
        if let Some(side) = meanings.decide() {
            let place = places.of(side);
            writer.is_moved |= place.region.column != column;
            let text = place.text(ranges.clone().of(side), column, writer.is_inline)?;
            writer.push(Piece::Layout {
                text,
                from: from(),
                lost: side.other(),
            });
            return Ok(());
        }
        if comments.are_same()
            && let Some((side, text)) = self.in_brackets(places, elements, entries.map(|entry| entry.value))
        {
            let place = places.of(side);
            writer.is_moved |= place.region.column != column;
            let indent = if writer.is_inline {
                String::new()
            } else {
                spaces(column)
            };
            writer.push(Piece::Woven {
                text: indent + &move_lines(&text, place.region.column, column, false),
                from: from(),
            });
            return Ok(());
        }
        self.conflict(places, ranges, column, writer)
    }

    /// Both sides changed values in the same brackets: those of one side with the changed values of the other one.
    fn in_brackets(
        &self,
        places: Three<Place>,
        elements: Three<Element>,
        values: Three<NodeId>,
    ) -> Option<(Side, String)> {
        let mut changed: Vec<(Three<NodeId>, Side)> = Vec::new();
        let mut open = vec![values];
        while let Some(nodes) = open.pop() {
            let found = self
                .sources
                .zip(nodes)
                .map(|(source, id)| (source, id, *source.tree.node(id)));
            if let Some(side) = found.map(|(source, id, _)| source.meaning(id)).decide() {
                changed.push((nodes, side));
                continue;
            }
            let shape = |(source, id, node): (&Source, NodeId, crate::tree::Node)| {
                let is_map = node.kind == Kind::Map;
                let keys = source
                    .tree
                    .entries(id)
                    .map(|(key, _)| source.meaning(key))
                    .collect::<Vec<_>>();
                let number = source.tree.children(id).count();
                let anchor = source.tree.anchor(id).map(String::from);
                (node.style == Style::Flow).then(|| (is_map, number, keys, anchor, source.tree.tag(id).into_owned()))
            };
            let shapes = found.map(shape).all()?;
            if !shapes.are_same() {
                return None;
            }
            let is_map = shapes.base.0;
            let children = self.sources.zip(nodes).map(|(source, id)| {
                let step = if is_map { 2 } else { 1 };
                source
                    .tree
                    .children(id)
                    .skip(step - 1)
                    .step_by(step)
                    .collect::<Vec<_>>()
            });
            for place in 0..children.base.len() {
                open.push(children.as_ref().map(|children| children.get(place).copied()).all()?);
            }
        }
        changed.sort_by_key(|(nodes, _)| nodes.base);
        let is_one_line = |text: &str| !text.contains(['\n', '\r']);
        // the text around the values
        let skeletons = places
            .zip(elements)
            .zip(Three::new(None, Some(Side::Ours), Some(Side::Theirs)));
        let skeletons = skeletons.map(|((place, element), side)| {
            let mut at = element.start;
            let mut around = Vec::new();
            for (nodes, _) in &changed {
                let id = side.map_or(nodes.base, |side| nodes.of(side));
                let outer = place.source.tree.node(id).outer().range();
                around.push(slice(place.source.text, at, outer.start));
                at = outer.end;
            }
            around.push(slice(place.source.text, at, element.end));
            around
        });
        let canvas = skeletons.decide()?;
        let mut text = String::new();
        let mut around = skeletons.as_ref().of(canvas).iter();
        for (nodes, side) in &changed {
            text.push_str(around.next()?);
            let source = self.sources.of(*side);
            let value = source.tree.raw(source.tree.node(nodes.of(*side)).outer());
            if *side != canvas && !is_one_line(value) {
                return None;
            }
            text.push_str(value);
        }
        text.push_str(around.next()?);
        Some((canvas, text))
    }

    // ---- maps where the order of the keys does not help

    /// Merges by keys, in the order of one side.
    fn by_keys_of(
        &self,
        side: Side,
        regions: Three<&Region>,
        ranges: Three<Range<usize>>,
        column: usize,
        writer: &mut Writer,
        depth: usize,
    ) -> Result {
        if side == Side::Ours {
            return self.by_keys(regions, ranges, column, writer, depth);
        }
        let mut other = Writer::new(writer.newline);
        other.is_inline = writer.is_inline;
        let weaver = Weaver {
            sources: self.sources.swapped(),
        };
        weaver.by_keys(regions.swapped(), ranges.swapped(), column, &mut other, depth)?;
        writer.add_swapped(other);
        Ok(())
    }

    /// Merges by keys, in the order of our side.
    fn by_keys(
        &self,
        regions: Three<&Region>,
        ranges: Three<Range<usize>>,
        column: usize,
        writer: &mut Writer,
        depth: usize,
    ) -> Result {
        let places = self.places(regions);
        let units = places.zip(ranges).map(|(place, range)| place.units(range).ok());
        let units = units.all().ok_or(Unclear)?;
        let tails = units.as_ref().map(|(_, tail)| tail.clone());
        let units = units.map(|(units, _)| units);
        let find =
            |units: &Vec<Unit>| -> HashMap<usize, Unit> { units.iter().map(|unit| (unit.key, unit.clone())).collect() };
        let known = units.as_ref().map(find);
        let is_same = |one: Place, first: &Unit, two: Place, second: &Unit| {
            one.normal(first.range(), false) == two.normal(second.range(), false)
        };
        // what only the other side has comes before the next entry that both have
        let mut waiting: Vec<(Option<usize>, &Unit)> = Vec::new();
        let mut next = None;
        for unit in units.theirs.iter().rev() {
            if known.ours.contains_key(&unit.key) {
                next = Some(unit.key);
            } else {
                waiting.push((next, unit));
            }
        }
        waiting.reverse();
        let add_waiting = |next: Option<usize>, writer: &mut Writer| -> Result {
            for (_, unit) in waiting.iter().filter(|(before, _)| *before == next) {
                match known.base.get(&unit.key) {
                    None => self.take(places.theirs, unit.range(), column, writer)?,
                    Some(old) if is_same(places.base, old, places.theirs, unit) => {}
                    Some(old) => {
                        self.conflict(places, Three::new(old.range(), 0..0, unit.range()), column, writer)?;
                    }
                }
            }
            Ok(())
        };
        for unit in &units.ours {
            let (old, other) = (known.base.get(&unit.key), known.theirs.get(&unit.key));
            if other.is_some() {
                add_waiting(Some(unit.key), writer)?;
            }
            match (old, other) {
                (None, None) => self.take(places.ours, unit.range(), column, writer)?,
                (Some(old), None) => {
                    if !is_same(places.base, old, places.ours, unit) {
                        self.conflict(places, Three::new(old.range(), unit.range(), 0..0), column, writer)?;
                    }
                }
                (None, Some(other)) => {
                    let meaning = |place: Place, unit: &Unit| {
                        let entry = place.element(unit.entry).ok()?.entry?;
                        let span = place.span(unit.range());
                        let comments = place.source.comments(span.start as usize, span.end as usize);
                        Some((place.source.meaning(entry.value), comments.join("\n")))
                    };
                    if is_same(places.ours, unit, places.theirs, other) {
                        self.take(places.ours, unit.range(), column, writer)?;
                    } else if meaning(places.ours, unit) == meaning(places.theirs, other) {
                        let text = places.ours.text(unit.range(), column, writer.is_inline)?;
                        let from = Three::new(0..0, unit.range(), other.range());
                        writer.push(Piece::Layout {
                            text,
                            from: places.zip(from).map(|(place, range)| place.span(range)),
                            lost: Side::Theirs,
                        });
                    } else {
                        self.conflict(places, Three::new(0..0, unit.range(), other.range()), column, writer)?;
                    }
                }
                (Some(old), Some(other)) => {
                    let units = Three::new(old, unit, other);
                    let leads = units.map(|unit| unit.lead.clone());
                    match decide(&places, &leads) {
                        Some(side) => {
                            self.take(places.of(side), leads.of(side), column, writer)?;
                            self.same(regions, units.map(|unit| unit.entry), column, writer, depth)?;
                        }
                        None => self.conflict(places, units.map(Unit::range), column, writer)?,
                    }
                }
            }
        }
        let has_own = units
            .ours
            .last()
            .is_some_and(|unit| !known.theirs.contains_key(&unit.key));
        let first_waiting = waiting.iter().find(|(next, _)| next.is_none()).map(|(_, unit)| *unit);
        let is_blank =
            |place: Place, range: &Range<usize>| !range.is_empty() && place.normal(range.clone(), false).is_empty();
        if let Some(first) = first_waiting
            && has_own
            && first.lead.is_empty()
            && is_blank(places.ours, &tails.ours)
            && is_blank(places.theirs, &tails.theirs)
        {
            // an empty line behind each new entry
            self.take(places.ours, tails.ours.clone(), column, writer)?;
        }
        add_waiting(None, writer)?;
        match decide(&places, &tails) {
            Some(side) => self.take(places.of(side), tails.of(side), column, writer),
            None => self.conflict(places, tails, column, writer),
        }
    }
}

/// True if both sides have the same new key, but between different entries.
fn has_same_new_key(keys: &Three<Vec<Option<usize>>>, ours: &Pairs, theirs: &Pairs) -> bool {
    let is_old: HashSet<usize> = keys.base.iter().flatten().copied().collect();
    // the key of the last entry before it that all three have
    let places = |side: &[Option<usize>], own: &Pairs, other: &Pairs| {
        let in_all: HashSet<usize> = own
            .iter()
            .filter(|(base, _)| other.binary_search_by_key(base, |(base, _)| *base).is_ok())
            .map(|(_, place)| *place)
            .collect();
        let mut before = None;
        let mut found = HashMap::new();
        for (place, key) in side.iter().enumerate() {
            let Some(key) = key else { continue };
            if in_all.contains(&place) {
                before = Some(*key);
            } else if !is_old.contains(key) {
                found.insert(*key, before);
            }
        }
        found
    };
    let (ours, theirs) = (places(&keys.ours, ours, theirs), places(&keys.theirs, theirs, ours));
    ours.iter()
        .any(|(key, before)| theirs.get(key).is_some_and(|other| other != before))
}

/// How often each item was written.
#[derive(Default)]
struct Chosen(HashMap<Identity, usize>);

#[derive(Clone, PartialEq, Eq, Hash)]
enum Identity {
    Name(Name),
    Meaning(usize),
}

impl Chosen {
    fn add(&mut self, item: Option<Identity>) {
        if let Some(item) = item {
            *self.0.entry(item).or_insert(0) += 1;
        }
    }

    fn number(&self, item: &Identity) -> usize {
        self.0.get(item).copied().unwrap_or(0)
    }
}

/// The side that changed something in these elements. Empty lines only count if nothing else is different.
fn decide(places: &Three<Place>, ranges: &Three<Range<usize>>) -> Option<Side> {
    let normal = |counts_empty: bool| {
        places
            .zip(ranges.clone())
            .map(|(place, range)| place.normal(range, counts_empty))
            .decide()
    };
    normal(true).or_else(|| normal(false))
}

/// Pairs of entries together with the comments and the empty lines that are the same between them.
fn with_lines(old: Place, new: Place, mut pairs: Pairs) -> Pairs {
    let lengths = (old.region.elements.len(), new.region.elements.len());
    fill(&mut pairs, lengths, |one, two| {
        fn words<'a>(place: &Place<'_, 'a>, range: Range<usize>, is_old: bool) -> Vec<Word<'a>> {
            let start = range.start;
            let elements = place.elements(range).iter().enumerate();
            let word = |(number, element): (usize, &Element)| match element.entry {
                Some(_) => Word::Entry {
                    is_old,
                    place: start + number,
                },
                None => Word::Line(slice(place.source.text, element.start, element.end).trim()),
            };
            elements.map(word).collect()
        }
        common(&words(&old, one.clone(), true), &words(&new, two.clone(), false))
            .into_iter()
            .map(|(first, second)| (first + one.start, second + two.start))
            .collect()
    });
    pairs
}

/// The map or the list that is the value of an entry, up to the end of the entry.
fn nested(source: &Source, element: &Element) -> Option<Region> {
    let entry = element.entry?;
    let places = &source.places;
    if !places.is_block_collection(entry.value) {
        return None;
    }
    let first = places.entries(entry.value).first()?.start;
    let line = places.line_start(first);
    let start = if line <= element.start {
        first
    } else {
        let tokens = source.tree.tokens();
        let from = tokens.partition_point(|token| (token.span.start as usize) < entry.mark.unwrap_or(element.start));
        let between = tokens.get(from..).unwrap_or_default().iter();
        let between = between.take_while(|token| (token.span.start as usize) < first);
        let marks = between.filter(|token| matches!(token.kind, TokenKind::Anchor | TokenKind::Tag));
        let last = marks.last().map(|token| token.span.end as usize);
        next_line(source.text, last.unwrap_or(0).max(entry.mark?))
    };
    Region::new(source, entry.value, start, element.end)
}
