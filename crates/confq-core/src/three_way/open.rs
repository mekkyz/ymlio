//! The places that both sides changed in different ways, and a merge with a side for each of them.
//!
//! If somebody chooses ours at a place, theirs gets the lines of the base there, as if it had changed nothing. Then the merge and
//! its proof are the usual ones.

use super::edits::{DEEPEST, Entry, Version, starts_below};
use crate::address::Address;
use crate::path::{Step, Typed};
use crate::tree::{Kind, NodeId};
use crate::witness::Side;
use std::collections::HashSet;
use std::ops::Range;

/// Something that both sides changed in different ways.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OpenPlace {
    /// The entry.
    pub place: Address,
    /// True if only its comment is open: the lines directly above its key, or what stands behind the key of a block.
    pub is_comment: bool,
}

/// An open place with its lines in the base, in ours and in theirs. `None` if the entry is not there.
#[derive(Debug)]
pub(super) struct Open {
    pub(super) place: Address,
    pub(super) is_comment: bool,
    lines: [Option<Range<usize>>; 3],
}

/// `None` if the texts have several documents, or if one of them is a single piece.
pub(super) fn find(versions: [&Version; 3]) -> Option<Vec<Open>> {
    let [Some(base), Some(ours), Some(theirs)] = versions.map(|version| match version.tree.documents() {
        [document] => document.root,
        _ => None,
    }) else {
        return None;
    };
    let mut finder = Finder {
        versions,
        found: Vec::new(),
    };
    finder
        .compare([base, ours, theirs], [0; 3], &[])
        .then_some(finder.found)
}

/// The three texts after a choice for each place. `None` if the first key behind a dash would have to go.
pub(super) fn settle(versions: [&Version; 3], places: &[Open], sides: &[Side]) -> Option<[String; 3]> {
    let mut changes: [Vec<(Range<usize>, Vec<&str>)>; 3] = Default::default();
    let [base, ours, theirs] = versions;
    let [base_changes, ours_changes, theirs_changes] = &mut changes;
    for (open, side) in places.iter().zip(sides) {
        let [old, our_lines, their_lines] = open.lines.clone();
        let (other, lines, changes) = match side {
            Side::Ours => (theirs, their_lines, &mut *theirs_changes),
            Side::Theirs => (ours, our_lines, &mut *ours_changes),
            Side::Both => continue,
        };
        let is_item = matches!(open.place.0.last(), Some(Typed::Item { .. }));
        let has_dash = |version: &Version, lines: &Range<usize>| !is_item && version.has_dash(lines.start);
        match (old, lines) {
            (Some(old), Some(lines)) if has_dash(base, &old) == has_dash(other, &lines) => {
                changes.push((lines, base.lines.get(old)?.to_vec()));
            }
            // without the entry in the base, the chosen side has a new one
            (Some(old), None) if !has_dash(base, &old) => base_changes.push((old, Vec::new())),
            (None, Some(lines)) if !has_dash(other, &lines) => changes.push((lines, Vec::new())),
            _ => return None,
        }
    }
    let [base_changes, ours_changes, theirs_changes] = changes;
    Some([
        base.with(base_changes)?,
        ours.with(ours_changes)?,
        theirs.with(theirs_changes)?,
    ])
}

struct Finder<'version, 'text> {
    versions: [&'version Version<'text>; 3],
    found: Vec<Open>,
}

/// Pairs what belongs to the base, to ours and to theirs.
fn zip<One, Two>([a, b, c]: [One; 3], [x, y, z]: [Two; 3]) -> [(One, Two); 3] {
    [(a, x), (b, y), (c, z)]
}

impl Finder<'_, '_> {
    /// Compares the entries of three blocks, which start behind the lines `tops`. False if one of them is no block or too deep.
    fn compare(&mut self, values: [NodeId; 3], tops: [usize; 3], place: &[Typed]) -> bool {
        if place.len() > DEEPEST {
            return false;
        }
        let values = zip(self.versions, values);
        let kinds = values.map(|(version, value)| version.tree.node(value).kind);
        let [Some(base), Some(ours), Some(theirs)] = values.map(|(version, value)| version.entries(value)) else {
            return false;
        };
        let [kind, ..] = kinds;
        if kinds != [kind; 3] {
            return false;
        }
        let mut known = HashSet::new();
        for entry in base.iter().chain(&ours).chain(&theirs) {
            let name = &entry.name;
            if !known.insert(name) {
                continue;
            }
            let step = if kind == Kind::List {
                Typed::Item {
                    key: "name".into(),
                    value: name.to_string(),
                }
            } else {
                Typed::Step(Step::Key(name.to_string()))
            };
            let blocks = zip(zip(self.versions, tops), [&base, &ours, &theirs]);
            let parts = blocks.map(|((version, top), entries)| {
                let number = entries.iter().position(|entry| entry.name == *name)?;
                let above = number.checked_sub(1).and_then(|above| entries.get(above));
                let entry = entries.get(number)?;
                let start = version.comments_above(above.map_or(top, |above| above.last), entry.first);
                Some((start, entry))
            });
            self.entry(parts, &[place, &[step]].concat());
        }
        true
    }

    /// Compares an entry of three texts. Each one comes with the line of its first comment.
    fn entry(&mut self, parts: [Option<(usize, &Entry)>; 3], place: &[Typed]) {
        let [Some(base), Some(ours), Some(theirs)] = parts else {
            let lines = parts.map(|part| part.map(|(start, entry)| start..entry.last));
            self.lines(lines, place, false);
            return;
        };
        let parts = [base, ours, theirs];
        self.lines(parts.map(|(start, entry)| Some(start..entry.first)), place, true);
        let entries = parts.map(|(_, entry)| entry);
        // from the key to the first entry below it
        let heads = zip(self.versions, entries).map(|(version, entry)| {
            let below = version.entries(entry.value)?;
            let is_below = starts_below(entry, &below);
            let top = entry.first + usize::from(is_below);
            Some((is_below, top, version.comments_above(top, below.first()?.first)))
        });
        if let [Some(base), Some(ours), Some(theirs)] = heads
            && base.0 == ours.0
            && base.0 == theirs.0
        {
            let before = self.found.len();
            let heads = [base, ours, theirs];
            let lines = zip(entries, heads).map(|(entry, (_, _, end))| Some(entry.first..end));
            self.lines(lines, place, true);
            if self.compare(entries.map(|entry| entry.value), heads.map(|(_, top, _)| top), place) {
                return;
            }
            self.found.truncate(before);
        }
        self.lines(entries.map(|entry| Some(entry.first..entry.last)), place, false);
    }

    /// The place is open if both sides have other lines than the base, and not the same ones.
    fn lines(&mut self, lines: [Option<Range<usize>>; 3], place: &[Typed], is_comment: bool) {
        let texts = zip(self.versions, lines.clone());
        let [base, ours, theirs] = texts.map(|(version, lines)| version.lines.get(lines?));
        if ours != base && theirs != base && ours != theirs {
            self.found.push(Open {
                place: Address(place.to_vec()),
                is_comment,
                lines,
            });
        }
    }
}

impl Version<'_> {
    /// The first of the comments directly above this line, but not above `top`.
    fn comments_above(&self, top: usize, line: usize) -> usize {
        let is_comment = |number: &usize| {
            let line = self.lines.get(*number).map(|line| line.trim_start());
            line.is_some_and(|line| line.starts_with('#'))
        };
        let count = (top..line).rev().take_while(is_comment).count();
        line - count
    }

    fn has_dash(&self, line: usize) -> bool {
        let line = self.lines.get(line).map(|line| line.trim_start());
        line.is_some_and(|line| line.starts_with("- "))
    }

    /// This text with other lines at these places.
    fn with(&self, mut changes: Vec<(Range<usize>, Vec<&str>)>) -> Option<String> {
        changes.sort_by_key(|(lines, _)| lines.start);
        let mut lines = Vec::with_capacity(self.lines.len());
        let mut at = 0;
        for (old, new) in changes {
            lines.extend(self.lines.get(at..old.start)?);
            lines.extend(new);
            at = old.end;
        }
        lines.extend(self.lines.get(at..)?);
        Some(self.ends().around(&lines))
    }
}
