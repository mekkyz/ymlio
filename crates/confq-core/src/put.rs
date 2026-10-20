//! Puts a value in the place of another one.

use crate::change::{Edit, apply};
use crate::entries::{Entry, Places};
use crate::expected::OTHER_ALIAS;
use crate::lines::{
    blanks_before, count_breaks, count_spaces, is_blank_line, is_first_on_line, is_line_start, line_end,
    line_start_of_text, lines, move_lines, move_right, next_line, skip_blanks, slice, spaces, with_margin,
    without_break,
};
use crate::problem::{Problem, Result};
use crate::proof::mistake;
use crate::text::Span;
use crate::tree::{Comment, Kind, NodeId, Style, Syntax, Tree};
use crate::write::{Braces, double_quoted, ending_of, in_braces, is_refused_in_brackets, parse_value};
use std::borrow::Cow;

/// The ways to write a value into another text, from the nicest to the safest.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Way {
    AsItIs,
    /// With a different mark after `|`, so that empty lines below do not join the text.
    OtherEnding,
    QuotedEnd,
    InBraces,
}

pub(crate) const WAYS: [Way; 4] = [Way::AsItIs, Way::OtherEnding, Way::QuotedEnd, Way::InBraces];

/// Tries all ways until one works. Otherwise returns the first problem that says more than [`no_way`]. If only that way writes
/// something else, a later problem with an alias is the reason.
pub(crate) fn first_possible<Answer>(attempt: impl Fn(Way) -> Result<Answer>) -> Result<Answer> {
    let mut first_problem = None;
    for way in WAYS {
        match attempt(way) {
            Ok(answer) => return Ok(answer),
            Err(problem) if problem.code == "no-way" => {}
            Err(problem) => {
                let is_reason = |first: &Problem| first.hint == mistake() && problem.message.ends_with(OTHER_ALIAS);
                if first_problem.as_ref().is_none_or(is_reason) {
                    first_problem = Some(problem);
                }
            }
        }
    }
    Err(first_problem.unwrap_or_else(no_way))
}

pub(crate) fn edit(start: usize, end: usize, text: impl Into<String>) -> Edit {
    Edit {
        span: Span::new(start, end),
        text: text.into(),
    }
}

/// Tells the caller to try the next way.
pub(crate) fn no_way() -> Problem {
    Problem::new("no-way", "this value cannot be written here", "")
}

pub(crate) fn comment_in_brackets() -> Problem {
    let message = "a comment cannot be written around a value inside { } or [ ]";
    Problem::new(
        "comment-in-brackets",
        message,
        "leave the comment out, or write the map around it over several lines",
    )
}

/// The only value of a text, with its comments.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Value<'v> {
    pub(crate) places: &'v Places<'v>,
    /// `None` if there are only comments or nothing at all.
    pub(crate) root: Option<NodeId>,
}

impl<'v> Value<'v> {
    pub(crate) fn new(places: &'v Places<'v>) -> Value<'v> {
        let root = places.root(0).filter(|root| !places.is_absent(*root));
        Value { places, root }
    }

    fn is(&self, test: impl Fn(&Places<'v>, NodeId) -> bool) -> bool {
        self.root.is_some_and(|root| test(self.places, root))
    }

    fn is_block_collection(&self) -> bool {
        self.is(|places, root| places.is_block_collection(root))
    }

    fn is_block_text(&self) -> bool {
        self.is(|places, root| places.is_block_text(root))
    }

    fn has_properties(&self) -> bool {
        self.is(|places, root| places.has_properties(root))
    }

    pub(crate) fn has_block_style(&self) -> bool {
        self.is_block_collection() || self.is_block_text()
    }

    /// The value with its comments, without blank lines around it.
    pub(crate) fn body(&self) -> (usize, usize) {
        let range = |id: NodeId| (self.places.start(id), self.places.end_without_break(id));
        let root = self.root.map(range);
        let comments = self.places.comments.first().zip(self.places.comments.last());
        let comments = comments.map(|(first, last)| (first.span.start as usize, last.span.end as usize));
        match (root, comments) {
            (Some(root), Some(comments)) => (root.0.min(comments.0), root.1.max(comments.1)),
            (one, two) => one.or(two).unwrap_or_default(),
        }
    }

    fn column(&self) -> usize {
        let Some(root) = self.root else { return 0 };
        if self.is_block_collection() {
            return self.places.node(root).indent as usize;
        }
        let start = self.places.start(root);
        let column = self.places.column(start);
        if count_spaces(self.places.text, start - column) == column {
            column
        } else {
            0
        }
    }

    /// `None` if the way is not possible or changes nothing.
    fn written(&self, way: Way, is_in_brackets: bool) -> Option<Cow<'v, str>> {
        let text = self.places.text;
        let has_block_style = self.has_block_style();
        let change = match way {
            Way::AsItIs if is_in_brackets && has_block_style => return None,
            Way::AsItIs if self.places.ends_with_open_line() => return Some(Cow::Borrowed(text)),
            Way::AsItIs => match self.places.closing(0) {
                None => return Some(Cow::Borrowed(text)),
                change => change,
            },
            Way::OtherEnding | Way::QuotedEnd if is_in_brackets => return None,
            Way::OtherEnding => self.other_ending(),
            Way::QuotedEnd => self.quoted_end(),
            Way::InBraces if !self.places.comments.is_empty() => return None,
            Way::InBraces => return in_braces(self.places.tree, self.root?, Braces::Yaml).map(Cow::Owned),
        };
        apply(text, &[change?]).ok().map(Cow::Owned)
    }

    fn other_ending(&self) -> Option<Edit> {
        let leaf = self.places.last_leaf(self.root?);
        if !self.places.is_block_text(leaf) {
            return None;
        }
        let ending = ending_of(&self.places.tree.value(leaf));
        let change = self.places.other_header(leaf, ending)?;
        Some(change).filter(|change| self.places.text.get(change.span.range()) != Some(&change.text))
    }

    /// Double quotes keep the last value separate from what follows.
    fn quoted_end(&self) -> Option<Edit> {
        let (places, tree) = (self.places, self.places.tree);
        let leaf = places.last_leaf(self.root?);
        let node = places.node(leaf);
        let is_safe = node.kind == Kind::Scalar && tree.is_tagged(leaf, "str") && !tree.reading(leaf).needs_quotes();
        if !is_safe && !places.is_block_text(leaf) {
            return None;
        }
        let mut quoted = double_quoted(&tree.value(leaf));
        let header = places.comments_between(node.span.start as usize, places.end(leaf));
        for comment in header {
            quoted.push(' ');
            quoted.push_str(places.comment_text(comment));
        }
        Some(edit(node.span.start as usize, places.end_without_break(leaf), quoted))
    }
}

impl Places<'_> {
    pub(crate) fn header_end(&self, id: NodeId) -> usize {
        let start = self.node(id).span.start as usize;
        start + length_of_header(slice(self.text, start, self.text.len()))
    }

    /// The comments in `| # comment` and behind an anchor or a tag, which stay when the value is replaced.
    pub(crate) fn header_comments(&self, id: NodeId) -> &[Comment] {
        let (start, content) = (self.start(id), self.node(id).span.start as usize);
        let end = if self.is_block_text(id) {
            self.node(id).text_start as usize
        } else if self.is_in_brackets(id) {
            start
        } else if self.is_block_collection(id) {
            content.min(line_end(self.text, start))
        } else {
            content
        };
        self.comments_between(start, end)
    }

    fn header_lines(&self, id: NodeId, indent: usize) -> String {
        let comments = self
            .header_comments(id)
            .iter()
            .map(|comment| self.comment_text(comment));
        comments
            .collect::<Vec<_>>()
            .join(&format!("{}{}", self.newline, spaces(indent)))
    }

    fn other_header(&self, id: NodeId, ending: &str) -> Option<Edit> {
        let (start, end) = (self.node(id).span.start as usize, self.header_end(id));
        let header = slice(self.text, start, end);
        Some(edit(start, end, header.replace(['+', '-'], "") + ending))
    }

    /// Adds `-` to a last `|` without a line break, because the break added for the next entry would count.
    pub(crate) fn closing(&self, document: usize) -> Option<Edit> {
        let leaf = self.last_leaf(self.root(document)?);
        let is_open =
            self.is_block_text(leaf) && self.end(leaf) >= self.text.len() && !self.text.ends_with(['\n', '\r']);
        let header_end = self.header_end(leaf);
        let ending = slice(self.text, self.node(leaf).span.start as usize, header_end);
        let is_empty = count_breaks(slice(self.text, header_end, self.text.len())) == 0;
        if !is_open || is_empty || ending.contains('-') {
            return None;
        }
        self.other_header(leaf, "-")
    }

    pub(crate) fn step(&self, id: NodeId) -> usize {
        self.indent_step(self.node(id).document as usize)
    }
}

/// A position in a block map or list.
#[derive(Clone, Debug)]
pub(crate) struct Site<'t> {
    /// The column of the parent, `None` for a whole document.
    pub(crate) parent_column: Option<usize>,
    /// The column for a map or a list on its own line.
    pub(crate) indent: usize,
    pub(crate) is_in_list: bool,
    /// A comment with its leading blanks that stays on the line of the key.
    pub(crate) key_comment: String,
    pub(crate) newline: &'t str,
}

impl Site<'_> {
    /// What follows the colon or the dash, without a line break.
    pub(crate) fn render(&self, value: &Value) -> String {
        let (start, end) = value.body();
        if start == end && value.root.is_none() {
            return self.key_comment.clone();
        }
        if self.stays_on_key_line(value, start) {
            let text = self.moved(value, start, end, false);
            let (first, rest) = text.split_at(line_end(&text, 0));
            return format!(" {first}{}{rest}", self.key_comment);
        }
        let text = value.places.text;
        let line = line_start_of_text(text, start);
        let from = if is_first_on_line(text, start) { line } else { start };
        let moved = self.moved(value, from, end, true);
        format!("{}{}{moved}", self.key_comment, self.newline)
    }

    fn stays_on_key_line(&self, value: &Value, start: usize) -> bool {
        let Some(root) = value.root else {
            return self.key_comment.is_empty() && value.places.comments.len() == 1;
        };
        let root_start = value.places.start(root);
        let (is_collection, is_block_text) = (value.is_block_collection(), value.is_block_text());
        if self.key_comment.is_empty() {
            return self.is_in_list || start == root_start && (!is_collection || value.has_properties());
        }
        if is_block_text && count_breaks(&self.key_comment) > 0 {
            return false;
        }
        if start != root_start || !is_block_text && !(is_collection && value.has_properties()) {
            return false;
        }
        let first_line = line_end(value.places.text, start);
        let content = value.places.node(root).span.start as usize;
        value.places.comments_between(start, first_line).is_empty() && (is_block_text || content > first_line)
    }

    /// Block text only moves with the map around it.
    fn moved(&self, value: &Value, start: usize, end: usize, moves_first: bool) -> String {
        let text = value.places.text;
        let column = value.column();
        let Some(root) = value.root.filter(|_| value.is_block_text()) else {
            let value_end = value.root.map_or(end, |root| value.places.end_without_break(root));
            let below = next_line(text, value_end).clamp(start, end);
            let mut lined_up = slice(text, start, below).to_string();
            for line in lines(slice(text, below, end)) {
                // a comment further left could belong to the next key
                if count_spaces(line, 0) < column && !is_blank_line(line, 0) {
                    lined_up.push_str(&spaces(column));
                    lined_up.push_str(line.trim_start_matches([' ', '\t']));
                } else {
                    lined_up.push_str(line);
                }
            }
            return move_lines(&lined_up, column, self.indent, moves_first);
        };
        let body_start = next_line(text, value.places.node(root).span.start as usize).min(end);
        let mut moved = move_lines(slice(text, start, body_start), column, self.indent, moves_first);
        let body_end = value.places.end_without_break(root).clamp(body_start, end);
        let (body, below) = (slice(text, body_start, body_end), slice(text, body_end, end));
        let columns = match self.parent_column {
            Some(_) if starts_at_first_column(body) => self.indent,
            column => column.unwrap_or(0),
        };
        moved.push_str(&move_right(body, columns, true));
        let text_column = value.places.node(root).indent as usize + columns;
        match self
            .parent_column
            .map(|column| column + 1)
            .filter(|column| *column < text_column)
        {
            // left of the text, so that it is not part of it, but still below the key
            Some(column) => {
                for line in lines(below) {
                    let comment = line.trim_start_matches([' ', '\t']);
                    let indentation = if comment.starts_with('#') { column } else { 0 };
                    moved.push_str(&spaces(indentation));
                    moved.push_str(comment);
                }
            }
            None => moved.push_str(&move_right(below, columns, false)),
        }
        moved
    }
}

fn length_of_header(text: &str) -> usize {
    let marks = text.bytes().skip(1);
    1 + marks
        .take_while(|mark| matches!(mark, b'+' | b'-' | b'1'..=b'9'))
        .count()
}

/// The length of the first word if it is the same, or if both are a `|` or `>`.
fn length_of_same_word(old: &str, text: &str) -> Option<usize> {
    let is_header = |text: &str| text.starts_with(['|', '>']);
    let length = if is_header(old) && is_header(text) {
        length_of_header(text)
    } else {
        text.strip_prefix(old)?;
        old.len()
    };
    let rest = text.get(length..)?;
    (rest.is_empty() || rest.starts_with([' ', '\t', '\n', '\r'])).then_some(length)
}

/// `#`, a line break or something else, for which a blank stands.
fn what_stands_at(text: &str, at: usize) -> u8 {
    match text.as_bytes().get(at) {
        None | Some(b'\n' | b'\r') => b'\n',
        Some(b'#') => b'#',
        Some(_) => b' ',
    }
}

fn has_blank_line(text: &str, start: usize, end: usize) -> bool {
    count_breaks(slice(text, start, end)) > 1
}

pub(crate) fn starts_at_first_column(text: &str) -> bool {
    let first = lines(text).find(|line| !without_break(line).trim_start_matches(' ').is_empty());
    first.is_some_and(|line| !line.starts_with([' ', '#']))
}

pub(crate) struct Put<'t> {
    pub(crate) places: &'t Places<'t>,
    pub(crate) old: NodeId,
    /// The old value with the comments around it that the new value brings again.
    pub(crate) start: usize,
    pub(crate) end: usize,
    /// The new value brings the comments behind the anchor, the tag or the `|` again.
    pub(crate) has_same_header: bool,
    /// Also replaces the comments around the old value, up to here.
    pub(crate) area_end: Option<usize>,
}

impl<'t> Put<'t> {
    pub(crate) fn new(places: &'t Places<'t>, old: NodeId) -> Put<'t> {
        Put {
            places,
            old,
            start: places.start(old),
            end: places.end_without_break(old),
            has_same_header: false,
            area_end: None,
        }
    }

    /// True if the value stands there already, maybe further to the right.
    pub(crate) fn has_text(&self, value: &Value) -> bool {
        let (start, end) = value.body();
        let mut old = lines(slice(self.places.text, self.start, self.end)).map(without_break);
        let mut new = lines(slice(value.places.text, start, end)).map(without_break);
        let mut moved = None;
        if old.next() != new.next() {
            return false;
        }
        loop {
            let (old, new) = match (old.next(), new.next()) {
                (Some(old), Some(new)) => (old, new),
                (old, new) => return old == new,
            };
            let (old_word, new_word) = (old.trim_start_matches(' '), new.trim_start_matches(' '));
            let columns = (old.len() - old_word.len()).checked_sub(new.len() - new_word.len());
            let is_moved =
                old_word.is_empty() || columns.is_some_and(|columns| *moved.get_or_insert(columns) == columns);
            if old_word != new_word || !is_moved {
                return false;
            }
        }
    }

    pub(crate) fn edits(&self, value: &str, way: Way) -> Result<Vec<Edit>> {
        let entry = self.places.entry_of(self.old);
        let is_in_brackets = entry.is_some_and(|entry| self.places.is_flow(entry.owner));
        let is_key = entry.is_some_and(|entry| entry.key == Some(self.old));
        let edits = with_value(
            (value, self.places.tree.syntax),
            way,
            is_in_brackets || is_key,
            |value| match entry {
                Some(_) if is_key => self.as_key(value),
                Some(entry) if is_in_brackets => self.in_brackets(&entry, value),
                _ if let Some(edits) = self.below_header(value) => Ok(edits),
                Some(entry) => Ok(self.in_block(&entry, value)),
                None => Ok(self.as_document(value)),
            },
        )?;
        Ok(edits.into_iter().map(|edit| self.with_old_blanks(edit)).collect())
    }

    /// The blanks behind the anchor, the tag and the `|` stay as they are.
    fn with_old_blanks(&self, mut change: Edit) -> Edit {
        let (text, node) = (self.places.text, self.places.node(self.old));
        let mut words: Vec<Span> = [node.anchor, node.tag].into_iter().flatten().collect();
        words.sort_unstable_by_key(|word| word.start);
        if self.places.is_block_text(self.old) {
            words.push(Span::new(node.span.start as usize, self.places.header_end(self.old)));
        }
        let mut at = skip_blanks(&change.text, 0);
        for word in words.into_iter().filter(|_| self.area_end.is_none()) {
            let new = slice(&change.text, at, change.text.len());
            let Some(length) = length_of_same_word(self.places.tree.raw(word), new) else {
                break;
            };
            at += length;
            let (start, end) = (word.end as usize, skip_blanks(text, word.end as usize));
            let new_end = skip_blanks(&change.text, at);
            // PyYAML refuses &a{b: 1}, so an anchor without a value has no gap to keep
            if start == end || what_stands_at(text, end) != what_stands_at(&change.text, new_end) {
                break;
            }
            change.text.replace_range(at..new_end, slice(text, start, end));
            at += end - start;
        }
        change
    }

    /// Replaces only the last line of `key: &anchor # comment` with the value below it.
    fn below_header(&self, value: &Value) -> Option<Vec<Edit>> {
        let (places, new) = (self.places, value.places);
        let (old, root) = (places.node(self.old), new.node(value.root?));
        let is_simple = |places: &Places, id: NodeId| !places.is_block_collection(id) && !places.is_block_text(id);
        let content = slice(new.text, root.span.start as usize, root.span.end as usize);
        let has_same = [(old.anchor, root.anchor), (old.tag, root.tag)]
            .into_iter()
            .all(|(old, new_one)| old.map(|span| places.tree.raw(span)) == new_one.map(|span| new.tree.raw(span)));
        let fits = has_same
            && is_simple(places, self.old)
            && value.is(is_simple)
            && new.comments.is_empty()
            && !content.is_empty()
            && count_breaks(content) == 0;
        let mark = places.entry_of(self.old).and_then(|entry| entry.mark);
        let from = mark.unwrap_or(places.start(self.old));
        let is_apart = has_blank_line(places.text, from, old.span.start as usize);
        let is_below = self.area_end.is_none() && (is_apart || !places.header_comments(self.old).is_empty());
        (fits && is_below).then(|| self.change(old.span.start as usize, old.span.end as usize, content.into()))
    }

    fn change(&self, start: usize, end: usize, text: String) -> Vec<Edit> {
        vec![edit(start, end.max(start), text)]
    }

    fn as_key(&self, value: &Value) -> Result<Vec<Edit>> {
        let places = value.places;
        if value.root.is_none() && places.comments.is_empty() {
            return Ok(self.change(self.places.start(self.old), self.places.end(self.old), "null".into()));
        }
        let Some(root) = value.root.filter(|root| {
            !places.node(*root).is_collection() && places.comments.is_empty() && !places.is_block_text(*root)
        }) else {
            let message = "only a single value can be a key here";
            return Err(Problem::new("wrong-key", message, ""));
        };
        let text = slice(places.text, places.start(root), places.end(root));
        Ok(self.change(self.places.start(self.old), self.places.end(self.old), text.into()))
    }

    fn in_brackets(&self, entry: &Entry, value: &Value) -> Result<Vec<Edit>> {
        let places = self.places;
        let text = text_in_brackets(value)?;
        let line = places.line_start(entry.start);
        let text = places.without_tabs(entry.owner, &text);
        let text = if places.tree.is_json() {
            with_margin(&text, slice(places.text, line, skip_blanks(places.text, line)))
        } else {
            move_right(&text, count_spaces(places.text, line), false)
        };
        let (start, end) = (places.start(self.old), places.end(self.old));
        let text = format!("{text}{}", places.comma_before_tab(entry.owner, &text, end));
        if !places.is_absent(self.old) {
            return Ok(self.change(start, end, text));
        }
        let key = entry.key.filter(|_| entry.mark.is_none());
        let is_long_key = |key: &NodeId| count_breaks(slice(places.text, places.start(*key), places.end(*key))) > 0;
        if let Some(key) = key.filter(is_long_key) {
            // many programs read a key over several lines only after a question mark
            let start = places.start(key);
            let mark = if entry.start < start { "" } else { "? " };
            return Ok(vec![edit(start, start, mark), edit(end, end, format!(" : {text}"))]);
        }
        let before = match entry.mark {
            None if entry.key.is_some_and(|key| places.is_absent(key)) => " : ",
            None if entry.key.is_some() => ": ",
            _ => " ",
        };
        Ok(self.change(end, end, format!("{before}{text}")))
    }

    fn as_document(&self, value: &Value) -> Vec<Edit> {
        let places = self.places;
        let text = places.text;
        let document = places.node(self.old).document as usize;
        let content_end = places.region(document).content_end;
        let (value_start, value_end) = value.body();
        let mut site = Site {
            parent_column: None,
            indent: 0,
            is_in_list: false,
            key_comment: String::new(),
            newline: places.newline,
        };
        let (mut start, mut end) = (self.start, self.end);
        if let Some(area_end) = self.area_end {
            let first = places
                .comments_between(places.after_start_mark(document), content_end)
                .first();
            start = first.map_or(start, |comment| start.min(comment.span.start as usize));
            end = if area_end > places.end(self.old) { area_end } else { end };
        }
        if places.is_absent(self.old) && start >= end {
            return vec![place_into_nothing(places, content_end, value)];
        }
        let blanks = blanks_before(text, start);
        if is_line_start(text, blanks) && slice(text, blanks, start).contains('\t') {
            // a tab is allowed before some values only
            start = blanks;
        }
        let mut before = String::new();
        if is_first_on_line(text, start) {
            site.indent = places.column(start);
        } else if value.is_block_collection() && !value.has_properties() {
            before.push_str(places.newline);
        } else if slice(text, 0, start).ends_with("---") {
            before.push(' ');
        }
        let mut moved = site.moved(value, value_start, value_end, false);
        let beside = places.comments_between(end, line_end(text, end)).first();
        let needs_own_lines = value.has_block_style() || !value.places.comments.is_empty();
        if (needs_own_lines || moved.is_empty()) && is_blank_line(text, end) {
            // libyaml refuses a tab behind a last dash or in place of a document
            end = skip_blanks(text, end);
        }
        let header = self.header_lines(site.indent);
        if !header.is_empty() && self.area_end.is_none() {
            if !needs_own_lines && beside.is_none() && count_breaks(&header) == 0 {
                moved = self.before_comment(moved) + &header;
            } else {
                before = format!("{header}{}{}", places.newline, spaces(site.indent));
            }
        }
        if let Some(comment) = beside.filter(|_| needs_own_lines) {
            // it was next to the last line of the old value
            end = comment.span.start as usize;
            let (header, body) = moved.split_at(line_end(&moved, 0));
            if value.is_block_text() && body.trim().is_empty() && !header.contains('#') {
                // below text that is only empty lines it would become part of the text
                let moved = format!("{header} {}{body}", places.comment_text(comment));
                return self.change(start, comment.span.end as usize, format!("{before}{moved}"));
            }
            moved.push_str(places.newline);
            moved.push_str(&spaces(site.indent));
        }
        self.change(start, end, format!("{before}{moved}"))
    }

    fn in_block(&self, entry: &Entry, value: &Value) -> Vec<Edit> {
        let (places, old) = (self.places, self.old);
        let text = places.text;
        let parent_column = places.node(entry.owner).indent as usize;
        let mut site = Site {
            parent_column: Some(parent_column),
            indent: 0,
            is_in_list: places.node(entry.owner).kind == Kind::List,
            key_comment: String::new(),
            newline: places.newline,
        };
        site.indent = self.indent_for(entry, value, &site);
        let Some(mark) = entry.mark else {
            // a key with a question mark but without a colon
            let at = line_end(text, entry.key.map_or(entry.start, |key| places.end(key)));
            let start = format!("{}{}:", places.newline, spaces(parent_column));
            return self.change(at, at, start + &site.render(value));
        };
        if let Some(area_end) = self.area_end {
            let end = if area_end > places.end(old) { area_end } else { self.end }.max(mark);
            // blanks at the end of the line are in the part too
            let end = if is_blank_line(text, end) {
                skip_blanks(text, end)
            } else {
                end
            };
            return self.change(mark, end, site.render(value));
        }
        let (start, end) = (self.start, self.end);
        let is_apart = has_blank_line(text, mark, start) && !value.is_block_text();
        if is_apart || !places.comments_between(mark, start).is_empty() {
            return self.on_its_own_line(value, site);
        }
        let mut end = self.with_key_comment(end, value, &mut site);
        let header = self.header_lines(site.indent);
        let has_comment_beside = !places.comments_between(end, line_end(text, end)).is_empty();
        let is_one_line = !value.has_block_style() && value.places.comments.is_empty() && !has_comment_beside;
        let goes_behind = is_one_line && count_breaks(&header) == 0;
        if !header.is_empty() && !goes_behind {
            let beside = match site.key_comment.trim() {
                "" => String::new(),
                beside => format!("{}{}{beside}", places.newline, spaces(site.indent)),
            };
            site.key_comment = format!(" {header}{beside}");
        }
        let mut written = site.render(value);
        if !header.is_empty() && goes_behind {
            written = self.before_comment(written) + &header;
        }
        let gap = slice(text, mark, start);
        let refuses_tab = gap.contains('\t') && value.is_block_collection();
        let keeps_gap = !places.is_absent(old) && !refuses_tab && !gap.is_empty() && count_breaks(gap) == 0;
        end = end.max(mark);
        match written.strip_prefix(' ').filter(|_| keeps_gap) {
            Some(written) => self.change(start, end, written.into()),
            None => self.change(mark, end, written),
        }
    }

    /// With the blanks that stood before the comment behind an anchor, a tag or a `|`.
    fn before_comment(&self, written: String) -> String {
        let text = self.places.text;
        let comment = self.places.header_comments(self.old).first();
        let start = comment.map_or(0, |comment| comment.span.start as usize);
        let blanks = blanks_before(text, start);
        let is_beside = !is_line_start(text, blanks);
        written + if is_beside { slice(text, blanks, start) } else { " " }
    }

    fn header_lines(&self, indent: usize) -> String {
        if self.has_same_header {
            return String::new();
        }
        self.places.header_lines(self.old, indent)
    }

    /// True for `key: value`, false for an item and for a key with a question mark.
    fn is_behind_key(&self) -> bool {
        let entry = self.places.entry_of(self.old);
        entry.is_some_and(|entry| entry.key.is_some_and(|key| self.places.start(key) == entry.start))
    }

    /// Moves a comment after the old value to the line of the key if the new value needs more lines.
    fn with_key_comment(&self, end: usize, value: &Value, site: &mut Site) -> usize {
        if !value.has_block_style() && value.places.comments.is_empty() {
            return end;
        }
        let text = self.places.text;
        match self.places.comments_between(end, line_end(text, end)).first() {
            Some(comment) => {
                let start = comment.span.start as usize;
                let gap = slice(text, end, start);
                // libyaml refuses a tab directly behind a dash or a question mark
                let gap = if self.is_behind_key() {
                    gap.into()
                } else {
                    gap.replace('\t', " ")
                };
                site.key_comment = gap + self.places.tree.raw(comment.span);
                comment.span.end as usize
            }
            // blanks after the old value would join the last line
            None if is_blank_line(text, end) => skip_blanks(text, end),
            None => end,
        }
    }

    fn on_its_own_line(&self, value: &Value, mut site: Site) -> Vec<Edit> {
        let text = self.places.text;
        let start = if is_first_on_line(text, self.start) {
            line_start_of_text(text, self.start)
        } else {
            self.start
        };
        let end = self.with_key_comment(self.end, value, &mut site);
        let (value_start, value_end) = value.body();
        let indentation = spaces(site.indent);
        let comment = site.key_comment.trim();
        let above = if comment.is_empty() {
            String::new()
        } else {
            format!("{indentation}{comment}{}", site.newline)
        };
        let moved = site.moved(value, value_start, value_end, false);
        self.change(start, end, format!("{above}{indentation}{moved}"))
    }

    fn indent_for(&self, entry: &Entry, value: &Value, site: &Site) -> usize {
        let (places, old) = (self.places, self.old);
        let parent_column = site.parent_column.unwrap_or(0);
        let is_collection = places.is_block_collection(old);
        if site.is_in_list {
            let mark = entry.mark.unwrap_or(entry.start);
            let gap = slice(places.text, mark, self.start);
            let is_on_dash_line = count_breaks(gap) == 0 && !gap.contains('\t');
            if is_on_dash_line && !places.is_absent(old) {
                return places.column(self.start);
            }
            return parent_column + 2;
        }
        if is_collection {
            let column = places.node(old).indent as usize;
            let is_list = |places: &Places, id: NodeId| {
                places.node(id).kind == Kind::List && places.node(id).style == Style::Block
            };
            let are_both_lists = is_list(places, old) && value.is(is_list);
            if column > parent_column || are_both_lists {
                return column;
            }
        }
        parent_column + places.step(old)
    }
}

pub(crate) fn with_value<Answer>(
    (value, syntax): (&str, Syntax),
    way: Way,
    is_in_brackets: bool,
    then: impl FnOnce(&Value) -> Result<Answer>,
) -> Result<Answer> {
    let tree = parse_value(value, syntax);
    let places = Places::new(&tree);
    let given = Value::new(&places);
    match given.written(way, is_in_brackets) {
        None if is_in_brackets && !places.comments.is_empty() => Err(comment_in_brackets()),
        None => Err(no_way()),
        Some(Cow::Borrowed(_)) => then(&given),
        Some(Cow::Owned(text)) => {
            let tree: Tree = parse_value(&text, syntax);
            let places = Places::new(&tree);
            then(&Value::new(&places))
        }
    }
}

pub(crate) fn text_in_brackets(value: &Value) -> Result<String> {
    let Some(root) = value.root else {
        return if value.places.comments.is_empty() {
            Ok("null".into())
        } else {
            Err(comment_in_brackets())
        };
    };
    let (start, end) = (value.places.start(root), value.places.end(root));
    let (body_start, body_end) = value.body();
    if body_start < start || body_end > end {
        return Err(comment_in_brackets());
    }
    let text = slice(value.places.text, start, end);
    let node = value.places.node(root);
    let word = value.places.tree.value(root);
    Ok(if node.style == Style::Empty && node.tag.is_none() {
        // an item without any text would vanish
        format!("{text} null")
    } else if value.places.is_only_tag(root) {
        format!("{text} ")
    } else if node.style == Style::Plain && node.kind == Kind::Scalar && is_refused_in_brackets(&word) {
        let properties = slice(value.places.text, start, node.span.start as usize);
        format!("{properties}{}", double_quoted(&word))
    } else {
        text.into()
    })
}

pub(crate) fn place_into_nothing(places: &Places, at: usize, value: &Value) -> Edit {
    let (start, end) = value.body();
    let text = places.text;
    let site = Site {
        parent_column: None,
        indent: 0,
        is_in_list: false,
        key_comment: String::new(),
        newline: places.newline,
    };
    let mut written = site.moved(value, start, end, false);
    let is_at_line_start = is_line_start(text, at) || at == line_start_of_text(text, at);
    if !is_at_line_start {
        written.insert_str(0, places.newline);
    }
    if at < text.len()
        || !value.places.text.ends_with(['\n', '\r'])
        || !is_blank_line(&written, written.len())
        || !written.ends_with(['\n', '\r'])
    {
        written.push_str(places.newline);
    }
    edit(at, at, written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn put(text: &str, path: &str, value: &str) -> String {
        let tree = parse(text).valid().unwrap();
        let places = Places::new(&tree);
        let old = tree.find(0, &path.parse().unwrap()).unwrap().value;
        apply(text, &Put::new(&places, old).edits(value, Way::AsItIs).unwrap()).unwrap()
    }

    #[test]
    fn values_find_their_place() {
        for (text, path, value, expected) in [
            ("a: 1\nb:   2 # two\n", "b", "22", "a: 1\nb:   22 # two\n"),
            ("a: # c\nb: 1\n", "a", "5", "a: 5 # c\nb: 1\n"),
            ("-\n- 2\n", "[0]", "1", "- 1\n- 2\n"),
            ("a:\n  1\nb: 2\n", "a", "5", "a: 5\nb: 2\n"),
            ("a: # c\n  # d\n  1\nb: 2\n", "a", "5", "a: # c\n  # d\n  5\nb: 2\n"),
            (
                "a: 1 # c\nb: 2\n",
                "a",
                "x: 1\ny:\n  z: 2",
                "a: # c\n  x: 1\n  y:\n    z: 2\nb: 2\n",
            ),
            ("a:\n  x: 1\n  # below\nb: 2\n", "a", "5", "a: 5\n  # below\nb: 2\n"),
            ("a:\n- 1\nb: 2\n", "a", "- 3\n- 4", "a:\n- 3\n- 4\nb: 2\n"),
            ("a:\n    b: 1\nc: 1\n", "c", "d: 1", "a:\n    b: 1\nc:\n    d: 1\n"),
            (
                "a: 1 # c\nb: 2\n",
                "a",
                "|\n  one\n  two\n",
                "a: | # c\n  one\n  two\nb: 2\n",
            ),
            ("a: | # c\n  one\n  two\nb: 2\n", "a", "5", "a: 5 # c\nb: 2\n"),
            ("a: 1\nb: 2\n", "a", "|\n  x", "a: |-\n  x\nb: 2\n"),
            ("a:\n  b: 1\n", "a.b", "|2\n    x\n", "a:\n  b: |2\n      x\n"),
            // many programs cannot read these words in brackets without quotes
            ("[1]\n", "[0]", "http://x/?a=b", "[\"http://x/?a=b\"]\n"),
            ("{a: 1}\n", "a", "&x :b", "{a: &x \":b\"}\n"),
            ("a: 1\n", "a", "http://x/?a=b", "a: http://x/?a=b\n"),
            // libyaml reads a key over two lines only after a question mark
            (
                "{multi\n  line, a: b}\n",
                "\"multi line\"",
                "5",
                "{? multi\n  line : 5, a: b}\n",
            ),
            (
                "{? multi\n  line, a: b}\n",
                "\"multi line\"",
                "5",
                "{? multi\n  line : 5, a: b}\n",
            ),
            (
                "a: {b: 1, c: [2, 3]} # x\n",
                "a.c[1]",
                "4",
                "a: {b: 1, c: [2, 4]} # x\n",
            ),
            ("a: {b, c: , ? d}\n", "a.b", "1", "a: {b: 1, c: , ? d}\n"),
            ("a: {b, c: , ? d}\n", "a.c", "1", "a: {b, c: 1 , ? d}\n"),
            ("? a\n? b\n", "a", "1", "? a\n: 1\n? b\n"),
            ("- a: 1\n  b: 2 # c\n", "[0]", "c: 1\nd: 2", "- # c\n  c: 1\n  d: 2\n"),
            ("- a: 1\n  b: 2\n", "[0]", "c: 1\nd: 2", "- c: 1\n  d: 2\n"),
            (
                "a: &x # c\n  b: 1\nc: 1\n",
                "a",
                "&x\nd: 1",
                "a: &x # c\n  d: 1\nc: 1\n",
            ),
            (
                "a: 1\nb: 2\n",
                "a",
                "|\n  x\n\n# one\n\n# two\n",
                "a: |\n  x\n\n # one\n\n # two\nb: 2\n",
            ),
            ("-  a\n-\tb\n", "[0]", "x: 1\ny: 2\n", "-  x: 1\n   y: 2\n-\tb\n"),
            ("-  a\n-\tb\n", "[1]", "x: 1\ny: 2\n", "-  a\n- x: 1\n  y: 2\n"),
            ("a: 1  \nb: 2\n", "a", "|\n  x\n", "a: |\n  x\nb: 2\n"),
            ("- 1 \n- 2\n", "[0]", "a: |\n  x\n", "- a: |\n    x\n- 2\n"),
            ("a: |+\n  x\n\n\nb: 1\n", "a", "5", "a: 5\nb: 1\n"),
            ("# c\na: 1\n# d\n", "", "[1]", "# c\n[1]\n# d\n"),
            ("---\n", "", "a: 1", "---\na: 1\n"),
            ("a: 1\nb: 2 # c\n", "", "x: 1 # d\n", "x: 1 # d\n# c\n"),
            // libyaml refuses a tab behind a dash without a value
            ("5\t\n", "", "-", "-\n"),
            ("a: 5\t\n", "a", "-", "a:\n  -\n"),
            ("a: 1\nb: 2 # c\n", "", "5", "5 # c\n"),
            ("| # h\n  x\n", "", "5", "5 # h\n"),
            ("| # h\n  x\n", "", "a: 1", "# h\na: 1\n"),
            ("--- | # h\n  x\n", "", "a: 1", "--- # h\na: 1\n"),
            ("--- !t # h\na: 1\n", "", "|\n  y\n", "--- # h\n|\n  y\n"),
            ("&x !t # h\na: 1 # c\n", "", "5", "# h\n5 # c\n"),
            ("a: !t # h\n  b: 1 # c\n", "a", "5", "a: # h\n  5 # c\n"),
            ("a: !t # h\n  b: 1 # c\n", "a", "d: 2", "a: # h\n  # c\n  d: 2\n"),
            ("a: 1\n", "a", "# new\n5 # five\n", "a:\n  # new\n  5 # five\n"),
        ] {
            assert_eq!(put(text, path, value), expected, "{text:?} at {path} becomes {value:?}");
        }
    }
}
