//! Moves an entry from one map to another. It goes with its lines and its comments.

use crate::change::{Action, Change, Edit};
use crate::cut::JsonPart;
use crate::delete::{comments_of, note_below_with, remove, ways_to_remove};
use crate::editor::{Done, Editor, has_blank_lines, pieces_in_brackets, read_again};
use crate::entries::{Entry, Places};
use crate::expected::{Checked, Expected, Item};
use crate::layout::{
    Fixed, Layout, Why, code_column, goes_on, next_content, shown_comment, switched_off_at, without_last_break,
};
use crate::lines::{
    blanks_before, count_spaces, is_blank_line, is_line_start, line_end, lines, move_lines, next_line, skip_blanks,
    slice, spaces,
};
use crate::parser::template::find_actions;
use crate::path::{Path, Step};
use crate::problem::{Note, Problem, Result};
use crate::program::PROGRAM;
use crate::proof::mistake;
use crate::put::edit;
use crate::put_back::json::add_entry;
use crate::rename::{Key, check_name, is_same_type, key_text, named_key, rename, shown};
use crate::sort::check_actions;
use crate::suggest::path_of;
use crate::template;
use crate::text::{Span, excerpt, line_start, shown_name};
use crate::tree::{Comment, Kind, NodeId, Style, Tree, Visit};
use crate::write::{is_json, parse_plain};
use std::collections::{HashMap, HashSet};

/// So many places with an alias or `<<` get a note of their own.
const MOST_NAMED: usize = 5;

impl Editor<'_> {
    /// Moves an entry to another path of the same document, as the last one of the map there. If its map stays the same,
    /// only its key changes.
    pub fn move_entry(&mut self, document: usize, path: &Path, to: &Path) -> Result<&mut Self> {
        self.step(|places| move_entry(places, document, path, to))
    }
}

struct Move<'a, 't> {
    places: &'a Places<'t>,
    path: &'a Path,
    to: &'a Path,
    key: Key,
    entry: Entry,
    /// The map that gets the entry.
    map: NodeId,
    name: &'a str,
    /// The new text of the key.
    key_text: String,
    layout: Layout,
    part: Span,
    /// All nodes of the old text in their new order.
    order: Vec<NodeId>,
}

pub(crate) fn move_entry(places: &Places, document: usize, path: &Path, to: &Path) -> Result<Done> {
    let tree = places.tree;
    let value = template::own_value(places, document, path)?.value;
    let Some(entry) = places.entry_of(value).filter(|entry| entry.key.is_some()) else {
        let (what, hint) = if path.is_empty() {
            ("the whole document", String::new())
        } else {
            (
                "an item of a list",
                format!("{PROGRAM} patch can move it, with {{op: move, from: /a/0, path: /b/0}}"),
            )
        };
        let message = format!("{} is {what}, and only a key of a map can be moved", path.name());
        return Err(Problem::new("wrong-move", message, hint).at(tree.place_of(value)));
    };
    let key = named_key(places, value, path.clone()).map_err(|problem| problem.during(cannot(path, to)))?;
    let (map, name) = new_place(places, document, path, to, value)?;
    if map == entry.owner {
        return if tree.value(key.id) == name {
            Ok(Done {
                text: places.text.to_string(),
                checked: Checked::default(),
                changes: Vec::new(),
                notes: Vec::new(),
            })
        } else {
            rename(places, vec![key], name).map_err(|(_, problem)| problem)
        };
    }
    let start = |id: NodeId| places.true_line(tree.node(id).span.start);
    match tree.find(document, to) {
        Ok(there) => {
            let place = there.key.unwrap_or(there.value);
            let from = if there.alias.is_some() {
                " and comes from <<"
            } else {
                ""
            };
            let message = format!("{to} is there already, on line {}{from}", start(place));
            return Err(wrong(message, "delete that one first, or choose another name")
                .at(tree.place_of(key.id))
                .during(cannot(path, to)));
        }
        Err(problem) if problem.is_missing() => {}
        Err(problem) => return Err(problem),
    }
    if tree.is_json() && !places.comments.is_empty() {
        return move_in_json(places, (document, path, to), &entry, name)
            .map_err(|problem| problem.during(cannot(path, to)));
    }
    Move::new(places, path, to, key, entry, map, name)
        .and_then(|moving| moving.done())
        .map_err(|problem| problem.during(cannot(path, to)))
}

/// In JSON, an entry and its comments are cut out and added again, as for `split` and `combine`.
fn move_in_json(
    places: &Places,
    (document, path, to): (usize, &Path, &Path),
    entry: &Entry,
    name: &str,
) -> Result<Done> {
    let entries = places.entries(entry.owner);
    let layout = Layout::of(places, entry.owner).ok();
    let own = comments_of(places, &entries, entry.index, false);
    // a heading stays
    let part = layout.as_ref().and_then(|layout| layout.parts.get(entry.index));
    let stay = part.map_or(0, |part| own.partition_point(|comment| comment.span.end <= part.start));
    let own = own.get(stay..).unwrap_or_default();
    let range = own.iter().fold(places.node(entry.value).span, |range, comment| Span {
        start: range.start.min(comment.span.start),
        end: range.end.max(comment.span.end),
    });
    let part = JsonPart::of(places, entry.value, range).text(places.newline);
    let (removed, mut all) = remove(places, entry, own)?;
    let around = to.split_last().map(|(around, _)| around).unwrap_or_default();
    let (text, checked) = add_entry(&removed, places.tree, &around, name, &part).map_err(|problem| {
        if problem.code == "comment-in-brackets" {
            wrong(
                "the brackets there have a comment in them",
                "write the first entry there yourself",
            )
        } else {
            problem
        }
    })?;
    if read_again(&text, places.tree.syntax).comments().count() != places.comments.len() {
        return Err(wrong("a comment would be lost", &mistake()));
    }
    all += checked;
    Ok(Done {
        text,
        checked: all,
        changes: vec![Change {
            document,
            path: path.clone(),
            action: Action::Move(to.clone()),
        }],
        notes: layout.map_or(Vec::new(), |layout| notes_about_fixed(places, &layout, entry.index)),
    })
}

fn name_of(places: &Places, layout: &Layout, index: usize) -> Option<String> {
    let key = layout.entries.get(index)?.key?;
    Some(excerpt(&places.tree.value(key)))
}

/// The comments that touch the entry `index`, if a rule decides whether they stay.
fn notes_about_fixed(places: &Places, layout: &Layout, index: usize) -> Vec<Note> {
    let tree = places.tree;
    let name = |index: usize| name_of(places, layout, index);
    let own_name = name(index).unwrap_or_default();
    let (above, below) = (index.checked_sub(1).and_then(name), name(index + 1));
    let note = |fixed: &Fixed| {
        let text = shown_comment(tree.raw(fixed.comment));
        let now = |other: &Option<String>, where_: &str| {
            let now = other.as_ref().map(|other| format!(" and is now {where_} {other}"));
            now.unwrap_or_default()
        };
        let message = match fixed.why {
            Why::Top => "the comment at the top stays, because it can be about the whole file".into(),
            Why::Heading => format!(
                "{text} stays as a heading, it was above {own_name}{}",
                now(&below, "above")
            ),
            Why::End => format!(
                "{text} stays at the end, it was below {own_name}{}",
                now(&above, "below")
            ),
            Why::SwitchedOff => format!("{text} counts as switched off and goes with {own_name}"),
        };
        Note::new(message).at(tree.place(fixed.comment.start))
    };
    layout
        .fixed
        .iter()
        .filter(|fixed| fixed.index == index)
        .map(note)
        .collect()
}

fn cannot(path: &Path, to: &Path) -> String {
    format!("{} cannot be moved to {}", path.name(), to.name())
}

fn wrong(message: impl Into<String>, hint: &str) -> Problem {
    Problem::new("wrong-move", message, hint)
}

/// The map that gets the entry, and the key there.
fn new_place<'p>(
    places: &Places,
    document: usize,
    path: &Path,
    to: &'p Path,
    value: NodeId,
) -> Result<(NodeId, &'p str)> {
    let tree = places.tree;
    let stop = |message: String| Err(wrong(message, "").during(cannot(path, to)));
    let Some((around, last)) = to.split_last() else {
        return stop("the new place needs a key".into());
    };
    let found = match template::own_value(places, document, &around) {
        Ok(found) => found.value,
        Err(problem) if problem.is_missing() => {
            return stop(format!(
                "there is no map at {}, so it has to be written first",
                around.name()
            ));
        }
        Err(problem) => return Err(problem),
    };
    if std::iter::successors(Some(found), |id| tree.parent(*id)).any(|id| id == value) {
        return stop("this place is inside of it".into());
    }
    let node = tree.node(found);
    match (node.kind, last.as_key()) {
        (Kind::Alias, _) => return Err(template::comes_from_alias(places, found, to)),
        (Kind::List, _) => {
            return stop(format!(
                "{} is a list, and an entry can only go into a map",
                around.name()
            ));
        }
        (Kind::Map, Some(name)) => {
            template::check_collection(places, found, &around)?;
            return Ok((found, name));
        }
        (Kind::Map, None) => return stop("the new place needs a key and no number".into()),
        (Kind::Scalar, _) => {}
    }
    stop(if node.style == Style::Empty {
        format!("{} has no value yet, so it is no map", around.name())
    } else {
        format!("{} is a single value and no map", around.name())
    })
}

impl<'a, 't> Move<'a, 't> {
    fn new(
        places: &'a Places<'t>,
        path: &'a Path,
        to: &'a Path,
        key: Key,
        entry: Entry,
        map: NodeId,
        name: &'a str,
    ) -> Result<Move<'a, 't>> {
        let tree = places.tree;
        let layout = Layout::of(places, entry.owner)?;
        let node = tree.node(key.id);
        let key_text = if tree.value(key.id) == name {
            tree.raw(node.span).to_string()
        } else {
            check_name(places, name)?;
            if node.anchor.is_some() || node.tag.is_some() {
                return Err(wrong("its key has an anchor or a tag and cannot get another name", ""));
            }
            let key = Key { map, ..key.clone() };
            key_text(places, &key, name, node.style == Style::Double && is_json(places))
        };
        let part = layout.parts.get(entry.index).copied().unwrap_or_default();
        let moving = Move {
            places,
            path,
            to,
            map,
            name,
            key_text,
            layout,
            part,
            order: new_order(tree, &entry, key.id, map),
            entry,
            key,
        };
        moving.check_template()?;
        moving.check_anchors()?;
        Ok(moving)
    }

    fn done(self) -> Result<Done> {
        let (text, checked) = self.written()?;
        let after = read_again(&text, self.places.tree.syntax);
        self.refuse_equal_key(&after)?;
        let mut notes = self.notes_about_comments();
        notes.extend(self.notes_at_other_places(&after));
        Ok(Done {
            text,
            checked,
            changes: vec![Change {
                document: self.places.node(self.map).document as usize,
                path: self.path.clone(),
                action: Action::Move(self.to.clone()),
            }],
            notes,
        })
    }

    fn written(&self) -> Result<(String, Checked)> {
        let (places, tree) = (self.places, self.places.tree);
        let name_tree = parse_plain(&self.key_text);
        let mut expected = Expected::like(places);
        expected.move_entry(tree, self.key.id, self.entry.value, self.map);
        if tree.value(self.key.id) != self.name {
            let is_type = is_same_type(tree, self.key.id, &self.key_text);
            let item = if is_type {
                Item::whole(&name_tree)
            } else {
                Item::Key(self.name)
            };
            expected.replace(self.key.id, item);
        }
        let entries = places.entries(self.entry.owner);
        let before = self.entry.index.checked_sub(1).and_then(|index| entries.get(index));
        let comma = before.filter(|_| places.is_flow(self.entry.owner));
        let start = comma.map_or(self.part.start as usize, |before| places.end(before.value));
        expected.areas.push(Span::new(start, self.part.end as usize));
        let own = self.own_comments();
        let stands_apart = self.stands_apart()?;
        let mut first_problem = None;
        for removal in ways_to_remove(places, &self.entry, own) {
            for has_gap in [stands_apart, !stands_apart] {
                let mut edits = self.insertion(has_gap, &removal)?;
                edits.extend(removal.iter().cloned());
                let proven = expected.prove(places, &edits).and_then(|done| {
                    let after = read_again(&done.0, tree.syntax);
                    self.check_lines(&Places::new(&after))?;
                    Ok(done)
                });
                match proven {
                    Ok(done) => return Ok(done),
                    Err(problem) => first_problem = first_problem.or(Some(problem)),
                }
            }
        }
        Err(self.explained(first_problem.unwrap_or_else(|| wrong("there is no way to write it", ""))))
    }

    /// The comments that go with the entry.
    fn own_comments(&self) -> &[Comment] {
        self.places
            .comments_between(self.part.start as usize, self.part.end as usize)
    }

    fn is_block(&self) -> bool {
        !self.places.is_flow(self.entry.owner)
    }

    /// Empty braces outside of other brackets become lines.
    fn goes_into_lines(&self) -> bool {
        let is_empty = self.places.node(self.map).first.is_none();
        !self.places.is_flow(self.map) || is_empty && !self.places.is_in_brackets(self.map)
    }

    /// Without a blank line, a comment there would also be about the new entry.
    fn stands_apart(&self) -> Result<bool> {
        let places = self.places;
        if places.is_flow(self.map) {
            return Ok(self.comment_in_filled_map().is_some());
        }
        let layout = Layout::of(places, self.map)?;
        let is_about_more = |why| matches!(why, Why::End | Why::Heading);
        let end = end_of_last(places, &layout, self.part);
        let column = layout.entries.last().map_or(0, |last| places.column(last.start));
        let has_comment = places.comments_between(0, end).last().is_some_and(|last| {
            let start = last.span.start as usize;
            last.has_own_line && next_line(places.text, start) == end && places.column(start) <= column
        });
        Ok(has_comment
            || has_blank_lines(places, &layout.entries)
            || layout.fixed.iter().any(|fixed| is_about_more(fixed.why)))
    }

    /// The last comment that is indented deeper than the key of an empty map.
    fn comment_in_filled_map(&self) -> Option<&Comment> {
        let places = self.places;
        let around = places.entry_of(self.map).filter(|_| self.goes_into_lines())?;
        let entries = places.entries(around.owner);
        let end = places.range_in_document(&entries, around.index).end as usize;
        let comments = places.comments_between(places.end(self.map), end).iter();
        let column = places.column(around.start);
        let is_inside =
            |comment: &&Comment| comment.has_own_line && places.column(comment.span.start as usize) > column;
        comments.rev().find(is_inside)
    }

    fn insertion(&self, has_gap: bool, removal: &[Edit]) -> Result<Vec<Edit>> {
        let places = self.places;
        let (text, node) = (places.text, places.node(self.map));
        let span = node.span;
        if node.first.is_none()
            && !places
                .comments_between(span.start as usize, span.end as usize)
                .is_empty()
        {
            return Err(wrong(
                "the braces there have a comment in them",
                "take the braces away first",
            ));
        }
        if !self.goes_into_lines() {
            let piece = self.piece_for_brackets()?;
            return if node.first.is_none() {
                Ok(vec![edit(span.start as usize + 1, span.end as usize - 1, piece)])
            } else {
                pieces_in_brackets(places, self.map, &[piece])
            };
        }
        let around = places.entry_of(self.map);
        if let (true, Some(around)) = (node.first.is_none(), around) {
            let Some(mark) = around.mark.filter(|_| around.key.is_some()) else {
                return self.behind_dash(span);
            };
            let from = blanks_before(text, span.start as usize).max(mark);
            let column = places.column(around.start) + places.step(self.map);
            let end = self
                .comment_in_filled_map()
                .map_or(span.end, |comment| comment.span.end);
            let lines = self.lines_at(next_line(text, end as usize), column, has_gap, removal)?;
            return Ok(vec![edit(from, span.end as usize, ""), lines]);
        }
        let layout = Layout::of(places, self.map)?;
        let Some(last) = layout.entries.last() else {
            return Err(wrong("there is no way to write it", ""));
        };
        let column = places.column(last.start);
        Ok(vec![self.lines_at(
            end_of_last(places, &layout, self.part),
            column,
            has_gap,
            removal,
        )?])
    }

    fn lines_at(&self, at: usize, column: usize, has_gap: bool, removal: &[Edit]) -> Result<Edit> {
        let (places, text) = (self.places, self.places.text);
        let gap = if has_gap { places.newline } else { "" };
        let lines = self.lines(column)?;
        if is_line_start(text, at) {
            // the blank lines of a text behind |+ also kept the next lines apart
            let above = without_last_break(slice(text, 0, at));
            let is_apart = |text: &str| is_blank_line(text, line_start(text, text.len()));
            let below = if at < text.len() && is_apart(above) && !is_apart(without_last_break(&lines)) {
                places.newline
            } else {
                ""
            };
            return Ok(edit(at, at, format!("{gap}{lines}{below}")));
        }
        // the last line of the file has no line break, and it can be the one that goes
        let is_gone = |edit: &Edit| edit.span.end as usize == at && is_line_start(text, edit.span.start as usize);
        let first = if removal.iter().any(is_gone) {
            ""
        } else {
            places.newline
        };
        let lines = if places.is_block_text(places.last_leaf(self.entry.value)) {
            &lines
        } else {
            without_last_break(&lines)
        };
        Ok(edit(at, at, format!("{first}{gap}{lines}")))
    }

    /// The first entry of an empty map in a list.
    fn behind_dash(&self, braces: Span) -> Result<Vec<Edit>> {
        let (places, text) = (self.places, self.places.text);
        let (start, end) = (braces.start as usize, braces.end as usize);
        if self.is_block()
            && !places
                .comments_between(self.part.start as usize, self.entry.start)
                .is_empty()
        {
            let message = "the comment above it would have to go to the line of the dash";
            return Err(wrong(message, "move the comment to another place first"));
        }
        if places.has_properties(self.map) {
            return Err(wrong(
                "the braces there have an anchor or a tag",
                "write the map without braces first",
            ));
        }
        if skip_blanks(text, end) < line_end(text, end) {
            return Err(wrong("there is a comment behind the braces", "move the comment first"));
        }
        let lines = self.lines(places.column(start))?;
        let lines = without_last_break(&lines).trim_start_matches(' ');
        Ok(vec![edit(start, end, lines)])
    }

    /// The lines of the entry at another column, with a line break at the end.
    fn lines(&self, column: usize) -> Result<String> {
        let places = self.places;
        let mut lines = if self.is_block() {
            self.check_comments_on_the_left(column)?;
            let (start, _) = self.layout.lines(places, self.entry.index);
            let lines = start + &self.with_key(self.part);
            move_lines(&lines, places.column(self.entry.start), column, true)
        } else {
            let first = spaces(column);
            first + &self.shifted(self.piece(), column)
        };
        if !lines.ends_with(['\n', '\r']) {
            lines += places.newline;
        }
        Ok(lines)
    }

    /// A part of the text with the new key in it.
    fn with_key(&self, part: Span) -> String {
        let (text, key) = (self.places.text, self.places.node(self.key.id).span);
        let before = slice(text, part.start as usize, key.start as usize);
        let after = slice(text, key.end as usize, part.end as usize);
        format!("{before}{}{after}", self.key_text)
    }

    /// The key and the value with a colon and a blank between them.
    fn piece(&self) -> String {
        let places = self.places;
        let key = places.node(self.key.id);
        let before = slice(places.text, key.outer_start as usize, key.span.start as usize);
        let value = slice(
            places.text,
            places.start(self.entry.value),
            places.end(self.entry.value),
        );
        let blank = if value.is_empty() { "" } else { " " };
        format!("{before}{}:{blank}{value}", self.key_text)
    }

    /// The other lines of a text in brackets move like the first one.
    fn shifted(&self, piece: String, column: usize) -> String {
        let start = self.places.line_start(self.entry.start);
        move_lines(&piece, count_spaces(self.places.text, start), column, false)
    }

    fn piece_for_brackets(&self) -> Result<String> {
        let places = self.places;
        let value = places.node(self.entry.value);
        let mut piece = if self.is_block() {
            let is_several = value.style == Style::Block || places.is_block_text(self.entry.value);
            let piece = self.piece();
            if is_several || piece.contains(['\n', '\r']) {
                let message = "the map there is in brackets, and this entry has several lines";
                return Err(wrong(message, "write the map without brackets first"));
            }
            if let Some(comment) = self.own_comments().first() {
                let line = places.true_line(comment.span.start);
                let message = format!("the map there is in brackets, where the comment on line {line} has no place");
                return Err(wrong(message, "write the map without brackets first"));
            }
            piece
        } else {
            let there = places.node(self.map).last.unwrap_or(self.map);
            let there = places.line_start(places.start(there));
            self.shifted(self.with_key(self.part), count_spaces(places.text, there))
        };
        // {a:} and {a: !x} are unreadable for many programs
        if value.style == Style::Empty {
            piece += " ";
        }
        Ok(piece)
    }

    /// Without the `#`, such a line would be at another place in the map.
    fn check_comments_on_the_left(&self, column: usize) -> Result<()> {
        let places = self.places;
        let left = places.column(self.entry.start).saturating_sub(column);
        let own = self.own_comments();
        let is_wrong = |comment: &&Comment| {
            comment.has_own_line
                && places.column(comment.span.start as usize) < left
                && switched_off_at(places, comment).is_some()
        };
        let Some(comment) = own.iter().find(is_wrong) else {
            return Ok(());
        };
        let line = places.true_line(comment.span.start);
        let message = format!("line {line} is switched off and cannot move to the left with the other lines");
        Err(wrong(message, "put its # above the first letter of the entry first"))
    }

    /// An entry must not leave a condition or a loop. A file that is also valid YAML can have some in comments and texts.
    fn check_template(&self) -> Result<()> {
        let (places, tree) = (self.places, self.places.tree);
        if tree.is_template() {
            check_actions(places, &self.layout)?;
            // the lines of an empty map are the ones of the map around it
            let around = Some(self.map).filter(|map| places.node(*map).first.is_some());
            if let Some(owner) = around.or(tree.parent(self.map)) {
                check_actions(places, &Layout::of(places, owner)?)?;
            }
        }
        if !places.text.contains("{{") && !places.text.contains("{%") {
            return Ok(());
        }
        let actions = find_actions(places.text.as_bytes());
        let stop = |action: Span, what: &str| {
            let place = tree.place(action.start);
            let message = format!("the template action on line {} {what}", place.line);
            Err(Problem::new("template-action", message, "").at(place))
        };
        let part = (self.part.start as usize, self.part.end as usize);
        if let Some(action) = template::half_of_block(places, &actions, part) {
            return stop(
                action,
                "belongs to a condition or a loop that is not only about this entry",
            );
        }
        let to = if !places.is_flow(self.map) {
            end_of_last(places, &Layout::of(places, self.map)?, self.part)
        } else if self.goes_into_lines() {
            let last = self.comment_in_filled_map().map(|comment| comment.span.end as usize);
            next_line(places.text, last.unwrap_or(places.end(self.map)))
        } else {
            places.end(self.map)
        };
        let between = if to >= part.1 { (part.1, to) } else { (to, part.0) };
        if let Some(action) = template::half_of_block(places, &actions, between) {
            return stop(
                action,
                "is between the two places, and a condition or a loop would not count as before",
            );
        }
        let is_in =
            |action: &&Span, (start, end): (usize, usize)| action.start as usize >= start && action.end as usize <= end;
        let sets = |action: &&Span| template::part_of_block(tree.raw(**action)) == Some(template::Part::Sets);
        let has_action = actions.iter().any(|action| is_in(&action, part));
        let variable = actions
            .iter()
            .filter(|action| has_action && is_in(action, between))
            .find(sets);
        if let Some(action) = variable {
            return stop(*action, "sets a variable between the two places");
        }
        let in_comment = |action: &&Span| {
            let is_own = |comment: &Comment| comment.span.contains(**action);
            template::is_helm_action(tree.raw(**action)) && self.own_comments().iter().any(is_own)
        };
        match actions.iter().find(in_comment) {
            Some(action) => stop(*action, "is in a comment, where Helm runs it too"),
            None => Ok(()),
        }
    }

    fn is_moved(&self, id: NodeId) -> bool {
        let span = self.places.node(id).outer();
        span.start as usize >= self.entry.start && span.end as usize <= self.end() && self.is_below_entry(id)
    }

    fn end(&self) -> usize {
        let key = self.places.end(self.key.id);
        self.places
            .end(self.entry.value)
            .max(key)
            .max(self.entry.mark.unwrap_or_default())
    }

    fn is_below_entry(&self, id: NodeId) -> bool {
        self.around(id).any(|id| id == self.entry.value || id == self.key.id)
    }

    /// A node and all maps and lists around it.
    fn around(&self, id: NodeId) -> impl Iterator<Item = NodeId> {
        std::iter::successors(Some(id), |id| self.places.tree.parent(*id))
    }

    /// An alias has to stay below its anchor.
    fn check_anchors(&self) -> Result<()> {
        let tree = self.places.tree;
        if tree.anchors().are_unused() {
            return Ok(());
        }
        let ranks: HashMap<NodeId, usize> = self.order.iter().enumerate().map(|(rank, id)| (*id, rank)).collect();
        let rank = |id: NodeId| ranks.get(&id).copied().unwrap_or_default();
        let document = self.places.node(self.map).document as usize;
        let anchors = self.places.anchors(document);
        let line = |id: NodeId| self.places.true_line(tree.node(id).span.start);
        let aliases = self
            .places
            .root(document)
            .into_iter()
            .flat_map(|root| tree.aliases_below(root));
        for alias in aliases {
            let Some(target) = tree.anchors().target(alias) else {
                continue;
            };
            let own = tree.alias(alias);
            let name = shown_name(own);
            let place = tree.place_of(alias);
            if self.is_moved(alias) && self.around(self.map).any(|id| id == target) {
                let message = format!(
                    "the alias *{name} on line {} would be inside of its own anchor",
                    line(alias)
                );
                return Err(wrong(message, "").at(place));
            }
            if rank(target) > rank(alias) {
                let (alias, anchor) = (line(alias), line(target));
                let message =
                    format!("line {alias} uses the anchor &{name} of line {anchor}, which would come after it");
                let hint = "write the value in place of the alias first";
                return Err(Problem::new("lost-anchor", message, hint).at(place));
            }
            let same = anchors.get(own).map(Vec::as_slice).unwrap_or_default().iter();
            let nearest = same.filter(|id| rank(**id) < rank(alias)).max_by_key(|id| rank(**id));
            if let Some(other) = nearest.filter(|id| **id != target) {
                let (alias, anchor) = (line(alias), line(*other));
                let message =
                    format!("the alias *{name} on line {alias} would lead to the other &{name} on line {anchor}");
                return Err(Problem::new("lost-anchor", message, "give one of them another name first").at(place));
            }
        }
        Ok(())
    }

    /// `1.1` and `1.10` are the same key.
    fn refuse_equal_key(&self, after: &Tree) -> Result<()> {
        let nodes = self.nodes_in(after);
        let Some(key) = nodes.get(&self.key.id) else {
            return Ok(());
        };
        let twins = after.double_keys();
        let twin = twins.iter().find(|twins| twins.second == *key || twins.first == *key);
        let Some(twin) = twin else { return Ok(()) };
        let other = if twin.second == *key { twin.first } else { twin.second };
        let before = nodes.iter().find(|(_, now)| **now == other).map(|(before, _)| *before);
        let line = before.map_or(0, |before| self.places.true_line(self.places.node(before).span.start));
        let written = after.raw(after.node(other).span);
        let message = format!(
            "programs read {} as the same key as {written} on line {line}",
            shown(self.name)
        );
        Err(wrong(message, "").at(self.places.tree.place_of(self.key.id)))
    }

    /// The place of each node in the new text.
    fn nodes_in(&self, after: &Tree) -> HashMap<NodeId, NodeId> {
        let now = after.roots().flat_map(|root| after.below(root));
        self.order.iter().copied().zip(now).collect()
    }

    /// All entries around both places keep their lines and their comments, and so does the one that moves.
    fn check_lines(&self, after: &Places) -> Result<()> {
        let nodes = self.nodes_in(after.tree);
        let (from, to) = (self.around(self.entry.owner), self.around(self.map));
        let mut owners: Vec<NodeId> = from.chain(to).collect();
        owners.sort();
        owners.dedup();
        for owner in owners {
            let Some(now) = nodes.get(&owner).copied() else {
                return Err(other_lines("a map would be lost"));
            };
            if self.places.is_block_collection(owner) && after.is_block_collection(now) {
                self.check_entries(after, owner, now)?;
            }
        }
        let is_lines = self.is_block() && self.goes_into_lines();
        if let (true, Some(now)) = (is_lines, nodes.get(&self.map)) {
            self.check_own_lines(after, *now)?;
        }
        Ok(())
    }

    fn check_entries(&self, after: &Places, owner: NodeId, now: NodeId) -> Result<()> {
        let mut old = Layout::touching(self.places, owner)?;
        let mut new = Layout::touching(after, now)?;
        // the comments up to here stay above the moved entry, the ones further left are below it now
        let above = if self.places.is_flow(self.map) {
            0
        } else {
            end_of_last(self.places, &Layout::of(self.places, self.map)?, self.part)
        };
        let above = u32::try_from(above).unwrap_or_default();
        if owner == self.map
            && let [.., last, moved] = new.parts.as_mut_slice()
            && let Some(before) = old.parts.last_mut()
        {
            before.end = above;
            last.end = last.end.max(moved.start);
        }
        for (part, entry) in old.parts.iter_mut().zip(&old.entries) {
            if self.around(self.map).any(|id| id == entry.value) {
                part.end = part.end.max(above);
            }
            if part.start < above && above as usize <= entry.start {
                part.start = above;
            }
        }
        let is_own = |index: usize| owner == self.entry.owner && index == self.entry.index;
        let count = new.entries.len() - usize::from(owner == self.map).min(new.entries.len());
        let stay: Vec<usize> = (0..old.entries.len()).filter(|index| !is_own(*index)).collect();
        if stay.len() != count {
            return Err(other_lines("the number of entries changes"));
        }
        if owner == self.map {
            let headings = |layout: &Layout| layout.fixed.iter().filter(|fixed| fixed.why == Why::Heading).count();
            if headings(&Layout::of(after, now)?) > headings(&Layout::of(self.places, owner)?) {
                return Err(other_lines("a comment would be about more entries than before"));
            }
        }
        // comments that stand alone above the last entry are below the map if it goes
        let left = self.comments_left_below();
        let (above, below) = self.comments_that_stay();
        for (index, from) in stay.iter().enumerate() {
            let (Some(old_entry), Some(new_entry)) = (old.entries.get(*from), new.entries.get(index)) else {
                continue;
            };
            let has_change = [self.entry.owner, self.map]
                .iter()
                .any(|id| self.around(*id).any(|id| id == old_entry.value));
            let is_beside = |is_there: bool| owner == self.entry.owner && is_there;
            let gets_above = is_beside(*from == self.entry.index + 1) && !has_comment_above(self.places, &old, *from);
            let gets_below = is_beside(from + 1 == self.entry.index) && !has_comment_below(self.places, &old, *from);
            let (above, below) = (if gets_above { above } else { "" }, if gets_below { below } else { "" });
            let is_same = if has_change {
                let comments = |places: &Places, layout: &Layout, index: usize, left_out: Span| {
                    let part = layout.parts.get(index).copied().unwrap_or_default();
                    let comments = places.comments_between(part.start as usize, part.end as usize).iter();
                    let comments = comments.filter(|comment| !left_out.contains(comment.span));
                    comments
                        .map(|comment| places.comment_text(comment).to_string())
                        .collect::<Vec<_>>()
                };
                let of_lines = |text: &str| lines(text).map(|line| line.trim().to_string()).collect::<Vec<_>>();
                let start = |places: &Places, layout: &Layout, index: usize, entry: &Entry| {
                    let part = layout.parts.get(index).copied().unwrap_or_default();
                    // the first entry can move up to the line of the dash
                    let above = slice(places.text, part.start as usize, entry.start);
                    above.trim_end_matches(' ').to_string()
                };
                let before = comments(self.places, &old, *from, self.part);
                let now_there = comments(after, &new, index, self.new_part(after, now, owner));
                let (start_before, start_now) = (
                    start(self.places, &old, *from, old_entry),
                    start(after, &new, index, new_entry),
                );
                let stays_below = before.get(..before.len().saturating_sub(left.len())) == Some(now_there.as_slice())
                    && before.ends_with(&left);
                now_there == before && start_now == start_before
                    || stays_below && start_now == start_before
                    || now_there == [of_lines(above), before.clone()].concat()
                        && start_now == above.to_string() + &start_before
                    || now_there == [before, of_lines(below)].concat() && start_now == start_before
            } else {
                let ((old_start, old_text), (new_start, new_text)) =
                    (old.lines(self.places, *from), new.lines(after, index));
                // the blank line above the moved entry
                let is_last = owner == self.map && index + 1 == stay.len();
                let shown = |text: &str| {
                    let text = without_last_break(text);
                    let text = if is_last {
                        text.trim_end_matches(['\n', '\r'])
                    } else {
                        text
                    };
                    text.to_string()
                };
                let (before, now) = (old_start + &shown(old_text), new_start + &shown(new_text));
                let rest = now.strip_prefix(before.as_str()).unwrap_or_default();
                before == now
                    || !above.is_empty() && now.strip_prefix(above).is_some_and(|rest| rest == before)
                    || !below.is_empty()
                        && without_last_break(rest.trim_start_matches(['\n', '\r'])) == without_last_break(below)
            };
            if !is_same {
                let place = u32::try_from(old_entry.start).unwrap_or_default();
                return Err(other_lines("an entry would get other lines or comments").at(self.places.tree.place(place)));
            }
        }
        Ok(())
    }

    fn comments_left_below(&self) -> Vec<String> {
        let index = self.entry.index;
        if index + 1 < self.layout.entries.len() {
            return Vec::new();
        }
        let previous = index.checked_sub(1).and_then(|index| self.layout.parts.get(index));
        let Some(previous) = previous else { return Vec::new() };
        let left = self
            .places
            .comments_between(previous.end as usize, self.part.start as usize);
        left.iter()
            .map(|comment| self.places.comment_text(comment).to_string())
            .collect()
    }

    /// The moved entry in the new text, if its new map is in this one.
    fn new_part(&self, after: &Places, now: NodeId, owner: NodeId) -> Span {
        if !self.around(self.map).any(|id| id == owner) {
            return Span::default();
        }
        let map = self.nodes_in(after.tree).get(&self.map).copied().unwrap_or(now);
        let layout = Layout::of(after, map).ok();
        layout.map(|layout| last_part(after, &layout)).unwrap_or_default()
    }

    /// The lines of the comments that touch the entry and are not its own.
    fn comments_that_stay(&self) -> (&str, &str) {
        let (places, text) = (self.places, self.places.text);
        let own = self.layout.fixed.iter().filter(|fixed| fixed.index == self.entry.index);
        let (mut above, mut below) = ("", "");
        for fixed in own {
            let (start, end) = (fixed.comment.start as usize, fixed.comment.end as usize);
            let lines = slice(text, places.line_start(start), next_line(text, end));
            match fixed.why {
                Why::Top | Why::Heading => above = lines,
                Why::End => below = lines,
                Why::SwitchedOff => {}
            }
        }
        (above, below)
    }

    /// Every line stays the same but for the blanks in front of it.
    fn check_own_lines(&self, after: &Places, map: NodeId) -> Result<()> {
        let layout = Layout::of(after, map)?;
        let Some(last) = layout.entries.last() else {
            return Err(other_lines("the moved entry would be lost"));
        };
        let (start, _) = self.layout.lines(self.places, self.entry.index);
        let old = start + &self.with_key(self.part);
        let (start, _) = layout.lines(after, layout.entries.len() - 1);
        let new = start + after.tree.raw(last_part(after, &layout));
        let (from, to) = (self.places.column(self.entry.start), after.column(last.start));
        let is_same = |(old, new): (&str, &str)| {
            let [old, new] = [old, new].map(|line| line.trim_end_matches(['\n', '\r']));
            let (before, now) = (count_spaces(old, 0), count_spaces(new, 0));
            let is_right = now + from == before + to || before + to < from || old.trim_start_matches(' ').is_empty();
            is_right && old.trim_start_matches(' ') == new.trim_start_matches(' ')
        };
        if lines(&old).count() != lines(&new).count() || !lines(&old).zip(lines(&new)).all(is_same) {
            return Err(other_lines("the moved entry would get other lines or comments"));
        }
        Ok(())
    }

    /// Why no way of writing keeps everything.
    fn explained(&self, problem: Problem) -> Problem {
        let places = self.places;
        let there = places.node(self.map).last.unwrap_or(self.map);
        let is_open = |value: NodeId| {
            let is_last = places.end(value) >= places.text.len() && !places.text.ends_with(['\n', '\r']);
            is_last && places.is_block_text(places.last_leaf(value))
        };
        if is_open(self.entry.value) || is_open(there) {
            let message = "the file has no line break at its end, and a text behind | or > would change";
            return wrong(message, "add a line break at the end of the file first");
        }
        if !self.goes_into_lines() && problem.code != "other-lines" {
            let message = "in the brackets there, it would mean something else";
            return wrong(message, "write the map without brackets first");
        }
        let previous = self
            .entry
            .index
            .checked_sub(1)
            .and_then(|index| self.layout.entries.get(index));
        if previous.is_some_and(|previous| places.keeps_empty_lines(previous.value)) && problem.code == "other-data" {
            return wrong(
                "the entry above it ends with a text behind |+ or >+, where a blank line would count",
                "",
            );
        }
        if self.is_block() && self.has_other_comment_above() {
            let message = "the comment above it has another indentation, so it can belong to something else";
            return wrong(message, "give it the indentation of the entry first");
        }
        if places.keeps_empty_lines(self.entry.value) {
            return wrong("the blank lines below it belong to its text behind |+ or >+", "");
        }
        if places.keeps_empty_lines(there) {
            return wrong(
                "above the new place, a text behind |+ or >+ ends, where a blank line would count",
                "",
            );
        }
        let next = self
            .layout
            .entries
            .get(1)
            .filter(|_| self.layout.behind_dash.is_some() && self.entry.index == 0);
        if next.is_some_and(|next| !places.comments_between(self.part.end as usize, next.start).is_empty()) {
            let message = "the comment above the next entry would have to go to the line of the dash";
            return wrong(message, "move the comment to another place first");
        }
        let (above, _) = self.comments_that_stay();
        if !above.is_empty() && has_comment_above(places, &self.layout, self.entry.index + 1) {
            let message = "the comment above it stays and would touch the one of the next entry";
            return wrong(message, "add a blank line below the first comment");
        }
        if problem.code == "other-lines" {
            let hint = "put a blank line above and below the comment first";
            return Problem {
                hint: hint.into(),
                ..problem
            };
        }
        let hint = if problem.hint == mistake() {
            String::new()
        } else {
            problem.hint.clone()
        };
        Problem { hint, ..problem }
    }

    /// True for a comment that touches the entry and can count for the lines above it.
    fn has_other_comment_above(&self) -> bool {
        let places = self.places;
        let above = places.comments_between(0, self.entry.start).last();
        let above = above.filter(|_| self.layout.behind_dash.is_none() || self.entry.index > 0);
        above.is_some_and(|comment| {
            let start = comment.span.start as usize;
            let is_deeper = places.column(start) > places.column(self.entry.start);
            comment.has_own_line
                && next_line(places.text, comment.span.end as usize) == places.line_start(self.entry.start)
                && (is_deeper || !self.part.contains(comment.span) && self.comments_that_stay().0.is_empty())
        })
    }

    fn notes_about_comments(&self) -> Vec<Note> {
        let (places, tree) = (self.places, self.places.tree);
        let index = self.entry.index;
        let own_name = name_of(places, &self.layout, index).unwrap_or_default();
        let mut notes = notes_about_fixed(places, &self.layout, index);
        let place = |comment: &Comment| tree.place(comment.span.start);
        let shown = |comment: &Comment| shown_comment(places.comment_text(comment));
        // a line that is switched off and stands below the new entry now
        if let Ok(there) = Layout::of(places, self.map)
            && let Some(last) = there.entries.last().filter(|_| !places.is_flow(self.map))
        {
            let (end, column) = (end_of_last(places, &there, self.part), places.column(last.start));
            let mut below = places.comments_between(end, next_content(places, end)).iter();
            let is_off = |comment: &&Comment| {
                let is_free = comment.has_own_line && !self.part.contains(comment.span);
                is_free && switched_off_at(places, comment).is_some_and(|at| at > column)
            };
            let block = below.clone().find(|comment| comment.has_own_line);
            let is_outside = block
                .and_then(|first| code_column(places, first))
                .is_some_and(|at| at <= column);
            if let Some(comment) = below.find(is_off).filter(|_| !is_outside) {
                let message = format!("{} is below {} now", shown(comment), excerpt(self.name));
                notes.push(Note::new(message).at(place(comment)));
            }
        }
        if !self.is_block() {
            return notes;
        }
        // the switched-off lines have a note already
        let off = self.layout.fixed.iter();
        let off = off.filter(|fixed| fixed.index == index && fixed.why == Why::SwitchedOff);
        let off = off.map(|fixed| fixed.comment.start).min();
        let own = self.own_comments();
        let is_other =
            |comment: &&Comment| off.is_none_or(|off| comment.span.start < off) || !goes_on(places, comment, 0);
        let own_below = own.iter().filter(is_other).copied().collect::<Vec<_>>();
        if index + 1 < self.layout.entries.len() {
            notes.extend(note_below_with(places, &self.entry, &own_below, self.path));
        }
        let previous = index.checked_sub(1).and_then(|index| self.layout.parts.get(index));
        let touches = previous.is_some_and(|previous| previous.end == self.part.start);
        let column = places.column(self.entry.start);
        let mut above = own
            .iter()
            .take_while(|comment| (comment.span.start as usize) < self.entry.start);
        let is_code = |comment: &&Comment| code_column(places, comment).is_some_and(|at| touches || at > column);
        if let Some(first) = above.find(is_code).filter(|_| previous.is_some()) {
            let message = format!("{} is directly above {own_name} and goes with it", shown(first));
            notes.push(Note::new(message).at(place(first)));
        }
        // a line that is switched off further below
        let end = self.part.end as usize;
        let known = self.layout.fixed.iter().map(|fixed| fixed.comment);
        let known: Vec<Span> = known.collect();
        let left = places
            .comments_between(end, next_content(places, end))
            .iter()
            .find(|comment| {
                let is_known = known.iter().any(|known| known.contains(comment.span));
                let column = places.column(self.entry.start);
                comment.has_own_line && !is_known && switched_off_at(places, comment).is_some_and(|at| at > column)
            });
        if let Some(comment) = left {
            let message = format!("{} stays, it was below {own_name}", shown(comment));
            notes.push(Note::new(message).at(place(comment)));
        }
        notes
    }

    /// An alias or a map with `<<` can take in one of the two maps, or something that takes it in.
    fn notes_at_other_places(&self, after: &Tree) -> Vec<Note> {
        let tree = self.places.tree;
        let from: HashSet<NodeId> = self.around(self.entry.owner).collect();
        let to: HashSet<NodeId> = self.around(self.map).collect();
        let mut changed: HashSet<NodeId> = from.union(&to).copied().collect();
        let nodes = self.nodes_in(after);
        let all = || tree.roots().flat_map(|root| tree.below(root));
        let mut aliases: Vec<NodeId> = all().filter(|id| tree.node(*id).kind == Kind::Alias).collect();
        aliases.retain(|alias| !self.is_merged(*alias));
        let merge_key = |map: NodeId| {
            let is_map = tree.node(map).kind == Kind::Map;
            let mut entries = tree.entries(map).filter(|_| is_map);
            Some((map, entries.find(|(key, _)| tree.is_merge_key(*key))?.0))
        };
        let mut known: HashSet<(NodeId, Step)> = HashSet::new();
        let merging: Vec<(NodeId, NodeId)> = all().filter_map(merge_key).collect();
        let (mut notes, mut named, mut named_aliases, mut more) = (Vec::new(), 0, 0, 0);
        loop {
            let count = notes.len() + more;
            aliases.retain(|alias| {
                let target = tree.anchors().target(*alias).filter(|target| changed.contains(target));
                let Some(target) = target else { return true };
                let what = match (from.contains(&target), to.contains(&target)) {
                    (true, false) => format!("loses {} too", self.places.true_path.of(self.path)),
                    (false, true) => format!("gets {} too", self.places.true_path.of(self.to)),
                    _ => "changes too".to_string(),
                };
                if named_aliases < MOST_NAMED {
                    let message = format!("the alias *{} {what}", shown_name(tree.alias(*alias)));
                    notes.push(Note::new(message).at(tree.place_of(*alias)));
                    named_aliases += 1;
                } else {
                    more += 1;
                }
                changed.extend(self.around(*alias));
                false
            });
            let inner: Vec<(NodeId, Step)> = changed.iter().filter_map(|id| self.taken_in(*id)).collect();
            for (map, merge) in &merging {
                let mut found = self.changes_by_merge_key(*map, after, &nodes, &inner);
                found.retain(|(step, _)| known.insert((*map, step.clone())));
                let place = tree.place_of(*merge);
                if named < MOST_NAMED {
                    // a path is only made for the ones that are shown
                    let path = self.places.true_path.of(&path_of(tree, *map));
                    let note = |(step, what): &(Step, &str)| Note::new(format!("{} {what}", path.join(step.clone())));
                    notes.extend(found.iter().map(|change| note(change).at(place)));
                    named += usize::from(!found.is_empty());
                } else {
                    more += usize::from(!found.is_empty());
                }
                if !found.is_empty() {
                    changed.extend(self.around(*map));
                }
            }
            if notes.len() + more == count {
                break;
            }
        }
        notes.sort_by_key(|note| note.place.map(|place| place.offset));
        if more > 0 {
            notes.push(Note::new(format!("{} with << or an alias too", changes(more))));
        }
        notes
    }

    /// True for an alias behind `<<`, also in a list.
    fn is_merged(&self, alias: NodeId) -> bool {
        let mut around = self.around(alias).filter_map(|id| self.places.entry_of(id)).take(2);
        around.any(|entry| entry.key.is_some_and(|key| self.places.tree.is_merge_key(key)))
    }

    /// What a map with `<<` loses or gets. `inner` has the values with another content and their keys.
    fn changes_by_merge_key(
        &self,
        map: NodeId,
        after: &Tree,
        nodes: &HashMap<NodeId, NodeId>,
        inner: &[(NodeId, Step)],
    ) -> Vec<(Step, &'static str)> {
        let tree = self.places.tree;
        let Some(now) = nodes.get(&map).copied() else {
            return Vec::new();
        };
        let old_name = tree.value(self.key.id);
        let mut names = vec![&*old_name, self.name];
        names.dedup();
        let mut found = Vec::new();
        for name in names {
            let step = Step::Key(name.to_string());
            let before = tree.child(map, &step).ok().map(|found| found.value);
            let is_known = before.is_some();
            let before = before.and_then(|value| nodes.get(&value).copied());
            let value = after.child(now, &step).ok().map(|found| found.value);
            let is_expected = map == self.map && name == self.name;
            if before == value && is_known == value.is_some() || is_expected {
                continue;
            }
            let is_own = map == self.entry.owner && name == old_name;
            let what = match (is_known, value.is_some()) {
                (true, true) if is_own => "is now the one from <<",
                (true, true) => "is now another one from <<",
                (true, false) if is_own => continue,
                (true, false) => "is gone, because it came from <<",
                (false, _) => "is new, because it comes from <<",
            };
            found.push((step, what));
        }
        for (value, step) in inner {
            if tree.parent(*value) != Some(map) && tree.child(map, step).is_ok_and(|found| found.value == *value) {
                found.push((step.clone(), "changes too, because it comes from <<"));
            }
        }
        found.sort_by_key(|(step, _)| step.as_key().map(str::to_string));
        found
    }

    /// The key of a value in a map with an anchor, which can be a part of other maps.
    fn taken_in(&self, value: NodeId) -> Option<(NodeId, Step)> {
        let tree = self.places.tree;
        let entry = self.places.entry_of(value).filter(|entry| entry.value == value)?;
        if tree.anchor(entry.owner).is_none() && !self.is_merged(entry.owner) {
            return None;
        }
        Some((value, Step::Key(tree.value(entry.key?).into_owned())))
    }
}

fn changes(count: usize) -> String {
    if count == 1 {
        "1 more place changes".to_string()
    } else {
        format!("{count} more places change")
    }
}

fn other_lines(message: &str) -> Problem {
    Problem::new("other-lines", message, "")
}

/// The last entry with all comments that touch it.
fn last_part(places: &Places, layout: &Layout) -> Span {
    let start = layout.parts.last().map_or(0, |part| part.start as usize);
    Span::new(start, end_of_last(places, layout, Span::default()).max(start))
}

/// The end of the last entry with the comments that touch it and are not further left, and with all lines below it that
/// are switched off in it. None that `moved` has.
fn end_of_last(places: &Places, layout: &Layout, moved: Span) -> usize {
    let (Some(entry), Some(part)) = (layout.entries.last(), layout.parts.last()) else {
        return 0;
    };
    let (column, mut end) = (places.column(entry.start), part.end as usize);
    let next = next_content(places, end);
    let own_line = |comment: &&Comment| comment.has_own_line && !moved.contains(comment.span);
    let line = |comment: &Comment| places.line_start(comment.span.start as usize);
    let below = |comment: &Comment| next_line(places.text, comment.span.end as usize);
    let comments = places.comments_between(end, next);
    let count = comments.iter().take_while(own_line).count();
    let mut was_off = false;
    let is_inside = |comment: &&Comment| {
        let touches = line(comment) == end;
        let is_off = switched_off_at(places, comment).is_some_and(|at| at >= column);
        was_off = touches && is_off || was_off && goes_on(places, comment, column);
        let is_inside = was_off || touches && places.column(comment.span.start as usize) >= column;
        end = if is_inside { below(comment) } else { end };
        is_inside
    };
    let touching = comments.iter().take(count).take_while(is_inside).count();
    let rest = comments.get(touching..count).unwrap_or_default();
    let blocks = rest.chunk_by(|one, two| below(one) == line(two));
    // the first line that is switched off decides, because the others are inside of it
    let is_off = |block: &&[Comment]| {
        let first = block.iter().find_map(|comment| code_column(places, comment));
        // an explanation directly above the next entry is about that one, also if it has an example
        let is_next = next < places.text.len() && block.last().map(below) == Some(places.line_start(next));
        let is_code = block.first().is_some_and(|first| code_column(places, first).is_some());
        first.is_some_and(|at| at > column) && (is_code || !is_next)
    };
    let last = blocks.filter(is_off).last().and_then(|block| block.last());
    last.map_or(end, below)
}

fn has_comment_above(places: &Places, layout: &Layout, index: usize) -> bool {
    let (Some(part), Some(entry)) = (layout.parts.get(index), layout.entries.get(index)) else {
        return false;
    };
    !places.comments_between(part.start as usize, entry.start).is_empty()
}

fn has_comment_below(places: &Places, layout: &Layout, index: usize) -> bool {
    let (Some(part), Some(entry)) = (layout.parts.get(index), layout.entries.get(index)) else {
        return false;
    };
    let below = places.comments_between(places.end(entry.value), part.end as usize);
    below.iter().any(|comment| comment.has_own_line)
}

/// The nodes of all documents in the order that they have after the move.
fn new_order(tree: &Tree, entry: &Entry, key: NodeId, map: NodeId) -> Vec<NodeId> {
    let mut order = Vec::new();
    for root in tree.roots() {
        let mut walk = tree.walk(root);
        while let Some(visit) = walk.next() {
            match visit {
                Visit::Enter(id) if id == key || id == entry.value => walk.leave_out(id),
                Visit::Enter(id) => order.push(id),
                Visit::Leave(id) if id == map => {
                    order.extend(tree.below(key).chain(tree.below(entry.value)));
                }
                Visit::Leave(_) => {}
            }
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    /// The new text with its notes, or the problem.
    fn moved(text: &str, path: &str, to: &str) -> std::result::Result<String, String> {
        let tree = parse(text);
        let mut editor = Editor::new(&tree).map_err(|problem| problem.to_string())?;
        let (path, to) = (path.parse().unwrap(), to.parse().unwrap());
        if let Err(problem) = editor.move_entry(0, &path, &to) {
            assert_eq!(editor.text(), text, "a refused step changes nothing");
            assert_ne!(problem.hint, mistake());
            return Err(problem.to_string());
        }
        let changed = editor.finish().map_err(|problem| problem.to_string())?;
        let line = |note: &Note| note.place.map_or(0, |place| place.line);
        let notes = changed.notes.iter();
        let notes = notes.map(|note| format!("# line {}: {}\n", line(note), note.message));
        Ok(changed.text + &notes.collect::<String>())
    }

    #[test]
    fn an_entry_goes_with_its_lines_and_its_comments() {
        for (text, path, to, expected) in [
            (
                "s:\n  web:\n    image: a # new\n    # secrets\n    env: # x\n      A: 1\n  db:\n    image: b\nv: 1\n",
                "s.web.env",
                "s.db.env",
                "s:\n  web:\n    image: a # new\n  db:\n    image: b\n    # secrets\n    env: # x\n      A: 1\nv: 1\n",
            ),
            // another indentation, also in a text
            (
                "a:\n  c: |2\n       x\n     y\n  d: 1\nb:\n    e: 1\n",
                "a.c",
                "b.c",
                "a:\n  d: 1\nb:\n    e: 1\n    c: |2\n         x\n       y\n",
            ),
            (
                "a:\n    b:\n        c: \"x\n          y\"\n        d: 1\ne: 1\n",
                "a.b.c",
                "c",
                "a:\n    b:\n        d: 1\ne: 1\nc: \"x\n  y\"\n",
            ),
            // to an outer map, to an inner one, and from behind a dash
            ("a:\n  b:\n    c: 1\n", "a.b.c", "a.c", "a:\n  b: {}\n  c: 1\n"),
            (
                "a:\n  b:\n    c: 1\n  d: 2\n",
                "a.d",
                "a.b.d",
                "a:\n  b:\n    c: 1\n    d: 2\n",
            ),
            (
                "a:\n  - b: 1\n    c: 2\n  - d: 3\n",
                "a[0].b",
                "a[1].b",
                "a:\n  - c: 2\n  - d: 3\n    b: 1\n",
            ),
            (
                "- a: 1\n  b:\n    c: 1\n",
                "[0].a",
                "[0].b.a",
                "- b:\n    c: 1\n    a: 1\n",
            ),
            // an empty map
            (
                "a:\n  b: 1\nc: {} # x\nd: 1\n",
                "a.b",
                "c.b",
                "a: {}\nc: # x\n  b: 1\nd: 1\n",
            ),
            ("a: {b: 1}\nc:\n  - {}\n", "a.b", "c[0].b", "a: {}\nc:\n  - b: 1\n"),
            ("a: {b: 1}\nc: {d: {}}\n", "a.b", "c.d.b", "a: {}\nc: {d: {b: 1}}\n"),
            // brackets, and {a:} would be unreadable for many programs
            (
                "a: {b: 1, \"c\":[1, 2]}\nd: {e: 2}\n",
                "a.c",
                "d.c",
                "a: {b: 1}\nd: {e: 2, \"c\":[1, 2]}\n",
            ),
            (
                "a: {b: 1, \"c\":[1, 2]}\nd:\n  e: 2\n",
                "a.c",
                "d.c",
                "a: {b: 1}\nd:\n  e: 2\n  \"c\": [1, 2]\n",
            ),
            (
                "a:\n  b:\n  c: 1\nd: {e: 2}\n",
                "a.b",
                "d.b",
                "a:\n  c: 1\nd: {e: 2, b: }\n",
            ),
            (
                "{\n  \"a\": {\n    \"x\": {\n      \"k\": 1\n    },\n    \"y\": 2\n  }\n}\n",
                "a.x",
                "x",
                "{\n  \"a\": {\n    \"y\": 2\n  },\n  \"x\": {\n    \"k\": 1\n  }\n}\n",
            ),
            // blank lines, line breaks and the end of the file
            (
                "a: 1\n\nb: 2\n\nc:\n  d: 1\n\n  e: 1\n",
                "b",
                "c.b",
                "a: 1\n\nc:\n  d: 1\n\n  e: 1\n\n  b: 2\n",
            ),
            (
                "a:\r\n  b: 1\r\n  c: 2\r\nd:\r\n  e: 1\r\n",
                "a.b",
                "d.b",
                "a:\r\n  c: 2\r\nd:\r\n  e: 1\r\n  b: 1\r\n",
            ),
            (
                "a:\n  b: 1\n  c: 2\nd:\n  e: 1",
                "a.b",
                "d.b",
                "a:\n  c: 2\nd:\n  e: 1\n  b: 1",
            ),
            ("a:\n  b:\n    c: 1", "a.b.c", "a.c", "a:\n  b: {}\n  c: 1"),
            (
                "a:\n  b: |+\n    x\n\nc:\n  d: 1\n",
                "a.b",
                "c.b",
                "a: {}\nc:\n  d: 1\n  b: |+\n    x\n\n",
            ),
            // another name, which stays a text
            (
                "a:\n  b: 1\nc:\n  d: 1\n",
                "a.b",
                "c.no",
                "a: {}\nc:\n  d: 1\n  \"no\": 1\n",
            ),
            (
                "a:\n  'b': 1\nc:\n  d: 1\n",
                "a.b",
                "c.e",
                "a: {}\nc:\n  d: 1\n  'e': 1\n",
            ),
            // the same map
            ("a:\n  b: 1\n  c: 2\n", "a.b", "a.d", "a:\n  d: 1\n  c: 2\n"),
            ("a:\n  b: 1\n  c: 2\n", "a.b", "a.b", "a:\n  b: 1\n  c: 2\n"),
        ] {
            assert_eq!(moved(text, path, to).as_deref(), Ok(expected), "{text}");
        }
    }

    #[test]
    fn comments_stay_at_their_entries() {
        for (text, path, to, expected) in [
            // a line that is switched off at the end of the other map
            (
                "a:\n  b: 1\nc:\n  d: 1\n  # e: 1\n#    f: 1\n# g\ng: 1\n",
                "a.b",
                "c.b",
                "a: {}\nc:\n  d: 1\n  # e: 1\n#    f: 1\n\n  b: 1\n# g\ng: 1\n",
            ),
            // the next item of a list is no line of this one
            (
                "a:\n  b: 1\nc:\n  - d: 1\n  # - d: 2\n  - d: 3\n",
                "a.b",
                "c[0].b",
                "a: {}\nc:\n  - d: 1\n    b: 1\n  # - d: 2\n  - d: 3\n",
            ),
            // one in the entry, and one below its map
            (
                "a:\n  b:\n    c: 1\n#    d: 1\n  e: 1\n  # f: 1\ng:\n  h: 1\n",
                "a.b",
                "g.b",
                "a:\n  e: 1\n  # f: 1\ng:\n  h: 1\n  b:\n    c: 1\n#    d: 1\n\
                 # line 4: \"#    d: ...\" counts as switched off and goes with \"b\"\n",
            ),
            (
                "a:\n  b: 1\n  c: 1\n  # d: 1\ne:\n  f: 1\n",
                "a.c",
                "e.c",
                "a:\n  b: 1\n  # d: 1\ne:\n  f: 1\n  c: 1\n\
                 # line 4: \"# d: ...\" stays at the end, it was below \"c\" and is now below \"b\"\n",
            ),
            // several lines that are switched off, on both sides
            (
                "a:\n  b:\n    c: 1\n#    d: >\n#      run now\n#    e: 1\n  f: 1\ng: {}\n",
                "a.b",
                "g.b",
                "a:\n  f: 1\ng:\n  b:\n    c: 1\n#    d: >\n#      run now\n#    e: 1\n\
                 # line 4: \"#    d: ...\" counts as switched off and goes with \"b\"\n",
            ),
            (
                "a:\n  b: 1\nc:\n  d:\n    e: 1\n#    f: >\n#      run now\n",
                "a.b",
                "c.b",
                "a: {}\nc:\n  d:\n    e: 1\n#    f: >\n#      run now\n\n  b: 1\n",
            ),
            // one below a blank line would be a line of the new entry
            (
                "a:\n  b: 1\nc:\n  d:\n    e: 1\n\n#    f: 1\ng: 1\n",
                "a.b",
                "c.b",
                "a: {}\nc:\n  d:\n    e: 1\n\n#    f: 1\n\n  b: 1\ng: 1\n",
            ),
            (
                "a:\n  b: 1\n  c:\n    d: 1\n\n#    e: 1\n\nf:\n  g: 1\n",
                "a.c",
                "f.c",
                "a:\n  b: 1\n\n#    e: 1\n\nf:\n  g: 1\n  c:\n    d: 1\n\
                 # line 6: \"#    e: ...\" stays, it was below \"c\"\n",
            ),
            (
                "a:\n  b: 1\n  # c: 1\n  d: 1\ne:\n  f: 1\n",
                "a.d",
                "e.d",
                "a:\n  b: 1\ne:\n  f: 1\n  # c: 1\n  d: 1\n\
                 # line 3: \"# c: ...\" is directly above \"d\" and goes with it\n",
            ),
            // a `#` alone and a blank line do not end them
            (
                "a:\n  b:\n    c: 1\n#    d: |\n#      e\n#\n#      f\n\n#    g: 1\n  h: 1\ni: {}\n",
                "a.b",
                "i.b",
                "a:\n  h: 1\ni:\n  b:\n    c: 1\n#    d: |\n#      e\n#\n#      f\n\n#    g: 1\n\
                 # line 4: \"#    d: ...\" counts as switched off and goes with \"b\"\n",
            ),
            // the first switched-off line says if a block is about the last entry or about the map around it
            (
                "a:\n  b: 1\nc:\n  d:\n    e: 1\n\n# f:\n#   g:\n#     h: 1\n\ni: 1\n",
                "a.b",
                "c.b",
                "a: {}\nc:\n  d:\n    e: 1\n  b: 1\n\n# f:\n#   g:\n#     h: 1\n\ni: 1\n",
            ),
            (
                "a:\n  b: 1\nc:\n  - d: 1\n\n  # - e: 1\n  #   f: 1\n\n  - g: 1\n",
                "a.b",
                "c[0].b",
                "a: {}\nc:\n  - d: 1\n    b: 1\n\n  # - e: 1\n  #   f: 1\n\n  - g: 1\n",
            ),
            (
                "a:\n  b: 1\nc:\n  d:\n    e: 1\n# needed\n#    f: 1\n\ng: 1\n",
                "a.b",
                "c.b",
                "a: {}\nc:\n  d:\n    e: 1\n# needed\n#    f: 1\n\n  b: 1\n\ng: 1\n",
            ),
            // an explanation of the next entry with an example
            (
                "a:\n  b: 1\nc:\n  d: 1\n\n# such as\n#   - e: 1\ng: []\n",
                "a.b",
                "c.b",
                "a: {}\nc:\n  d: 1\n  b: 1\n\n# such as\n#   - e: 1\ng: []\n\
                 # line 7: \"#   - e: ...\" is below \"b\" now\n",
            ),
            // the last entry goes, and a block above it stays
            (
                "a:\n  b: 1\n\n#  c:\n#    d: 1\n\n  e: 1\nf:\n  g: 1\n",
                "a.e",
                "f.e",
                "a:\n  b: 1\n\n#  c:\n#    d: 1\n\nf:\n  g: 1\n  e: 1\n",
            ),
            (
                "a:\n  b: 1\n#  c:\n#    d: 1\n  e: 1\nf: {}\n",
                "a.e",
                "f.e",
                "a:\n  b: 1\nf:\n#  c:\n#    d: 1\n  e: 1\n\
                 # line 3: \"#  c:\" is directly above \"e\" and goes with it\n",
            ),
            // a heading, and the comment at the top
            (
                "x: 1\n\n# Tools\na: 1\nb: 1\n\nc:\n  d: 1\n",
                "a",
                "c.a",
                "x: 1\n\n# Tools\nb: 1\n\nc:\n  d: 1\n  a: 1\n\
                 # line 3: \"# Tools\" stays as a heading, it was above \"a\" and is now above \"b\"\n",
            ),
            (
                "# all\na: 1\nc:\n  d: 1\n",
                "a",
                "c.a",
                "# all\nc:\n  d: 1\n  a: 1\n\
                 # line 1: the comment at the top stays, because it can be about the whole file\n",
            ),
            // a comment above the last entry does not become a heading
            (
                "a:\n  b: 1\nc:\n  d: 1\n\n  # e\n  e: 1\n",
                "a.b",
                "c.b",
                "a: {}\nc:\n  d: 1\n\n  # e\n  e: 1\n\n  b: 1\n",
            ),
            (
                "a:\n  b: 1\n  # b\n\n  c: 1\nd:\n  e: 1\n",
                "a.b",
                "d.b",
                "a:\n  c: 1\nd:\n  e: 1\n  b: 1\n  # b\n# line 3: the comment below a.b goes with it: # b\n",
            ),
            // the lines behind a text with |+ stay apart
            (
                "a: 1\nb:\n  c: |+\n    x\n\n# d\nd: 1\n",
                "a",
                "b.a",
                "b:\n  c: |+\n    x\n\n  a: 1\n\n# d\nd: 1\n",
            ),
        ] {
            assert_eq!(moved(text, path, to).as_deref(), Ok(expected), "{text}");
        }
    }

    #[test]
    fn a_whole_condition_between_the_places_is_no_obstacle() {
        let text = "a:\n  b: 1\n  c: 1\nd:\n  {{- with .x }}\n  e: {{ . }}\n  {{- else }}\n  e: 1\n  {{- end }}\nf:\n  g:                     1\n";
        let expected = text.replace("  b: 1\n", "").replace("  g: 1\n", "  g: 1\n  b: 1\n");
        assert!(moved(text, "a.b", "f.b").unwrap().starts_with(&expected));
        let jinja =
            "a:\n  b: \"{% if x %}1{% else %}2{% endif %}\"\n  c: 1\nd: \"{% if y %}1{% endif %}\"\nf:\n  g: 1\n";
        assert!(
            moved(jinja, "a.b", "f.b")
                .unwrap()
                .ends_with("  g: 1\n  b: \"{% if x %}1{% else %}2{% endif %}\"\n")
        );
    }

    #[test]
    fn a_note_names_what_aliases_and_merge_keys_change() {
        let text = "b: &b\n  e: 1\n  i: 2\nw:\n  <<: *b\n  i: 3\nd:\n  y: *b\nz: {k: 1}\n";
        for (path, to, notes) in [
            (
                "b.e",
                "z.e",
                "# line 5: w.e is gone, because it came from <<\n# line 8: the alias *b loses b.e too\n",
            ),
            (
                "z.k",
                "b.k",
                "# line 5: w.k is new, because it comes from <<\n# line 8: the alias *b gets b.k too\n",
            ),
            ("w.i", "z.i", "# line 5: w.i is now the one from <<\n"),
            // w has a value of its own
            ("b.i", "z.i", "# line 8: the alias *b loses b.i too\n"),
            ("d.y", "z.y", ""),
        ] {
            let result = moved(text, path, to).unwrap();
            let found = result.split_inclusive('\n').filter(|line| line.starts_with('#'));
            assert_eq!(found.collect::<String>(), notes, "{path} to {to}");
        }
        let two = "a: &a {k: 1}\nb: &b {k: 2}\nc: {<<: [*a, *b]}\nd: {}\n";
        assert!(
            moved(two, "a.k", "d.k")
                .unwrap()
                .ends_with("# line 3: c.k is now another one from <<\n")
        );
        let deep = "a: &a\n  b: {c: 1}\n  d: 1\ne:\n  <<: *a\n  d: 2\nf: &f {<<: *a}\ng: *f\n";
        assert!(moved(deep, "a.d", "a.b.d").unwrap().ends_with(
            "# line 5: e.b changes too, because it comes from <<\n\
             # line 7: f.b changes too, because it comes from <<\n\
             # line 7: f.d is gone, because it came from <<\n\
             # line 8: the alias *f changes too\n"
        ));
        let twice = "x: &x\n  e: {a: 1}\ny: &y\n  <<: *x\n  i:\n    <<: *x\ns:\n  <<: *y\nt:\n  c: 1\n";
        let result = moved(twice, "t.c", "x.e.c").unwrap();
        assert!(result.contains("line 8: s.e changes too") && result.contains("line 8: s.i changes too"));
        let inline = "s:\n  <<:\n    a: 1\n    b: 2\nt:\n  c: 1\n";
        let result = moved(inline, "s.\"<<\".a", "t.a").unwrap();
        assert!(
            result.ends_with("# line 2: s.a is gone, because it came from <<\n"),
            "{result}"
        );
        let many = "a: &a {b: 1}\nc: {}\n".to_string()
            + &(0..23)
                .map(|number| format!("s{number}: {{<<: *a}}\n"))
                .collect::<String>();
        let result = moved(&many, "a.b", "c.b").unwrap();
        assert!(result.contains("s4.b is gone") && !result.contains("s5.b is gone"));
        assert!(result.ends_with("18 more places change with << or an alias too\n"));
        let inner = "a: &a\n  b: {c: 1}\n  d: {e: 1}\nf: *a\n";
        assert!(
            moved(inner, "a.b.c", "a.d.c")
                .unwrap()
                .ends_with("# line 4: the alias *a changes too\n")
        );
    }

    #[test]
    fn it_stops_if_something_would_be_lost() {
        for (text, path, to, expected) in [
            (
                "a:\n  b: 1\nc:\n  b: 2\n",
                "a.b",
                "c.b",
                "a.b cannot be moved to c.b: c.b is there already, on line 4",
            ),
            (
                "x: &x {b: 1}\na: {b: 1}\nc: {<<: *x}\n",
                "a.b",
                "c.b",
                "c.b is there already, on line 1 and comes from <<",
            ),
            (
                "a:\n  b: 1\n",
                "a.b",
                "c.b",
                "there is no map at c, so it has to be written first",
            ),
            ("a:\n  b: 1\nc:\n", "a.b", "c.b", "c has no value yet, so it is no map"),
            ("a:\n  b: 1\nc: 1\n", "a.b", "c.b", "c is a single value and no map"),
            (
                "a:\n  b: 1\nc: [1]\n",
                "a.b",
                "c[0]",
                "c is a list, and an entry can only go into a map",
            ),
            ("a:\n  b: {c: 1}\n", "a.b", "a.b.d", "this place is inside of it"),
            (
                "a: [1]\nb: {c: 1}\n",
                "a[0]",
                "b.d",
                "a[0] is an item of a list, and only a key of a map can be moved",
            ),
            (
                "a: &a {b: 1}\nc: {<<: *a}\n",
                "c.<<",
                "a.d",
                "<< takes in other maps and is no name",
            ),
            (
                "a: {1.1: x}\nb: {1.10: y}\n",
                "a.\"1.1\"",
                "b.\"1.1\"",
                "programs read \"1.1\" as the same key as 1.10 on line 2",
            ),
            // anchors
            (
                "a:\n  b: &x 1\nc: *x\nd:\n  e: 1\n",
                "a.b",
                "d.b",
                "line 3 uses the anchor &x of line 2, which would come after it",
            ),
            (
                "d:\n  e: 1\nf: 1\na: &x 1\nc: *x\n",
                "c",
                "d.c",
                "line 5 uses the anchor &x of line 4, which would come after it",
            ),
            (
                "a: &x 1\nb:\n  c: *x\nd: &x 2\ne:\n  f: 1\n",
                "b.c",
                "e.c",
                "the alias *x on line 3 would lead to the other &x on line 4",
            ),
            (
                "a: &x\n  b: 1\nc:\n  d: *x\n",
                "c.d",
                "a.d",
                "the alias *x on line 4 would be inside of its own anchor",
            ),
            // brackets
            (
                "a:\n  b:\n    c: 1\nd: {e: 1}\n",
                "a.b",
                "d.b",
                "in brackets, and this entry has several lines",
            ),
            (
                "a:\n  b: 1 # x\nd: {e: 1}\n",
                "a.b",
                "d.b",
                "in brackets, where the comment on line 2 has no place",
            ),
            (
                "a:\n  b: x, y\nd: {e: 1}\n",
                "a.b",
                "d.b",
                "in the brackets there, it would mean something else",
            ),
            (
                "a: {b: 1, # x\n  c: 1}\nd: {}\n",
                "a.b",
                "d.b",
                "which entry a comment in brackets belongs to",
            ),
            // comments and blank lines
            (
                "a:\n  b:\n    c:\n      d: 1\n#      e: 1\n",
                "a.b.c",
                "c",
                "line 5 is switched off and cannot move to the left with the other lines",
            ),
            (
                "# top\na: 1\n# b\nb: 1\nc:\n  d: 1\n",
                "a",
                "c.a",
                "the comment above it stays and would touch the one of the next entry",
            ),
            (
                "a:\n  - b: 1\n    # c\n    c: 1\nd:\n  e: 1\n",
                "a[0].b",
                "d.b",
                "the comment above the next entry would have to go to the line of the dash",
            ),
            (
                "a:\n  b: |+\n    x\n\nc:\n  d: 1\n\ne: 1\n",
                "a.b",
                "c.b",
                "the blank lines below it belong to its text behind |+ or >+",
            ),
            (
                "a:\n  b: 1\nc:\n  d: |\n    x",
                "a.b",
                "c.b",
                "the file has no line break at its end, and a text behind | or > would change",
            ),
            // templates
            (
                "a:\n  {{- if .x }}\n  b: {c: 1}\n  {{- end }}\n  d: 1\ne:\n  f: 1\n",
                "a.d",
                "e.d",
                "in a template, lines with {{ }} can depend on their place",
            ),
            (
                "a:\n  {{- if .x }}\n  b:\n    c: 1\n    d: 1\n  g: 1\n  {{- end }}\ne:\n  f: 1\n",
                "a.b.c",
                "e.c",
                "the template action on line 7 is between the two places",
            ),
            (
                "a:\n  b: 1\nc: {}\n  # {{ if .x }}\nd: 1\n# {{ end }}\n",
                "a.b",
                "c.b",
                "line 4 is between the two places, and a condition or a loop would not count as before",
            ),
            (
                "a:\n  b: 1\nc:\n  - &x {}\n",
                "a.b",
                "c[0].b",
                "the braces there have an anchor or a tag",
            ),
            // Helm runs the actions in a comment too
            (
                "a:\n  b: 1\n  # {{- if .x }}\n  c: 1\n  # {{- end }}\nd:\n  e: {{ .y }}\n",
                "a.c",
                "d.c",
                "line 3 belongs to a condition or a loop that is not only about this entry",
            ),
            (
                "a:\n  b: 1\n# {{- if .x }}\nc:\n  d: 1\n# {{- end }}\n",
                "a.b",
                "c.b",
                "line 3 is between the two places, and a condition or a loop would not count as before",
            ),
            (
                "a:\n  c: 1\n  # {{- include \"x\" . | nindent 2 }}\n  b: 1\nd:\n  e: 1\n",
                "a.b",
                "d.b",
                "line 3 is in a comment, where Helm runs it too",
            ),
            (
                "a:\n  b: \"{{ $x }}\"\nc: \"{{ $x = 1 }}\"\nd:\n  e: 1\n",
                "a.b",
                "d.b",
                "line 3 sets a variable between the two places",
            ),
            (
                "a:\n  b: 1\ne: {}\n  {{- toYaml .x | nindent 2 }}\n",
                "a.b",
                "e.b",
                "in a template, lines with {{ }} can depend on their place",
            ),
        ] {
            let problem = moved(text, path, to).expect_err(text);
            assert!(problem.contains(expected), "{text}: {problem}");
        }
    }

    #[test]
    fn the_check_sees_lines_that_go_to_another_entry() {
        let text = "a:\n  # b\n  b: 1\n  c: 1\nd:\n  e: 1\n  # f: 1\n";
        let tree = parse(text);
        let places = Places::new(&tree);
        let (path, to) = ("a.b".parse().unwrap(), "d.b".parse().unwrap());
        let value = tree.find(0, &path).unwrap().value;
        let (entry, key) = (
            places.entry_of(value).unwrap(),
            named_key(&places, value, path.clone()).unwrap(),
        );
        let (map, name) = new_place(&places, 0, &path, &to, value).unwrap();
        let moving = Move::new(&places, &path, &to, key, entry, map, name).unwrap();
        let check = |after: &str| {
            let after = parse(after);
            moving.check_lines(&Places::new(&after)).map_err(|problem| problem.code)
        };
        assert_eq!(check("a:\n  c: 1\nd:\n  e: 1\n  # f: 1\n\n  # b\n  b: 1\n"), Ok(()));
        for wrong in [
            // the comment of the entry stays behind
            "a:\n  # b\n  c: 1\nd:\n  e: 1\n  # f: 1\n\n  b: 1\n",
            // the line that is switched off is about the new entry
            "a:\n  c: 1\nd:\n  e: 1\n  # f: 1\n  # b\n  b: 1\n",
            "a:\n  c: 1\nd:\n  e: 1\n  # b\n  b: 1\n  # f: 1\n",
            // other characters with the same meaning
            "a:\n  c: 1\nd:\n  e: 1\n  # f: 1\n\n  # b\n  b:  1\n",
            "a:\n  c:  1\nd:\n  e: 1\n  # f: 1\n\n  # b\n  b: 1\n",
        ] {
            assert_eq!(check(wrong), Err("other-lines"), "{wrong}");
        }
    }
}
