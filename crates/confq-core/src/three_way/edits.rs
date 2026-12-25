//! The merge itself: what each side did to the lines of the base, put together. It may refuse, and only the proof decides.

use crate::address::Address;
use crate::parser::parse;
use crate::path::{Step, Typed};
use crate::problem::{Problem, Result};
use crate::text::BYTE_ORDER_MARK;
use crate::tree::{Kind, NodeId, Style, Tree};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// The proof reads no more levels either.
pub(super) const DEEPEST: usize = 100;

pub(super) fn refuse(reason: impl Into<String>) -> Problem {
    Problem::new("not-merged", reason, "")
}

/// A key of a map, or an item of a list with its name.
#[derive(Clone, Debug)]
pub(super) struct Entry<'side> {
    pub(super) name: Cow<'side, str>,
    /// From this line of its text up to `last`, which is not a part of it.
    pub(super) first: usize,
    pub(super) last: usize,
    pub(super) value: NodeId,
}

/// What stands around the lines of a text.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ends {
    has_carriage_returns: bool,
    has_last_break: bool,
    has_byte_order_mark: bool,
}

impl Ends {
    pub(super) fn around(self, lines: &[&str]) -> String {
        let line_break = if self.has_carriage_returns { "\r\n" } else { "\n" };
        let mut text = lines.join(line_break);
        if self.has_last_break && !lines.is_empty() {
            text.push_str(line_break);
        }
        if self.has_byte_order_mark {
            text.insert_str(0, BYTE_ORDER_MARK);
        }
        text
    }
}

#[derive(Debug)]
pub(super) struct Version<'text> {
    /// How messages call it.
    name: &'static str,
    text: &'text str,
    pub(super) lines: Vec<&'text str>,
    /// The line in the file for each of them, for messages.
    numbers: Vec<usize>,
    pub(super) tree: Tree<'text>,
}

/// The lines `first..last` of the base become `new`.
#[derive(Clone, Debug)]
struct Edit<'text> {
    first: usize,
    last: usize,
    new: Vec<&'text str>,
    /// Of two new things at one place the deeper one comes first.
    depth: usize,
}

impl Edit<'_> {
    fn is_insertion(&self) -> bool {
        self.first == self.last
    }

    /// True if the text below could belong to it.
    fn has_open_end(&self) -> bool {
        self.new.last().is_some_and(is_free)
    }

    /// True if what stands below it is in a new part of the block.
    fn starts_a_part(&self) -> bool {
        self.new.first().is_some_and(is_free)
    }

    /// True if what stands below it has a new heading.
    fn starts_with_comment(&self) -> bool {
        let mut start = self.new.iter().take_while(|line| is_free(line));
        start.any(|line| !line.trim().is_empty())
    }
}

/// True for an empty line or a comment.
fn is_free(line: &&str) -> bool {
    let line = line.trim_start();
    line.is_empty() || line.starts_with('#')
}

/// Puts the changes of both sides into the base, once with ours first and once with theirs, if both add something at one place.
pub(super) fn join(base: &str, ours: &str, theirs: &str) -> Result<[String; 2]> {
    let b = Version::read(base, "the base")?;
    let o = Version::read(ours, "ours")?;
    let t = Version::read(theirs, "theirs")?;
    let Some((base, numbers)) = b.in_order_of(&[&o, &t]) else {
        return join_in_order([&b, &o, &t]);
    };
    let sorted = Version::read(&base, "the base")?;
    let b = Version { numbers, ..sorted };
    let sorted = [&o, &t].map(|side| side.in_order_of(&[&b]).map(|(text, _)| text));
    let [ours, theirs] = sorted.each_ref().map(Option::as_deref);
    let o = Version::read(ours.unwrap_or(o.text), "ours")?;
    let t = Version::read(theirs.unwrap_or(t.text), "theirs")?;
    join_in_order([&b, &o, &t])
}

fn join_in_order(versions: [&Version; 3]) -> Result<[String; 2]> {
    let [b, o, t] = versions;
    let (ours, theirs) = (b.edits_of(o)?, b.edits_of(t)?);
    let ends = versions.map(Version::ends);
    let changed = |part: fn(&Ends) -> bool| {
        let [base, ours, theirs] = ends.each_ref().map(part);
        if ours == base { theirs } else { ours }
    };
    let ends = Ends {
        has_carriage_returns: changed(|ends| ends.has_carriage_returns),
        has_last_break: changed(|ends| ends.has_last_break),
        has_byte_order_mark: changed(|ends| ends.has_byte_order_mark),
    };
    let put_in = |first, second| put_in(b, [first, second], ends);
    Ok([put_in(&ours, &theirs)?, put_in(&theirs, &ours)?])
}

fn put_in(b: &Version, [first, second]: [&[Edit]; 2], ends: Ends) -> Result<String> {
    let same: HashSet<_> = first.iter().map(|edit| (edit.first, edit.last, &edit.new)).collect();
    let is_other = |edit: &&Edit| !same.contains(&(edit.first, edit.last, &edit.new));
    let second: Vec<&Edit> = second.iter().filter(is_other).collect();
    check_apart(b, first, &second)?;
    let mut all: Vec<&Edit> = first.iter().chain(second).collect();
    all.sort_by_key(|edit| {
        (
            edit.first,
            edit.last,
            std::cmp::Reverse(edit.depth),
            edit.has_open_end(),
            edit.starts_with_comment(),
            edit.starts_a_part(),
        )
    });
    let mut lines: Vec<&str> = Vec::with_capacity(b.lines.len());
    let mut at = 0;
    for edit in all {
        lines.extend(b.between(at, edit.first)?);
        lines.extend(&edit.new);
        at = at.max(edit.last);
    }
    lines.extend(b.between(at, b.lines.len())?);
    Ok(ends.around(&lines))
}

fn check_apart(base: &Version, ours: &[Edit], theirs: &[&Edit]) -> Result<()> {
    let mut start = 0;
    for one in ours {
        while theirs.get(start).is_some_and(|two| two.last < one.first) {
            start += 1;
        }
        for two in theirs
            .iter()
            .copied()
            .skip(start)
            .take_while(|two| two.first <= one.last)
        {
            let is_clear = match (one.is_insertion(), two.is_insertion()) {
                (true, true) => {
                    one.first != two.first || one.depth != two.depth || !one.has_open_end() || !two.has_open_end()
                }
                (true, false) => one.first <= two.first || one.first >= two.last,
                (false, true) => two.first <= one.first || two.first >= one.last,
                (false, false) => one.first.max(two.first) >= one.last.min(two.last),
            };
            if !is_clear {
                let mut lines = [one, two].map(|edit| base.first_change(edit));
                lines.sort_unstable();
                return Err(base.changed_twice(lines));
            }
        }
    }
    Ok(())
}

impl<'text> Version<'text> {
    pub(super) fn read(whole: &'text str, name: &'static str) -> Result<Version<'text>> {
        let text = whole.strip_prefix(BYTE_ORDER_MARK).unwrap_or(whole);
        let tree = parse(text);
        if tree.is_template() {
            return Err(refuse(format!("{name} is a template")));
        }
        // the message of the problem can show a password
        let tree = tree.valid().map_err(|problem| {
            let line = problem.place.map(|place| format!(" in line {}", place.line));
            refuse(format!("{name} has a mistake{}", line.unwrap_or_default()))
        })?;
        let lines: Vec<_> = text.lines().collect();
        Ok(Version {
            name,
            text: whole,
            numbers: (0..lines.len()).collect(),
            lines,
            tree,
        })
    }

    pub(super) fn ends(&self) -> Ends {
        Ends {
            has_carriage_returns: self.text.contains("\r\n"),
            has_last_break: self.text.ends_with('\n'),
            has_byte_order_mark: self.text.starts_with(BYTE_ORDER_MARK),
        }
    }

    /// This text with each map in the order of the first model that has another one, and where its lines were. `None` if there is
    /// no other order.
    fn in_order_of(&self, models: &[&Version]) -> Option<(String, Vec<usize>)> {
        let numbers = self.lines_in_order_of(models).filter(|numbers| !numbers.is_sorted())?;
        let lines: Option<Vec<_>> = numbers.iter().map(|number| self.lines.get(*number).copied()).collect();
        Some((self.ends().around(&lines?), numbers))
    }

    fn between(&self, first: usize, last: usize) -> Result<Vec<&'text str>> {
        let lines = self.lines.get(first..last);
        lines
            .map(<[&str]>::to_vec)
            .ok_or_else(|| refuse("the entries are not clear"))
    }

    /// The first line that an edit changes. A part in one piece can start above it.
    fn first_change(&self, edit: &Edit) -> usize {
        let old = self.lines.get(edit.first..edit.last).unwrap_or_default();
        let same = old.iter().zip(&edit.new).take_while(|(old, new)| old == new).count();
        edit.first + if same == old.len() { 0 } else { same }
    }

    /// Names the smallest entry around both lines.
    fn changed_twice(&self, [first, last]: [usize; 2]) -> Problem {
        let mut steps = Vec::new();
        let roots = self.tree.documents().iter().filter_map(|document| document.root);
        let mut here = roots
            .filter(|root| self.line_of(self.tree.node(*root).outer_start) <= first)
            .last();
        while let Some(value) = here {
            let mut entries = self.entries(value).unwrap_or_default().into_iter();
            let around = |entry: &Entry| entry.first <= first && last < entry.last;
            here = entries.rfind(around).map(|entry| {
                let is_list = self.tree.node(value).kind == Kind::List;
                let name = entry.name.into_owned();
                steps.push(if is_list {
                    Typed::Item {
                        key: "name".into(),
                        value: name,
                    }
                } else {
                    Typed::Step(Step::Key(name))
                });
                entry.value
            });
        }
        let mut lines = [first, last].map(|line| self.numbers.get(line).unwrap_or(&line) + 1);
        lines.sort_unstable();
        let [first, last] = lines;
        let lines = if first == last {
            format!("line {first}")
        } else {
            format!("lines {first} and {last}")
        };
        refuse(if steps.is_empty() {
            format!("both sides changed {lines} of the base")
        } else {
            let place = Address::from_steps(steps);
            format!("both sides changed {place} ({lines} of the base)")
        })
    }

    pub(super) fn line_of(&self, at: u32) -> usize {
        self.tree.place(at).line.saturating_sub(1)
    }

    /// The line behind a value.
    fn end_of(&self, value: NodeId) -> usize {
        let is_open = |id: &NodeId| self.tree.node(*id).style == Style::Block && self.tree.node(*id).last.is_some();
        let mut leaf = value;
        while let Some(last) = Some(leaf).filter(is_open).and_then(|id| self.tree.node(id).last) {
            leaf = last;
        }
        let node = self.tree.node(leaf);
        let mut text = self.tree.raw(node.span);
        let is_block = matches!(node.style, Style::Literal | Style::Folded);
        let is_kept = is_block && text.lines().next().is_some_and(|header| header.contains('+'));
        if is_kept {
            text = text.strip_suffix('\n').unwrap_or(text);
            text = text.strip_suffix('\r').unwrap_or(text);
        } else {
            text = text.trim_end_matches([' ', '\t', '\r', '\n']);
        }
        self.line_of(node.span.start) + text.matches('\n').count() + 1
    }

    /// The entries of a block. `None` if it is one piece.
    pub(super) fn entries(&self, value: NodeId) -> Option<Vec<Entry<'_>>> {
        let node = self.tree.node(value);
        if node.style != Style::Block {
            return None;
        }
        let entry = |name, start: NodeId, value| {
            let first = self.line_of(self.tree.node(start).outer_start);
            Entry {
                name,
                first,
                last: self.end_of(value).max(first + 1),
                value,
            }
        };
        let entries: Option<Vec<_>> = if node.kind == Kind::Map {
            let entries = self.tree.entries(value).map(|(key, value)| {
                let is_word = self.tree.node(key).kind == Kind::Scalar;
                is_word.then(|| entry(self.tree.value(key), key, value))
            });
            entries.collect()
        } else {
            let items = self
                .tree
                .children(value)
                .map(|item| Some(entry(self.name_of(item)?, item, item)));
            items.collect()
        };
        let entries = entries.filter(|entries| !entries.is_empty())?;
        let names: HashSet<_> = entries.iter().map(|entry| &entry.name).collect();
        (names.len() == entries.len()).then_some(entries)
    }

    /// Why a document cannot be merged by its entries. `None` if it can.
    fn why_no_entries(&self, root: Option<NodeId>) -> Option<String> {
        let name = self.name;
        let Some(root) = root else {
            return Some(format!("{name} has no data"));
        };
        if self.entries(root).is_some() {
            return None;
        }
        let node = self.tree.node(root);
        Some(match node.kind {
            _ if node.is_collection() && node.style != Style::Block => {
                format!("everything in {name} is in brackets, which counts as one value")
            }
            Kind::Map => {
                let mut lines = HashMap::new();
                let mut keys = self.tree.entries(root).map(|(key, _)| {
                    let line = self.line_of(self.tree.node(key).span.start) + 1;
                    let key = self.tree.value(key);
                    Some((lines.insert(key.clone(), line)?, line, key))
                });
                match keys.find_map(|double| double) {
                    Some((first, line, key)) => {
                        format!("in {name}, the key {key} is there twice (lines {first} and {line})")
                    }
                    None => format!("{name} has a key that is no plain word"),
                }
            }
            Kind::List => format!("{name} is a list, and not every item has its own name"),
            _ => format!("{name} is a single value"),
        })
    }

    /// The `name` of a list item, if it is a block map with one.
    fn name_of(&self, item: NodeId) -> Option<Cow<'_, str>> {
        if self.tree.node(item).style != Style::Block {
            return None;
        }
        let is_name = |(key, _): &(NodeId, NodeId)| self.tree.value(*key) == "name";
        let mut names = self.tree.entries(item).filter(is_name);
        let (_, value) = names.next()?;
        let is_single = names.next().is_none() && self.tree.node(value).kind == Kind::Scalar;
        is_single.then(|| self.tree.value(value))
    }

    /// Everything that `side` has changed in this text.
    fn edits_of(&self, side: &Version<'text>) -> Result<Vec<Edit<'text>>> {
        let (ours, theirs) = (self.tree.documents(), side.tree.documents());
        let mut edits = Edits {
            base: self,
            side,
            at: (0, 0),
            found: Vec::new(),
        };
        if ours.len() != theirs.len() {
            let is_longer = side.lines.starts_with(&self.lines);
            if ours.len() > 1 || !is_longer {
                return Err(refuse("one side has more or fewer documents"));
            }
            let end = self.lines.len();
            edits.found.push(Edit {
                first: end,
                last: end,
                new: side.between(end, side.lines.len())?,
                depth: 0,
            });
            return Ok(edits.found);
        }
        for (number, (one, two)) in ours.iter().zip(theirs).enumerate() {
            let roots = one.root.zip(two.root);
            let blocks = roots.and_then(|(one, two)| {
                let is_same_kind = self.tree.node(one).kind == side.tree.node(two).kind;
                self.entries(one).zip(side.entries(two)).filter(|_| is_same_kind)
            });
            let (old, new) = blocks.ok_or_else(|| {
                let reason = self.why_no_entries(one.root).or_else(|| side.why_no_entries(two.root));
                refuse(
                    reason.unwrap_or_else(|| format!("{} made a map out of a list or a list out of a map", side.name)),
                )
            })?;
            edits.compare(&old, &new, 1)?;
            let end = |version: &Version, documents: &[crate::tree::Document]| {
                let next = documents.get(number + 1);
                next.map_or(version.lines.len(), |next| version.line_of(next.span.start))
            };
            let ends = (end(self, ours), end(side, theirs));
            edits.up_to(ends, 0)?;
        }
        Ok(edits.found)
    }
}

/// Walks through the base and one side together.
#[derive(Debug)]
struct Edits<'version, 'text> {
    base: &'version Version<'text>,
    side: &'version Version<'text>,
    /// The next line of both texts.
    at: (usize, usize),
    found: Vec<Edit<'text>>,
}

impl Edits<'_, '_> {
    /// Compares the lines from the last place up to this one.
    fn up_to(&mut self, (last, side_last): (usize, usize), depth: usize) -> Result<()> {
        let (last, side_last) = (last.max(self.at.0), side_last.max(self.at.1));
        let mut old = self.base.between(self.at.0, last)?;
        let mut new = self.side.between(self.at.1, side_last)?;
        while old.last().is_some() && old.last() == new.last() {
            old.pop();
            new.pop();
        }
        let same_start = old.iter().zip(&new).take_while(|(one, two)| one == two).count();
        let (first, end) = (self.at.0 + same_start, self.at.0 + old.len());
        let new = new.split_off(same_start);
        if first < end || !new.is_empty() {
            self.found.push(Edit {
                first,
                last: end,
                new,
                depth,
            });
        }
        self.at = (last, side_last);
        Ok(())
    }

    fn compare(&mut self, old: &[Entry], new: &[Entry], depth: usize) -> Result<()> {
        if depth > DEEPEST {
            return Err(refuse(format!("the files have more than {DEEPEST} levels")));
        }
        let names =
            |entries: &[Entry]| -> HashSet<String> { entries.iter().map(|entry| entry.name.to_string()).collect() };
        let (old_names, new_names) = (names(old), names(new));
        let kept = old.iter().filter(|entry| new_names.contains(&*entry.name));
        let mut kept_by_side = new.iter().filter(|entry| old_names.contains(&*entry.name));
        for one in kept {
            let two = kept_by_side.next().filter(|two| two.name == one.name);
            let two = two.ok_or_else(|| refuse("one side has another order"))?;
            self.up_to((one.first, two.first), depth)?;
            let is_same_kind = self.base.tree.node(one.value).kind == self.side.tree.node(two.value).kind;
            let blocks = self.base.entries(one.value).zip(self.side.entries(two.value));
            match blocks.filter(|_| is_same_kind) {
                Some((old, new)) if starts_below(one, &old) == starts_below(two, &new) => {
                    if starts_below(one, &old) {
                        self.piece((one.first + 1, two.first + 1), depth)?;
                    }
                    self.compare(&old, &new, depth + 1)?;
                }
                _ => self.piece((one.last, two.last), depth)?,
            }
        }
        let last = |entries: &[Entry]| entries.last().map_or(0, |entry| entry.last);
        self.up_to((last(old), last(new)), depth)
    }

    /// Takes the lines of both texts as one piece.
    fn piece(&mut self, (last, side_last): (usize, usize), depth: usize) -> Result<()> {
        let (last, side_last) = (last.max(self.at.0), side_last.max(self.at.1));
        let old = self.base.between(self.at.0, last)?;
        let new = self.side.between(self.at.1, side_last)?;
        if old != new {
            self.found.push(Edit {
                first: self.at.0,
                last,
                new,
                depth,
            });
        }
        self.at = (last, side_last);
        Ok(())
    }
}

/// False for the first entry of an item, which stands behind the dash.
pub(super) fn starts_below(entry: &Entry, below: &[Entry]) -> bool {
    below.first().is_some_and(|first| first.first > entry.first)
}
