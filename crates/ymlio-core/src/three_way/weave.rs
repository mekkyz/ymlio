//! Puts the result together, entry by entry: what one side changed comes from there, and what both changed at the same
//! place is a conflict.

use super::align::{fill, in_order, pair_items, pair_once, renames};
use super::blanks::{Choice, choose};
use super::outline::{Element, Region, content_end};
use super::proof::{DEEPEST, are_twins_gone, count, is_right_sum};
use super::side::{Key, Side, Source, Three};
use super::steps::{Pairs, Step, divide, steps};
use super::turns::{Turn, turns};
use super::writer::{Piece, Writer};
use crate::lines::{line_start_of_text, lines, move_left, move_lines, next_line, slice, spaces, without_break};
use crate::sequence::common;
use crate::text::Span;
use crate::tree::{Kind, NodeId, Style, TokenKind};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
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
    key: Key,
    lead: Range<usize>,
    entry: usize,
}

impl Unit {
    fn range(&self) -> Range<usize> {
        self.lead.start..self.entry + 1
    }
}

/// A piece of a list: an item that all three have, or a gap with the side that is taken there. Without one it is a
/// conflict.
enum Part {
    Same(Three<usize>),
    Gap(Option<Choice>, Three<Range<usize>>),
}

/// A region with the text that it comes from.
#[derive(Clone, Copy)]
pub(super) struct Place<'p, 'a> {
    source: &'p Source<'a>,
    pub(super) region: &'p Region,
    /// What has to go from each line before it is compared. Nothing if all three texts have the same columns.
    margin: usize,
}

impl<'a> Place<'_, 'a> {
    fn element(&self, index: usize) -> Result<&Element> {
        self.region.elements.get(index).ok_or(Unclear)
    }

    fn elements(&self, range: Range<usize>) -> &[Element] {
        self.region.elements.get(range).unwrap_or_default()
    }

    /// The elements as they would be at the left border, without empty lines if they do not count.
    pub(super) fn normal(&self, range: Range<usize>, counts_empty: bool) -> Vec<(bool, Cow<'a, str>)> {
        let elements = self.elements(range).iter();
        elements
            .map(|element| (element.entry.is_some(), element.normal(self.source, self.margin)))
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

    fn key(&self, index: usize) -> Option<Key> {
        self.region.elements.get(index)?.key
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
        let is_same = regions.map(|region| region.column).are_same();
        self.sources.zip(regions).map(|(source, region)| Place {
            source,
            region,
            margin: if is_same { 0 } else { region.column },
        })
    }

    /// Merges everything in three maps or three lists.
    pub(super) fn region(&self, regions: Three<&Region>, column: usize, writer: &mut Writer, depth: usize) -> Result {
        let is_map = regions.base.kind == Kind::Map;
        if depth > DEEPEST || !regions.map(|region| region.kind).are_same() {
            return Err(Unclear);
        }
        writer.is_moved |= regions
            .map(|region| region.column != column || region.is_inline != regions.base.is_inline)
            .into_iter()
            .any(|moves| moves);
        let first = regions.map(|region| region.elements.first().and_then(|element| element.key));
        // the first entry stands behind something, so another one that comes there loses its indentation
        writer.is_moved |= regions.base.is_inline && !first.are_same();
        if is_map {
            self.map(regions, column, writer, depth)
        } else {
            self.list(regions, column, writer, depth)
        }
    }

    fn map(&self, regions: Three<&Region>, column: usize, writer: &mut Writer, depth: usize) -> Result {
        let regions = self.with_old_names(regions);
        let regions = regions.as_ref();
        let places = self.places(regions);
        let keys = places.map(|place| {
            (0..place.region.elements.len())
                .map(|index| place.key(index))
                .collect::<Vec<_>>()
        });
        let pairs = |one: &[Option<Key>], two: &[Option<Key>]| pair_once(one.iter().copied(), two.iter().copied());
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

    /// The same regions, where an entry that got a new name has the key of the base.
    fn with_old_names(&self, regions: Three<&Region>) -> Three<Region> {
        let entries = regions.map(|region| {
            let entries = region.elements.iter();
            entries
                .filter_map(|element| Some((element.key?, element.entry?.value)))
                .collect::<Vec<_>>()
        });
        let names = renames(self.sources, entries.as_ref().map(Vec::as_slice));
        regions.zip(names).map(|(region, names)| {
            let mut region = region.clone();
            for key in region.elements.iter_mut().filter_map(|element| element.key.as_mut()) {
                *key = names.get(key).copied().unwrap_or(*key);
            }
            region
        })
    }

    fn list(&self, regions: Three<&Region>, column: usize, writer: &mut Writer, depth: usize) -> Result {
        let places = self.places(regions);
        let entries = places.map(|place| place.entries());
        let items = places.zip(entries.as_ref()).map(|(place, entries)| {
            let item = |index: &usize| Some(place.region.elements.get(*index)?.entry?.value);
            entries.iter().filter_map(item).collect::<Vec<NodeId>>()
        });
        let pairs = |side: Side, pairs: Pairs| -> Pairs {
            let places_of = entries.as_ref().of(side);
            let place = |(one, two): (usize, usize)| Some((*entries.base.get(one)?, *places_of.get(two)?));
            with_lines(
                places.base,
                places.of(side),
                pairs.into_iter().filter_map(place).collect(),
            )
        };
        let (ours, theirs) = pair_items(self.sources, items.as_ref().map(Vec::as_slice));
        let (ours, theirs) = (pairs(Side::Ours, ours), pairs(Side::Theirs, theirs));
        let mut parts = Vec::new();
        for step in steps(places.map(|place| place.region.elements.len()), &ours, &theirs) {
            match step {
                Step::Same(place) => parts.push(Part::Same(place)),
                Step::Gap(gap) => {
                    let gaps = divide(&gap, &ours, &theirs).into_iter();
                    parts.extend(gaps.map(|ranges| Part::Gap(choose(&places, &ranges), ranges)));
                }
            }
        }
        let contents = parts.iter().map(|part| {
            let Part::Gap(choice, ranges) = part else {
                return Content::default();
            };
            let names = places.zip(ranges.clone()).map(|(place, range)| {
                let entries = place.elements(range).iter().filter_map(|element| element.entry);
                entries.map(|entry| place.source.identity(entry.value)).collect()
            });
            Content {
                names,
                side: choice.as_ref().map(|choice| choice.side),
            }
        });
        let contents: Vec<_> = contents.collect();
        for place in unclear_parts(&contents) {
            if let Some(Part::Gap(choice, _)) = parts.get_mut(place) {
                *choice = None;
            }
        }
        for part in parts {
            match part {
                Part::Same(place) => self.same(regions, place, column, writer, depth)?,
                Part::Gap(Some(choice), ranges) => self.take_choice(places, &ranges, &choice, column, writer)?,
                Part::Gap(None, ranges) => self.conflict(places, ranges, column, writer)?,
            }
        }
        Ok(())
    }

    /// Takes what one side changed, with the empty lines that the other one added or removed there.
    fn take_choice(
        &self,
        places: Three<Place>,
        ranges: &Three<Range<usize>>,
        choice: &Choice,
        column: usize,
        writer: &mut Writer,
    ) -> Result {
        let mut loses_lines = choice.loses_lines;
        match &choice.elements {
            Some(elements) if !writer.is_inline => {
                let mut text = String::new();
                for (side, element) in elements {
                    let place = places.of(*side);
                    writer.is_moved |= place.region.column != column;
                    writer.is_moved |= place.region.is_inline && place.element(*element)?.start == place.region.start;
                    text.push_str(&place.text(*element..element + 1, column, false)?);
                }
                if !text.is_empty() {
                    writer.push(Piece::Text(text));
                }
            }
            elements => {
                // nobody can tell where an empty line goes behind a dash
                loses_lines |= elements.is_some();
                self.take(places.of(choice.side), ranges.clone().of(choice.side), column, writer)?;
            }
        }
        if loses_lines {
            let from = places.zip(ranges.clone()).map(|(place, range)| place.span(range));
            writer.lost_lines.push((from, choice.side.other()));
        }
        Ok(())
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
        match choose(&places, &gap) {
            Some(choice) => self.take_choice(places, &gap, &choice, column, writer),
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
            .map(|(place, element)| element.normal(place.source, place.margin));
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
            self.column_of(deeper, places, elements, writer)
        };
        self.region(nested.as_ref(), column + deeper.of(side), writer, depth + 1)
    }

    /// The side whose indentation is taken. If both changed it, it is ours, and this is said.
    fn column_of(
        &self,
        deeper: Three<usize>,
        places: Three<Place>,
        elements: Three<Element>,
        writer: &mut Writer,
    ) -> Side {
        deeper.decide().unwrap_or_else(|| {
            let from = places.zip(elements);
            let from = from
                .map(|(place, element)| Span::new(line_start_of_text(place.source.text, element.start), element.end));
            writer.lost_columns.push((from, Side::Theirs));
            Side::Ours
        })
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
        let target = column + deeper.of(self.column_of(deeper, places, elements, writer));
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
        let mut gaps = Vec::new();
        for step in steps(all.as_ref().map(Vec::len), &ours, &theirs) {
            let range = match step {
                Step::Same(place) => place.map(|place| place..place + 1),
                Step::Gap(gap) => gap,
            };
            let parts = normal.as_ref().zip(range.clone());
            let parts = parts.map(|(lines, range)| lines.get(range).unwrap_or_default());
            gaps.push((range, parts, parts.decide()));
        }
        // a line that is there once has only one place
        let numbers = normal.as_ref().map(|lines| count(lines.iter()));
        let is_single = |line: &&String| {
            let mut numbers = numbers.as_ref().into_iter();
            !line.trim().is_empty() && numbers.all(|numbers| numbers.get(line).is_none_or(|number| *number == 1))
        };
        let contents = gaps.iter().map(|(_, parts, side)| Content {
            names: if parts.are_same() {
                Three::default()
            } else {
                parts.map(|lines| lines.iter().filter(is_single).collect())
            },
            side: *side,
        });
        let contents: Vec<_> = contents.collect();
        for place in unclear_parts(&contents) {
            if let Some((_, _, side)) = gaps.get_mut(place) {
                *side = None;
            }
        }
        for (range, _, side) in gaps {
            let texts = taken(sides, range.clone());
            let piece = match side {
                Some(side) => Piece::Text(texts.of(side)),
                None => {
                    let place = |(offsets, at): (&Vec<usize>, usize)| offsets.get(at).copied().unwrap_or(0);
                    let from = offsets.as_ref().zip(range);
                    let from = from
                        .map(|(offsets, range)| Span::new(place((offsets, range.start)), place((offsets, range.end))));
                    Piece::Undecided { texts, from }
                }
            };
            let is_empty = match &piece {
                Piece::Undecided { from, .. } => from.into_iter().all(Span::is_empty),
                other => other.text(Side::Ours).is_empty(),
            };
            if !is_empty {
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
        let is_same = |counts_empty: bool, side: Side, old: &Unit, unit: &Unit| {
            places.base.normal(old.range(), counts_empty) == places.of(side).normal(unit.range(), counts_empty)
        };
        let keys = units
            .as_ref()
            .map(|units| units.iter().map(|unit| unit.key).collect::<Vec<_>>());
        let is_changed = |side: Side, old: usize, place: usize| {
            let both = units.base.get(old).zip(units.as_ref().of(side).get(place));
            both.is_none_or(|(old, unit)| !is_same(false, side, old, unit))
        };
        let turns = turns(&keys, is_changed)?;
        let find =
            |units: &Vec<Unit>| -> HashMap<Key, Unit> { units.iter().map(|unit| (unit.key, unit.clone())).collect() };
        let known = units.as_ref().map(find);
        // an empty line behind each new entry
        let is_new = |key: Option<&Key>, others: &HashMap<Key, Unit>| key.is_some_and(|key| !others.contains_key(key));
        let is_blank = |place: Place, range: &Range<usize>| place.normal(range.clone(), false).is_empty();
        let has_blank_ends = is_new(keys.ours.last(), &known.theirs)
            && is_new(keys.theirs.last(), &known.ours)
            && tails.base.is_empty()
            && !tails.ours.is_empty()
            && !tails.theirs.is_empty()
            && is_blank(places.ours, &tails.ours)
            && is_blank(places.theirs, &tails.theirs);
        let behind_ours = turns.iter().rposition(|turn| !matches!(turn, Turn::Theirs(_)));
        for (number, turn) in turns.into_iter().enumerate() {
            let unit = match turn {
                Turn::Conflict(ranges) => {
                    let ranges = units.as_ref().zip(ranges).map(|(units, range)| {
                        let units = units.get(range).unwrap_or_default();
                        let ends = units.first().zip(units.last());
                        ends.map_or(0..0, |(first, last)| first.lead.start..last.entry + 1)
                    });
                    self.conflict(places, ranges, column, writer)?;
                    continue;
                }
                Turn::Theirs(place) => {
                    let unit = units.theirs.get(place).ok_or(Unclear)?;
                    if has_blank_ends && unit.lead.is_empty() && behind_ours.is_some_and(|ours| ours + 1 == number) {
                        self.take(places.ours, tails.ours.clone(), column, writer)?;
                    }
                    self.only_on(Side::Theirs, places, known.base.get(&unit.key), unit, column, writer)?;
                    continue;
                }
                Turn::Ours(place) => units.ours.get(place).ok_or(Unclear)?,
            };
            match (known.base.get(&unit.key), known.theirs.get(&unit.key)) {
                (old, None) => self.only_on(Side::Ours, places, old, unit, column, writer)?,
                (None, Some(other)) => self.new_on_both(places, unit, other, column, writer)?,
                (Some(old), Some(other)) => {
                    let units = Three::new(old, unit, other);
                    let leads = units.map(|unit| unit.lead.clone());
                    match choose(&places, &leads) {
                        Some(choice) => {
                            self.take_choice(places, &leads, &choice, column, writer)?;
                            self.same(regions, units.map(|unit| unit.entry), column, writer, depth)?;
                        }
                        None => self.conflict(places, units.map(Unit::range), column, writer)?,
                    }
                }
            }
        }
        match choose(&places, &tails) {
            Some(choice) => self.take_choice(places, &tails, &choice, column, writer),
            None => self.conflict(places, tails, column, writer),
        }
    }

    /// An entry that only one side has: it is new, or the other side removed it.
    fn only_on(
        &self,
        side: Side,
        places: Three<Place>,
        old: Option<&Unit>,
        unit: &Unit,
        column: usize,
        writer: &mut Writer,
    ) -> Result {
        let Some(old) = old else {
            return self.take(places.of(side), unit.range(), column, writer);
        };
        let ranges = Three::new(old.range(), unit.range(), 0..0);
        let ranges = if side == Side::Ours { ranges } else { ranges.swapped() };
        let is_same = |counts_empty: bool| {
            let now = places.of(side).normal(unit.range(), counts_empty);
            places.base.normal(old.range(), counts_empty) == now
        };
        if !is_same(false) {
            return self.conflict(places, ranges, column, writer);
        }
        if !is_same(true) {
            let from = places.zip(ranges).map(|(place, range)| place.span(range));
            writer.lost_lines.push((from, side));
        }
        Ok(())
    }

    /// An entry that both sides added.
    fn new_on_both(
        &self,
        places: Three<Place>,
        unit: &Unit,
        other: &Unit,
        column: usize,
        writer: &mut Writer,
    ) -> Result {
        let meaning = |place: Place, unit: &Unit| {
            let entry = place.element(unit.entry).ok()?.entry?;
            let span = place.span(unit.range());
            let comments = place.source.comments(span.start as usize, span.end as usize);
            Some((place.source.meaning(entry.value), comments.join("\n")))
        };
        let ranges = Three::new(0..0, unit.range(), other.range());
        let is_same = |counts_empty: bool| {
            let theirs = places.theirs.normal(other.range(), counts_empty);
            places.ours.normal(unit.range(), counts_empty) == theirs
        };
        let from = places.zip(ranges.clone()).map(|(place, range)| place.span(range));
        if is_same(false) {
            if !is_same(true) {
                writer.lost_lines.push((from, Side::Theirs));
            }
            return self.take(places.ours, unit.range(), column, writer);
        }
        if meaning(places.ours, unit) != meaning(places.theirs, other) {
            return self.conflict(places, ranges, column, writer);
        }
        writer.is_moved |= places.ours.region.column != column;
        writer.push(Piece::Layout {
            text: places.ours.text(unit.range(), column, writer.is_inline)?,
            from,
            lost: Side::Theirs,
        });
        Ok(())
    }
}

/// What is in a gap between the items that all three have, and the side that was taken there.
struct Content<Name> {
    names: Three<Vec<Name>>,
    side: Option<Side>,
}

impl<Name> Default for Content<Name> {
    fn default() -> Content<Name> {
        Content {
            names: Three::default(),
            side: None,
        }
    }
}

/// The gaps that a person has to decide: those where both sides changed something, and all others with the same items. An
/// item that moved, or that both added at different places, would be there twice or not at all otherwise.
fn unclear_parts<Name: Eq + Hash>(contents: &[Content<Name>]) -> Vec<usize> {
    let mut places: HashMap<&Name, Vec<usize>> = HashMap::new();
    for (place, content) in contents.iter().enumerate() {
        for name in content.names.as_ref().into_iter().flatten() {
            places.entry(name).or_default().push(place);
        }
    }
    let total = |find: fn(&Content<Name>) -> &Vec<Name>| count(contents.iter().flat_map(find));
    let numbers = Three::new(
        total(|content| &content.names.base),
        total(|content| &content.names.ours),
        total(|content| &content.names.theirs),
    );
    let taken = contents
        .iter()
        .filter_map(|content| Some(content.names.as_ref().of(content.side?)));
    let taken = count(taken.flatten());
    let is_wrong = |name: &&Name| {
        let numbers = numbers.as_ref().map(|names| names.get(*name).copied().unwrap_or(0));
        let after = taken.get(*name).copied().unwrap_or(0);
        are_twins_gone(numbers)
            || !is_right_sum(numbers, after)
            || after > 1 && after > numbers.ours.max(numbers.theirs)
    };
    let mut open: Vec<&Name> = places.keys().copied().filter(is_wrong).collect();
    let is_undecided = |content: &&Content<Name>| content.side.is_none();
    let undecided = contents.iter().filter(is_undecided);
    open.extend(undecided.flat_map(|content| content.names.as_ref().into_iter().flatten()));
    let mut found = HashSet::new();
    while let Some(name) = open.pop() {
        // each name is looked at only once
        for place in places.remove(name).unwrap_or_default() {
            if found.insert(place)
                && let Some(content) = contents.get(place)
            {
                open.extend(content.names.as_ref().into_iter().flatten());
            }
        }
    }
    found.into_iter().collect()
}

/// True if both sides have the same new key, but between different entries.
fn has_same_new_key(keys: &Three<Vec<Option<Key>>>, ours: &Pairs, theirs: &Pairs) -> bool {
    let is_old: HashSet<Key> = keys.base.iter().flatten().copied().collect();
    // the key of the last entry before it that all three have
    let places = |side: &[Option<Key>], own: &Pairs, other: &Pairs| {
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
