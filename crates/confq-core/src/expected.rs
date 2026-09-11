//! Describes the data that a new text must have, and compares it with what was written.

use crate::anchors::Unreadable;
use crate::change::Edit;
use crate::editor::read_again;
use crate::entries::{Places, is_gap};
use crate::layout::shown_comment;
use crate::layout::{Layout, check_order};
use crate::lines::{count_breaks, line_end, lines};
use crate::parser::template::find_actions;
use crate::problem::{Problem, Result};
use crate::proof::{difference, mistake};
use crate::tabs::words_before_tabs;
use crate::text::{Span, excerpt, shown_name, shown_value};
use crate::tree::{Kind, NodeId, Style, TokenKind, Tree, Visit, Walk};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// The end of a problem with an alias.
pub(crate) const OTHER_ALIAS: &str = "would get another value";

#[derive(Clone, Copy, Debug)]
pub(crate) struct Source<'a> {
    pub(crate) tree: &'a Tree<'a>,
    pub(crate) node: NodeId,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Item<'a> {
    Value(Source<'a>),
    Key(&'a str),
    /// A value without any text.
    Nothing,
}

impl<'a> Item<'a> {
    /// The root of a text with one document.
    pub(crate) fn whole(tree: &'a Tree<'a>) -> Item<'a> {
        match tree.first_root() {
            Some(node) => Item::Value(Source { tree, node }),
            None => Item::Nothing,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Aliases {
    Stay,
    /// Aliases that point outside this span are expanded.
    StayInside(Span),
    /// All aliases are expanded and all anchors removed.
    Gone,
}

impl Source<'_> {
    /// Compares two values with what their aliases lead to, and without comments.
    pub(crate) fn has_same_data(self, tree: &Tree, other: NodeId) -> bool {
        let mut expected = Expected::documents(vec![Item::Value(self)]);
        expected.aliases = Aliases::Gone;
        expected.is_value(tree, other)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Expected<'a> {
    pub(crate) documents: Vec<Item<'a>>,
    /// The old text to which the changes below apply.
    base: Option<&'a Tree<'a>>,
    replaced: HashMap<NodeId, Item<'a>>,
    deleted: HashSet<NodeId>,
    before: HashMap<NodeId, Vec<Item<'a>>>,
    added: HashMap<NodeId, Vec<Item<'a>>>,
    /// The old indexes of the entries of a map or a list in their new order.
    orders: HashMap<NodeId, Vec<usize>>,
    /// Where aliases without an anchor of their own have to point in the old text.
    targets: HashMap<(*const Tree<'a>, NodeId), NodeId>,
    pub(crate) aliases: Aliases,
    /// Aliases may follow an anchor to another place inside a replaced value.
    pub(crate) inner_anchors_move: bool,
    /// All comments, in any order.
    pub(crate) comments: Vec<&'a str>,
    gone: Vec<Span>,
    dropped: Vec<&'a str>,
    /// Extra places where the text may change.
    pub(crate) areas: Vec<Span>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Checked {
    pub(crate) nodes: usize,
    pub(crate) comments: usize,
}

impl std::ops::AddAssign for Checked {
    fn add_assign(&mut self, other: Checked) {
        self.nodes += other.nodes;
        self.comments += other.comments;
    }
}

impl<'a> Expected<'a> {
    pub(crate) fn documents(documents: Vec<Item<'a>>) -> Expected<'a> {
        Expected {
            documents,
            base: None,
            replaced: HashMap::new(),
            deleted: HashSet::new(),
            before: HashMap::new(),
            added: HashMap::new(),
            orders: HashMap::new(),
            targets: HashMap::new(),
            aliases: Aliases::Stay,
            inner_anchors_move: false,
            comments: Vec::new(),
            gone: Vec::new(),
            dropped: Vec::new(),
            areas: Vec::new(),
        }
    }

    /// The data of an existing text, to which changes are added.
    pub(crate) fn like(places: &Places<'a>) -> Expected<'a> {
        let tree = places.tree;
        let value = |node| Item::Value(Source { tree, node });
        let mut expected = Expected::documents(tree.roots().map(value).collect());
        expected.base = Some(tree);
        expected.comments = tree.comment_texts().collect();
        expected
    }

    pub(crate) fn replace(&mut self, old: NodeId, new: Item<'a>) {
        self.replaced.insert(old, new);
    }

    pub(crate) fn delete(&mut self, key: Option<NodeId>, value: NodeId) {
        self.deleted.extend(key.into_iter().chain([value]));
    }

    pub(crate) fn insert_before(&mut self, old: NodeId, new: Item<'a>) {
        self.before.entry(old).or_default().push(new);
    }

    pub(crate) fn add(&mut self, collection: NodeId, new: impl IntoIterator<Item = Item<'a>>) {
        self.added.entry(collection).or_default().extend(new);
    }

    /// An entry leaves its map and becomes the last one of another map, with everything in it.
    pub(crate) fn move_entry(&mut self, tree: &'a Tree<'a>, key: NodeId, value: NodeId, to: NodeId) {
        self.delete(Some(key), value);
        self.add(to, [key, value].map(|node| Item::Value(Source { tree, node })));
    }

    /// The entries of a map or a list change their places, and each one keeps its lines and comments.
    pub(crate) fn reorder(&mut self, collection: NodeId, order: Vec<usize>) {
        self.orders.insert(collection, order);
    }

    /// An alias in a new value must point to an anchor of the old text.
    pub(crate) fn lead(&mut self, tree: &'a Tree<'a>, alias: NodeId, target: NodeId) {
        self.targets.insert((std::ptr::from_ref(tree), alias), target);
    }

    pub(crate) fn drop_comments(&mut self, places: &Places<'a>, spans: impl IntoIterator<Item = Span>) {
        for span in spans {
            let text = places.tree.raw(span).trim_end_matches([' ', '\t']);
            self.dropped.push(text);
            self.gone.push(span);
        }
    }

    /// The comments change like those of a piece of the text.
    pub(crate) fn comments_change(&mut self, before: &'a Tree<'a>, after: &'a Tree<'a>) {
        self.dropped.extend(before.comment_texts());
        self.comments.extend(after.comment_texts());
    }

    fn is_base(&self, tree: &Tree) -> bool {
        self.base.is_some_and(|base| std::ptr::eq(base, tree))
    }

    /// Compares documents, data, anchors, aliases and comments.
    pub(crate) fn check(&self, after: &Tree) -> Result<Checked> {
        after.check()?;
        let found = after.documents();
        if found.is_empty() && matches!(self.documents.as_slice(), [item] if self.is_empty(*item)) {
            if after.tokens().iter().any(|token| token.kind == TokenKind::DocumentEnd) {
                let message = "only the line with ... would be left, and other programs cannot read that";
                return Err(Problem::new("no-document", message, "write null for an empty value"));
            }
            // an empty text counts as one empty document
            let comments = self.check_comments(after)?;
            return Ok(Checked { nodes: 1, comments });
        }
        if found.len() != self.documents.len() {
            let (old, new) = (self.documents.len(), found.len());
            return Err(self.wrong(None, format!("the number of documents changes from {old} to {new}")));
        }
        let mut check = Comparison {
            expected: self,
            after,
            partners: HashMap::new(),
            moved: Vec::new(),
            nodes: 0,
        };
        for (item, document) in self.documents.iter().zip(found) {
            check.document(*item, document.root)?;
        }
        let is_new = |base| after.new_unreadable(&Unreadable::of(&[base]));
        if let Some(problem) = self.base.and_then(is_new) {
            return Err(problem.without_place());
        }
        Ok(Checked {
            nodes: check.nodes,
            comments: self.check_comments(after)?,
        })
    }

    /// Also true behind an expanded alias.
    fn is_empty(&self, item: Item<'a>) -> bool {
        let new = match item {
            Item::Value(source) if self.is_base(source.tree) => self.replaced.get(&source.node),
            _ => None,
        };
        let item = *new.unwrap_or(&item);
        let Item::Value(source) = item else {
            return matches!(item, Item::Nothing);
        };
        let tree = source.tree;
        let is_alias = tree.node(source.node).kind == Kind::Alias && self.is_written_out(source, false);
        let target = tree.anchors().target(source.node).filter(|_| is_alias);
        let node = tree.node(target.unwrap_or(source.node));
        node.style == Style::Empty && node.tag.is_none() && (is_alias || node.anchor.is_none())
    }

    /// Compares the first document only, without comments.
    pub(crate) fn is_value(&self, after: &Tree, found: NodeId) -> bool {
        let mut check = Comparison {
            expected: self,
            after,
            partners: HashMap::new(),
            moved: Vec::new(),
            nodes: 0,
        };
        self.documents
            .first()
            .is_some_and(|item| check.document(*item, Some(found)).is_ok())
    }

    fn check_comments(&self, after: &Tree) -> Result<usize> {
        let mut expected: Vec<_> = self.comments.iter().map(|text| without_margins(text)).collect();
        // expected in neither of the two
        let found = after.comment_texts().chain(self.dropped.iter().copied());
        let mut found: Vec<_> = found.map(without_margins).collect();
        expected.sort_unstable();
        found.sort_unstable();
        if expected == found {
            return Ok(found.len() - self.dropped.len());
        }
        let lost = expected
            .iter()
            .enumerate()
            .find(|(index, text)| found.get(*index) != Some(*text));
        let is_lost = |text: &&Cow<str>| count(&expected, text) > count(&found, text);
        let message = match lost.map(|(_, text)| text).filter(|text| is_lost(text)) {
            Some(text) => format!("the comment {} would be lost", shown_comment(text)),
            None => {
                let new = found.iter().find(|text| count(&found, text) > count(&expected, text));
                format!(
                    "the comment {} would be new",
                    shown_comment(new.map_or("", |text| text))
                )
            }
        };
        Err(Problem::new("other-comment", message, mistake()))
    }

    fn wrong(&self, source: Option<Source>, message: String) -> Problem {
        let problem = Problem::new("other-data", message, mistake());
        match source.filter(|source| self.is_base(source.tree)) {
            Some(Source { tree, node }) => problem.at(tree.place_of(node)),
            None => problem,
        }
    }

    /// Applies the edits and checks the data and all bytes outside the changed entries.
    pub(crate) fn prove(&self, places: &Places<'a>, edits: &[Edit]) -> Result<(String, Checked)> {
        let text = places.edited(edits)?;
        let checked = self.prove_text(places, edits, &text)?;
        Ok((text, checked))
    }

    pub(crate) fn prove_text(&self, places: &Places<'a>, edits: &[Edit], after: &str) -> Result<Checked> {
        self.check_edits(places, edits, after)?;
        let tree = read_again(after, places.tree.syntax);
        let checked = self.check(&tree)?;
        let after_places = Places::new(&tree);
        for (owner, order) in &self.orders {
            check_order(places, &after_places, *owner, order)?;
        }
        let words = words_before_tabs(&tree);
        if let Some(word) = words
            .last()
            .filter(|_| words.len() > words_before_tabs(places.tree).len())
        {
            let word = shown_value(tree.raw(tree.node(*word).span));
            let message = format!("after {word} many programs refuse the tab on the next line");
            return Err(Problem::new(
                "tab-in-brackets",
                message,
                "indent the lines in these brackets with spaces first",
            ));
        }
        let changes_end = edits.iter().any(|edit| edit.span.end as usize == places.text.len());
        if changes_end && after_places.ends_with_open_line() {
            let message = "other programs do not count the last line, which has only blanks";
            return Err(Problem::new("open-line", message, "add a line break at the end"));
        }
        if places.tree.is_template() && !has_same_actions(places.text, after) {
            return Err(Problem::new(
                "other-action",
                "the actions of the template would not stay as they are",
                "",
            ));
        }
        Ok(checked)
    }

    fn check_edits(&self, places: &Places, edits: &[Edit], after: &str) -> Result<()> {
        if places.edited(edits)? != after {
            return Err(Problem::new(
                "other-bytes",
                "the text is not the old one with these changes",
                mistake(),
            ));
        }
        let areas = self.changed_areas(places);
        for edit in edits {
            let edit = trimmed(places.text, edit);
            // the areas are sorted and do not touch
            let next = areas.partition_point(|area| area.end < edit.span.end);
            let is_inside = areas.get(next).is_some_and(|area| area.contains(edit.span));
            if !is_inside && !is_block_header(places.tree, edit.span) && !(edit.span.is_empty() && edit.text.is_empty())
            {
                let message = "something outside of the change would be different";
                let place = places.tree.place(edit.span.start);
                return Err(Problem::new("other-bytes", message, mistake()).at(place));
            }
        }
        Ok(())
    }

    fn changed_areas(&self, places: &Places) -> Vec<Span> {
        let mut areas = self.areas.clone();
        areas.extend(&self.gone);
        let filled = self.added.keys().filter(|id| places.node(**id).first.is_none());
        let mut changed: Vec<&NodeId> = self.replaced.keys().chain(&self.deleted).chain(filled).collect();
        // from the top, so that a long line is only searched once
        changed.sort();
        let mut line = 0..0;
        for id in changed {
            let outer = places.node(*id).outer();
            let entry = places.entry_of(*id);
            let start = entry.map_or(outer.start as usize, |entry| {
                let is_whole = entry.key == Some(*id) || self.deleted.contains(id);
                if is_whole {
                    entry.start
                } else {
                    entry.mark.unwrap_or(outer.start as usize)
                }
            });
            if !line.contains(&(outer.end as usize)) {
                line = outer.end as usize..line_end(places.text, outer.end as usize);
            }
            let beside = places.comments_between(outer.end as usize, line.end).last();
            let end = beside.map_or(outer.end, |comment| comment.span.end);
            areas.push(Span::new(start, end as usize));
            if entry.is_none() && places.is_absent(*id) {
                // the first value of a document goes below its comments
                let end = places.region(places.node(*id).document as usize).content_end;
                areas.push(Span::new(end, end));
            }
            let bare_key = entry.filter(|entry| entry.mark.is_none() && places.is_flow(entry.owner));
            if let Some(key) = bare_key.and_then(|entry| entry.key) {
                // its value can need a question mark in front of the key
                areas.push(Span::new(places.start(key), places.start(key)));
            }
            let around = entry
                .map(|entry| entry.owner)
                .filter(|owner| self.is_emptied(places, *owner));
            if let Some(owner) = around {
                let start = places.entry_of(owner).and_then(|entry| entry.mark);
                let start = start.unwrap_or(places.start(owner)).min(places.start(owner));
                areas.push(Span::new(start, places.end(owner)));
            }
        }
        let layouts = self.orders.keys().filter_map(|id| Layout::of(places, *id).ok());
        areas.extend(layouts.filter_map(|layout| {
            let (first, last) = (layout.parts.first()?, layout.parts.last()?);
            Some(Span::new(first.start as usize, last.end as usize))
        }));
        for id in self.before.keys() {
            // a new item may go above the comments of the next one
            let Some(entry) = places.entry_of(*id) else { continue };
            let range = places.comment_range(&places.entries(entry.owner), entry.index);
            areas.push(Span::new((range.start as usize).min(entry.start), entry.start));
        }
        for id in self.added.keys() {
            let end = places.end(*id);
            areas.push(Span::new(end, after_comments(places.tree, end)));
            if places.is_flow(*id) {
                let last = places.node(*id).last.map_or(end, |last| places.end(last));
                areas.push(Span::new(last, end));
            }
        }
        let mut areas: Vec<_> = areas.into_iter().map(|area| with_blanks(places.tree, area)).collect();
        areas.sort();
        areas.dedup_by(|next, area| {
            let touches = next.start <= area.end;
            if touches {
                area.end = area.end.max(next.end);
            }
            touches
        });
        areas
    }

    fn is_emptied(&self, places: &Places, owner: NodeId) -> bool {
        places.tree.children(owner).all(|child| self.deleted.contains(&child))
    }
}

fn count(sorted: &[Cow<str>], wanted: &str) -> usize {
    sorted.partition_point(|text| **text <= *wanted) - sorted.partition_point(|text| **text < *wanted)
}

/// The lines of a comment such as `/* */` move with the value that they are in.
pub(crate) fn without_margins(comment: &str) -> Cow<'_, str> {
    if count_breaks(comment) == 0 {
        return comment.into();
    }
    lines(comment).map(str::trim).collect::<Vec<_>>().join("\n").into()
}

/// The template actions must be the same in the same order, and nothing else may look like the start of one.
fn has_same_actions(before: &str, after: &str) -> bool {
    let is_jinja = before.contains("{%");
    let read = |text| {
        let actions = find_actions(str::as_bytes(text));
        let is_mark = |pair: &[u8]| pair == b"{{" || is_jinja && (pair == b"{%" || pair == b"{#");
        let is_open = |at: usize| {
            let next = actions.partition_point(|action| action.end as usize <= at);
            actions.get(next).is_none_or(|action| action.start as usize > at)
        };
        let pairs = text.as_bytes().windows(2).enumerate();
        let open = pairs.filter(|(at, pair)| is_mark(pair) && is_open(*at)).count();
        let actions = actions.iter().map(|action| text.get(action.range()));
        (actions.collect::<Vec<_>>(), open)
    };
    let ((old, old_open), (new, new_open)) = (read(before), read(after));
    old == new && new_open <= old_open
}

fn is_block_header(tree: &Tree, span: Span) -> bool {
    let tokens = tree.tokens();
    let token = tokens.get(tokens.partition_point(|token| token.span.end <= span.start));
    let before = tokens.get(tokens.partition_point(|token| token.span.end < span.start));
    [token, before]
        .into_iter()
        .flatten()
        .any(|token| token.kind == TokenKind::BlockHeader && token.span.contains(span))
}

/// Removes equal bytes from both ends of an edit.
pub(crate) fn trimmed(text: &str, edit: &Edit) -> Edit {
    let old = text.get(edit.span.range()).unwrap_or_default();
    let common = |pairs: &mut dyn Iterator<Item = (char, char)>| -> usize {
        pairs
            .take_while(|(one, two)| one == two)
            .map(|(one, _)| one.len_utf8())
            .sum()
    };
    let start = common(&mut old.chars().zip(edit.text.chars()));
    let (old_rest, new_rest) = (
        old.get(start..).unwrap_or_default(),
        edit.text.get(start..).unwrap_or_default(),
    );
    let end = common(&mut old_rest.chars().rev().zip(new_rest.chars().rev()));
    Edit {
        span: Span::new(edit.span.start as usize + start, edit.span.end as usize - end),
        text: new_rest.get(..new_rest.len() - end).unwrap_or_default().to_string(),
    }
}

/// Extends a span over adjacent blanks, line breaks and commas.
fn with_blanks(tree: &Tree, span: Span) -> Span {
    let is_blank = |kind: TokenKind| matches!(kind, TokenKind::Space | TokenKind::Break | TokenKind::Comma);
    let tokens = tree.tokens();
    let first_after = tokens.partition_point(|token| token.span.start < span.end);
    let after = tokens.get(first_after..).unwrap_or_default().iter();
    let first_inside = tokens.partition_point(|token| token.span.end <= span.start);
    let before = tokens.get(..first_inside).unwrap_or_default().iter().rev();
    let end = after
        .take_while(|token| is_blank(token.kind))
        .last()
        .map_or(span.end, |token| token.span.end);
    let start = before
        .take_while(|token| is_blank(token.kind))
        .last()
        .map_or(span.start, |token| token.span.start);
    Span {
        start: start.min(span.start),
        end: end.max(span.end),
    }
}

fn after_comments(tree: &Tree, at: usize) -> usize {
    let tokens = tree.tokens();
    let first = tokens.partition_point(|token| (token.span.start as usize) < at);
    let rest = tokens.get(first..).unwrap_or_default().iter();
    rest.take_while(|token| is_gap(token.kind) && token.kind != TokenKind::Template)
        .last()
        .map_or(at, |token| token.span.end as usize)
}

enum Frame<'a> {
    Walk {
        walk: Walk<'a, 'a>,
        tree: &'a Tree<'a>,
        root: NodeId,
        /// Part of an expanded alias.
        is_copy: bool,
        /// The old node that this value replaces.
        stands_for: Option<NodeId>,
    },
    Items(std::vec::IntoIter<Pending<'a>>),
}

#[derive(Clone, Copy)]
enum Pending<'a> {
    Item(Item<'a>, Option<NodeId>),
    /// A collection without its entries.
    Enter(Source<'a>),
    Leave(Source<'a>),
}

enum Step<'a> {
    Node {
        source: Source<'a>,
        is_copy: bool,
        stands_for: Option<NodeId>,
    },
    Key(&'a str),
    Nothing,
    Leave(Source<'a>),
}

struct Steps<'a, 'e> {
    expected: &'e Expected<'a>,
    open: Vec<Frame<'a>>,
}

impl<'a> Steps<'a, '_> {
    fn push(&mut self, source: Source<'a>, is_copy: bool, stands_for: Option<NodeId>) {
        self.open.push(Frame::Walk {
            walk: source.tree.walk(source.node),
            tree: source.tree,
            root: source.node,
            is_copy,
            stands_for,
        });
    }

    fn push_items(&mut self, items: Vec<Pending<'a>>) {
        self.open.push(Frame::Items(items.into_iter()));
    }
}

impl<'a> Iterator for Steps<'a, '_> {
    type Item = Step<'a>;

    fn next(&mut self) -> Option<Step<'a>> {
        loop {
            let expected = self.expected;
            let (tree, root, is_copy, visit, stands_for) = match self.open.last_mut()? {
                Frame::Items(items) => {
                    match items.next() {
                        None => drop(self.open.pop()),
                        Some(Pending::Leave(source)) => return Some(Step::Leave(source)),
                        Some(Pending::Enter(source)) => {
                            return Some(Step::Node {
                                source,
                                is_copy: false,
                                stands_for: None,
                            });
                        }
                        Some(Pending::Item(Item::Key(key), _)) => return Some(Step::Key(key)),
                        Some(Pending::Item(Item::Nothing, _)) => return Some(Step::Nothing),
                        Some(Pending::Item(Item::Value(source), stands_for)) => self.push(source, false, stands_for),
                    }
                    continue;
                }
                Frame::Walk {
                    walk,
                    tree,
                    root,
                    is_copy,
                    stands_for,
                } => {
                    let Some(visit) = walk.next() else {
                        self.open.pop();
                        continue;
                    };
                    if let Visit::Enter(id) = visit
                        && expected.is_base(tree)
                        && !*is_copy
                        && (expected.deleted.contains(&id) && id != *root
                            || expected.replaced.contains_key(&id)
                            || expected.orders.contains_key(&id)
                            || expected.before.contains_key(&id) && id != *root)
                    {
                        walk.leave_out(id);
                    }
                    (*tree, *root, *is_copy, visit, stands_for.take())
                }
            };
            let (Visit::Enter(id) | Visit::Leave(id)) = visit;
            let source = Source { tree, node: id };
            let has_changes = expected.is_base(tree) && !is_copy;
            if let Visit::Leave(_) = visit {
                let Some(added) = expected.added.get(&id).filter(|_| has_changes) else {
                    return Some(Step::Leave(source));
                };
                let items = added.iter().map(|item| Pending::Item(*item, None));
                self.push_items(items.chain([Pending::Leave(source)]).collect());
                continue;
            }
            if has_changes {
                // a moved entry has a walk of its own at its new place
                if expected.deleted.contains(&id) && id != root {
                    continue;
                }
                if let Some(new) = expected.before.get(&id).filter(|_| id != root) {
                    let items = new.iter().map(|item| Pending::Item(*item, None));
                    self.push_items(items.chain([Pending::Item(Item::Value(source), None)]).collect());
                    continue;
                }
                if let Some(order) = expected.orders.get(&id) {
                    let items = in_order(tree, id, order).map(|node| Item::Value(Source { tree, node }));
                    let items = items.map(|item| Pending::Item(item, None));
                    let around = [Pending::Enter(source)].into_iter().chain(items);
                    self.push_items(around.chain([Pending::Leave(source)]).collect());
                    continue;
                }
                if let Some(new) = expected.replaced.get(&id) {
                    self.push_items(vec![Pending::Item(*new, Some(id))]);
                    continue;
                }
            }
            if tree.node(id).kind == Kind::Alias
                && expected.is_written_out(source, is_copy)
                && let Some(target) = tree.anchors().target(id)
            {
                self.push(Source { tree, node: target }, true, None);
                continue;
            }
            return Some(Step::Node {
                source,
                is_copy,
                stands_for,
            });
        }
    }
}

/// The keys and values of a map, or the items of a list.
fn in_order(tree: &Tree, collection: NodeId, order: &[usize]) -> impl Iterator<Item = NodeId> {
    let children: Vec<NodeId> = tree.children(collection).collect();
    let width = if tree.node(collection).kind == Kind::Map { 2 } else { 1 };
    let entries = order.iter().map(move |index| index * width..(index + 1) * width);
    let nodes = entries.map(move |entry| children.get(entry).unwrap_or_default().to_vec());
    nodes.collect::<Vec<_>>().into_iter().flatten()
}

impl Expected<'_> {
    fn is_written_out(&self, alias: Source, is_copy: bool) -> bool {
        match self.aliases {
            _ if is_copy => true,
            Aliases::Gone => true,
            Aliases::Stay => false,
            Aliases::StayInside(span) => {
                let target = alias.tree.anchors().target(alias.node);
                target.is_some_and(|target| !span.contains(alias.tree.node(target).outer()))
            }
        }
    }
}

struct Comparison<'a, 'e, 'text> {
    expected: &'e Expected<'a>,
    after: &'e Tree<'text>,
    /// Maps each anchored node to its place in the new text.
    partners: HashMap<(*const Tree<'a>, NodeId), NodeId>,
    /// Replaced spans of the old text and what is there now.
    moved: Vec<(Span, NodeId)>,
    nodes: usize,
}

impl<'a> Comparison<'a, '_, '_> {
    fn document(&mut self, item: Item<'a>, found: Option<NodeId>) -> Result<()> {
        let mut expected = Steps {
            expected: self.expected,
            open: vec![Frame::Items(vec![Pending::Item(item, None)].into_iter())],
        };
        if self.expected.aliases == Aliases::Gone
            && let Item::Value(source) = item
        {
            expected.open.clear();
            expected.push(source, true, None);
        }
        let after = self.after;
        let mut found = found.into_iter().flat_map(|root| after.walk(root));
        let other_number = "the number of entries changes";
        loop {
            match (expected.next(), found.next()) {
                (None, None) => return Ok(()),
                (Some(Step::Leave(_)), Some(Visit::Leave(_))) => {}
                (
                    Some(Step::Node {
                        source,
                        is_copy,
                        stands_for,
                    }),
                    Some(Visit::Enter(new)),
                ) => {
                    self.nodes += 1;
                    self.same_node(source, is_copy, new)?;
                    if let Some(old) = stands_for
                        .zip(self.expected.base)
                        .map(|(old, base)| base.node(old).outer())
                    {
                        self.moved.push((old, new));
                    }
                }
                (Some(Step::Key(key)), Some(Visit::Enter(new))) => {
                    self.nodes += 1;
                    let is_text = after.node(new).kind == Kind::Scalar && after.is_tagged(new, "str");
                    if !is_text || after.value(new) != key || after.reading(new).needs_quotes() {
                        let message = format!("the new key {} would become something else", excerpt(key));
                        return Err(self.expected.wrong(None, message));
                    }
                }
                (Some(Step::Nothing), Some(Visit::Enter(new))) => {
                    self.nodes += 1;
                    if !after.is_tagged(new, "null") || after.anchor(new).is_some() {
                        return Err(self
                            .expected
                            .wrong(None, "an empty value would become something else".into()));
                    }
                }
                (Some(Step::Node { source, .. } | Step::Leave(source)), _) => {
                    return Err(self.expected.wrong(Some(source), other_number.into()));
                }
                (_, _) => return Err(self.expected.wrong(None, other_number.into())),
            }
        }
    }

    fn same_node(&mut self, source: Source<'a>, is_copy: bool, new: NodeId) -> Result<()> {
        let Source { tree, node } = source;
        let wrong = |message: String| Err(self.expected.wrong(Some(source), message));
        if let Some(message) = difference(tree, node, self.after, new, is_copy) {
            return wrong(message);
        }
        if tree.node(node).kind == Kind::Alias {
            if !self.leads_to_same(source, new) {
                let name = shown_name(tree.alias(node));
                let problem = wrong(format!("the alias *{name} {OTHER_ALIAS}"));
                return match self.after.anchors().target(new) {
                    None => problem,
                    Some(_) => problem.map_err(|problem| Problem {
                        hint: format!(
                            "another anchor &{name} would come before it, use a different name for one of them"
                        ),
                        ..problem
                    }),
                };
            }
        } else if tree.node(node).anchor.is_some() && !is_copy {
            self.partners.insert((std::ptr::from_ref(tree), node), new);
        }
        Ok(())
    }

    fn leads_to_same(&self, alias: Source<'a>, new: NodeId) -> bool {
        let Source { tree, node } = alias;
        let key = std::ptr::from_ref(tree);
        let found = self.after.anchors().target(new);
        let given = self.expected.targets.get(&(key, node)).copied();
        let (target, target_tree) = match (tree.anchors().target(node), given, self.expected.base) {
            (_, Some(target), Some(base)) => (target, std::ptr::from_ref(base)),
            (Some(target), _, _) => (target, key),
            // a new anchor may be what an unknown alias waits for
            (None, _, _) => return true,
        };
        let Some(found) = found else { return false };
        match self.partners.get(&(target_tree, target)) {
            Some(partner) => *partner == found,
            None => self.is_moved(target, target_tree, found),
        }
    }

    /// The anchor was in a replaced value and is now in the new one.
    fn is_moved(&self, target: NodeId, target_tree: *const Tree<'a>, found: NodeId) -> bool {
        let Some(base) = self.expected.base.filter(|base| std::ptr::eq(*base, target_tree)) else {
            return false;
        };
        let old = base.node(target).outer();
        self.moved.iter().any(|(span, new)| {
            if self.expected.inner_anchors_move {
                span.contains(old) && self.after.node(*new).outer().contains(self.after.node(found).outer())
            } else {
                *span == old && *new == found
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn edit(text: &str, old: &str, new: &str) -> Edit {
        let start = text.find(old).unwrap();
        Edit {
            span: Span::new(start, start + old.len()),
            text: new.into(),
        }
    }

    fn replace(text: &str, path: &str, value: &str, edits: &[(&str, &str)]) -> Result<String> {
        let (tree, value) = (parse(text), parse(value));
        let places = Places::new(&tree);
        let mut expected = Expected::like(&places);
        let old = tree.find(0, &path.parse().unwrap()).unwrap().value;
        expected.replace(old, Item::whole(&value));
        expected
            .comments
            .extend(value.comments().map(|comment| value.raw(comment.span)));
        let edits: Vec<_> = edits.iter().map(|(old, new)| edit(text, old, new)).collect();
        Ok(expected.prove(&places, &edits)?.0)
    }

    fn message(result: Result<String>) -> String {
        result.unwrap_err().to_string()
    }

    const TEXT: &str = "# top\na: 1   # one\nb:\n  - x\n  - \"no\"\nc:   'z' # two\nd: 5\n";

    #[test]
    fn two_marks_that_meet_are_a_new_action() {
        for (before, after, is_same) in [
            ("[a, {{ x }}]", "[{{ x }}]", true),
            ("{a, {% x %}, b}", "{ {% x %}, b}", true),
            ("{a, {% x %}, b}", "{{% x %}, b}", false),
            ("{{ x }} {a}", "{{ x }} {{a}", false),
            ("{{ x }} {a}", "{{ x }} {#a}", true),
            ("{% x %} {a}", "{% x %} {#a}", false),
            ("{{ x }} {{a", "{{ x }} a", true),
            ("{{ x }} {{a", "{{ x }} {{a}}", false),
        ] {
            assert_eq!(has_same_actions(before, after), is_same, "{before} to {after}");
        }
    }

    #[test]
    fn a_right_change_is_accepted() {
        let after = replace(TEXT, "a", "2", &[("1", "2")]).unwrap();
        assert_eq!(after, TEXT.replace("a: 1", "a: 2"));
        replace(TEXT, "b", "[x, 5]", &[("\n  - x\n  - \"no\"", " [x, 5]")]).unwrap();
        replace(TEXT, "c", "[z]", &[("'z'", "[z]")]).unwrap();
        replace(TEXT, "a", "x: 1", &[("1   # one", "# one\n  x: 1")]).unwrap();
    }

    #[test]
    fn a_wrong_value_is_found() {
        for (path, value, edits, expected) in [
            ("a", "2", ("1", "3"), "the value of a changes"),
            ("a", "2", ("1", "'2'"), "the type changes"),
            ("a", "no", ("1", "\"no\""), "means something else with quotes"),
            ("a", "\"no\"", ("1", "no"), "means something else with quotes"),
            ("a", "[2]", ("1", "[2, 3]"), "the number of entries"),
            ("b[0]", "z", ("\n  - x\n", "\n  - z\n  - y\n"), "becomes"),
            ("d", "x: 1", ("5\n", "\nx: 1\n"), "becomes"),
        ] {
            let found = replace(TEXT, path, value, &[edits]);
            let found = found.map_or_else(|problem| problem.to_string(), |text| format!("accepted:\n{text}"));
            assert!(
                found.contains(expected) || expected == "becomes" && found.contains("changes"),
                "{path} to {value}: {found}"
            );
        }
    }

    #[test]
    fn a_change_in_another_place_is_found() {
        for (edits, expected) in [
            ([("1", "2"), ("x\n", "y\n")], "outside of the change"),
            ([("1", "2"), ("'z'", "\"z\"")], "outside of the change"),
            ([("1", "2"), ("c:   ", "c: ")], "outside of the change"),
            ([("1", "2"), ("# two", "# three")], "outside of the change"),
            ([("1", "2"), ("- \"no\"", "- no")], "outside of the change"),
            ([("1", "2"), ("\nd: 5\n", "\n\nd: 5\n")], "outside of the change"),
            ([("1", "2"), ("d: 5", "d: 5\ne: 6")], "outside of the change"),
            ([("1", "2"), ("# one", "# ONE")], "the comment \"# one\" would be lost"),
            ([("1", "2"), ("   # one", " # one # x")], "would be lost"),
            (
                [("1", "2"), ("# one", "# one\n# new")],
                "the comment \"# new\" would be new",
            ),
        ] {
            assert!(message(replace(TEXT, "a", "2", &edits)).contains(expected), "{edits:?}");
        }
    }

    #[test]
    fn the_data_is_compared_on_its_own() {
        let check = |after: &str| {
            let (tree, after) = (parse(TEXT), parse(after));
            Expected::like(&Places::new(&tree)).check(&after)
        };
        assert_eq!(check(TEXT).unwrap(), Checked { nodes: 11, comments: 3 });
        assert_eq!(
            check(&TEXT.replace("'z'", "z")).unwrap().nodes,
            11,
            "the layout does not matter here"
        );
        for (old, new) in [
            ("a: 1", "a: 1.0"),
            ("a: 1", "A: 1"),
            ("\"no\"", "no"),
            ("- x\n", "- x\n  -\n"),
            ("d: 5\n", ""),
            ("d: 5\n", "d: 5\n---\n"),
            ("# top\n", ""),
            ("'z'", "&y 'z'"),
            ("- x\n  - \"no\"", "- \"no\"\n  - x"),
            ("'z'", "['z']"),
            ("'z'", "["),
        ] {
            assert!(check(&TEXT.replacen(old, new, 1)).is_err(), "{old} may become {new}");
        }
    }

    #[test]
    fn aliases_have_to_lead_to_the_same_value() {
        let text = "a: &x 1\nb: &x 2\nc: *x\nd: 3\n";
        replace(text, "d", "*x", &[("3", "*x")]).unwrap();
        replace(text, "d", "&x 4", &[("3", "&x 4")]).unwrap();
        for (path, value, edits) in [
            ("a", "&y 1", [("&x 1", "&y 1")]),
            ("d", "*y", [("3", "*y")]),
            ("b", "&y 2", [("&x 2", "&y 2")]),
            ("b", "2", [("&x 2", "2")]),
        ] {
            let found = replace(text, path, value, &edits);
            assert_eq!(found.is_ok(), path == "a", "{path} to {value}: {found:?}");
        }
        let text = "a: 0\nb: &x 2\nc: 3\nd: *x\n";
        assert!(message(replace(text, "c", "&x 4", &[("3", "&x 4")])).contains("*x would get another value"));
        replace(text, "b", "&x [2]", &[("&x 2", "&x [2]")]).unwrap();
        let text = "a:\n  b: &x 1\nc: *x\n";
        let found = replace(text, "a", "{b: &x 2}", &[("\n  b: &x 1", " {b: &x 2}")]);
        assert!(message(found).contains("*x would get another value"));
    }

    #[test]
    fn entries_can_be_new_or_gone() {
        let text = "a: 1\nb: [x, y] # c\nd:\n  - 1\n  - 2\n";
        let tree = parse(text);
        let places = Places::new(&tree);
        let find = |path: &str| tree.find(0, &path.parse().unwrap()).unwrap();
        let check = |change: &dyn Fn(&mut Expected), edits: &[(&str, &str)]| {
            let mut expected = Expected::like(&places);
            change(&mut expected);
            let edits: Vec<_> = edits.iter().map(|(old, new)| edit(text, old, new)).collect();
            expected.prove(&places, &edits).map(|(text, _)| text)
        };
        let delete =
            |path: &'static str| move |expected: &mut Expected| expected.delete(find(path).key, find(path).value);
        check(&delete("a"), &[("a: 1\n", "")]).unwrap();
        check(&delete("b[1]"), &[(", y", "")]).unwrap();
        check(&delete("d[0]"), &[("  - 1\n", "")]).unwrap();
        assert!(check(&delete("a"), &[("a: 1", "")]).is_ok());
        for (change, edits) in [
            (delete("a"), vec![]),
            (delete("b[1]"), vec![("x, y", "y")]),
            (delete("b[1]"), vec![(", y] # c", "]")]),
            (delete("d[0]"), vec![("  - 1\n  - 2\n", "")]),
            (delete("a"), vec![("a: 1\n", ""), ("- 2", "-  2")]),
        ] {
            assert!(check(&change, &edits).is_err(), "{edits:?}");
        }
        let add = |expected: &mut Expected| {
            expected.add(find("d").value, [Item::Nothing]);
            expected.add(find("").value, [Item::Key("on"), Item::Nothing]);
        };
        check(&add, &[("- 2\n", "- 2\n  -\n\"on\":\n")]).unwrap();
        assert!(
            check(&add, &[("- 2\n", "- 2\n  -\non:\n")]).is_err(),
            "some programs read on as true"
        );
        assert!(check(&add, &[("- 2\n", "- 2\n  - ''\n\"on\":\n")]).is_err());
        assert!(check(&add, &[("- 2\n", "- 2\n\"on\":\n")]).is_err());
        let insert = |expected: &mut Expected| expected.insert_before(find("d[0]").value, Item::Nothing);
        check(&insert, &[("d:\n", "d:\n  - ~\n")]).unwrap();
        assert!(check(&insert, &[("- 1\n", "- 1\n  - ~\n")]).is_err());
    }

    #[test]
    fn written_out_aliases_are_compared_with_their_value() {
        let text = "a: &x {k: &y [1], m: *y}\nb: {n: *x, o: &z 1, p: *z}\n";
        let tree = parse(text);
        let node = tree.find(0, &"b".parse().unwrap()).unwrap().value;
        let mut expected = Expected::documents(vec![Item::Value(Source { tree: &tree, node })]);
        expected.aliases = Aliases::StayInside(tree.node(node).outer());
        let check = |expected: &Expected, after: &str| expected.check(&parse(after)).is_ok();
        assert!(check(&expected, "n: {k: [1], m: [1]}\no: &z 1\np: *z\n"));
        for wrong in [
            "n: {k: [1], m: [2]}\no: &z 1\np: *z\n",
            "n: {k: &y [1], m: *y}\no: &z 1\np: *z\n",
            "n: {k: [1], m: [1]}\no: 1\np: 1\n",
            "n: {k: [1]}\no: &z 1\np: *z\n",
            "n: *x\no: &z 1\np: *z\n",
        ] {
            assert!(!check(&expected, wrong), "{wrong}");
        }
        expected.aliases = Aliases::Gone;
        assert!(check(&expected, "n: {k: [1], m: [1]}\no: 1\np: 1\n"));
        assert!(!check(&expected, "n: {k: [1], m: [1]}\no: &z 1\np: 1\n"));
    }

    #[test]
    fn the_actions_of_a_template_stay() {
        let text = "{{- if .x }}\na: 1\n{{- end }}\nb: 2\n";
        assert!(parse(text).is_template());
        replace(text, "b", "3", &[("2", "3")]).unwrap();
        assert!(message(replace(text, "b", "3", &[("2", "3"), (".x", ".y")])).contains("outside of the change"));
        assert!(replace(text, "b", "3", &[("2\n", "3\n{{ x }}\n")]).is_err());
        assert!(replace(text, "b", "3", &[("{{- end }}\nb: 2", "b: 3\n{{- end }}")]).is_err());
    }
}
