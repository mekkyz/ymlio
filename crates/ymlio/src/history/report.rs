//! The answer as a table for people and as JSON for programs.

use super::lines::{Line, compare};
use super::origin::{Match, Rule};
use super::walk::{ChangeKind, Piece};
use super::{Change, Guess, Place, Report};
use std::fmt::Write as _;
use ymlio_core::text::visible;

/// How the table looks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout {
    /// The number of columns.
    pub width: usize,
    /// Colours for a terminal.
    pub has_colour: bool,
    /// Show the lines of each change below it.
    pub has_lines: bool,
}

const RED: &str = "31";
const GREEN: &str = "32";
const YELLOW: &str = "33";
const FAINT: &str = "2";

/// The columns of the date, the commit and the author.
const DATE: usize = 10;
const ID: usize = 8;
const LONGEST_AUTHOR: usize = 12;
/// A list with one line for each value needs the room for the paths.
const LONGEST_AUTHOR_IN_OVERVIEW: usize = 8;
const GAP: &str = "  ";

/// A subject with less room than this says nothing.
const SHORTEST_SUBJECT: usize = 12;

/// The short form of an id.
pub(super) fn short_id(id: &str) -> &str {
    id.get(..ID).unwrap_or(id)
}

/// The table for people. Lines of the file are never cut, everything else fits into the width.
pub fn to_text(report: &Report, layout: &Layout) -> String {
    let author = report
        .changes
        .iter()
        .filter_map(|change| change.commit.as_ref())
        .map(|commit| width(&clean(&commit.author)))
        .max();
    let longest = if report.is_overview {
        LONGEST_AUTHOR_IN_OVERVIEW
    } else {
        LONGEST_AUTHOR
    };
    let table = Table {
        report,
        layout,
        author: author.unwrap_or(0).min(longest),
    };
    if report.is_overview {
        table.overview()
    } else if report.is_single {
        table.single()
    } else {
        table.grouped()
    }
}

struct Table<'all> {
    report: &'all Report,
    layout: &'all Layout,
    author: usize,
}

impl Table<'_> {
    fn paint(&self, colour: &str, text: &str) -> String {
        if self.layout.has_colour && !text.trim().is_empty() {
            format!("\x1b[{colour}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    /// Date, commit and author.
    fn start(&self, change: &Change) -> String {
        let Some(commit) = &change.commit else {
            let text = fill("not committed yet", self.start_width());
            return self.paint(YELLOW, &text);
        };
        let date = fill(commit.date.get(..DATE).unwrap_or(&commit.date), DATE);
        let author = fill(&keep(&clean(&commit.author), self.author), self.author);
        let id = self.paint(YELLOW, short_id(&commit.id));
        format!("{date}{GAP}{id}{GAP}{author}")
    }

    fn start_width(&self) -> usize {
        DATE + GAP.len() + ID + GAP.len() + self.author
    }

    fn kind(&self, kind: ChangeKind, columns: usize) -> String {
        let colour = match kind {
            ChangeKind::Added | ChangeKind::CameBack => GREEN,
            ChangeKind::Removed => RED,
            ChangeKind::Changed => "36",
            ChangeKind::Renamed | ChangeKind::Moved | ChangeKind::Copied => "35",
            ChangeKind::Present | ChangeKind::Comment => FAINT,
        };
        self.paint(colour, &fill(kind.word(), columns))
    }

    fn kind_width(&self) -> usize {
        let words = self.report.changes.iter().map(|change| change.kind.word().len());
        words.max().unwrap_or(0)
    }

    fn room(&self, used: usize) -> usize {
        self.layout.width.saturating_sub(used).max(10)
    }

    /// One line for each value with its last change.
    fn overview(&self) -> String {
        const SHORTEST_VALUE: usize = 8;
        let mut text = String::new();
        let room = self.room(self.start_width() + GAP.len());
        let paths = self
            .report
            .changes
            .iter()
            .map(|change| width(&full_path(&change.place)));
        let longest = room.saturating_sub(GAP.len() + SHORTEST_VALUE);
        let column = paths.filter(|width| *width <= longest).max().unwrap_or(0);
        for change in &self.report.changes {
            let path = fill(&shorten_middle(&full_path(&change.place), room), column);
            let value = change.new.as_ref().map(show).unwrap_or_default();
            let rest = room.saturating_sub(width(&path) + GAP.len());
            let value = if rest < SHORTEST_VALUE {
                String::new()
            } else {
                shorten(&value, rest)
            };
            push_line(&mut text, &format!("{}{GAP}{path}{GAP}{value}", self.start(change)));
            self.add_lines(&mut text, change);
        }
        text
    }

    /// One line for each change of one value, and more lines if the value is long.
    fn single(&self) -> String {
        let kind = self.kind_width();
        let used = self.start_width() + GAP.len() + kind + GAP.len();
        let room = self.room(used);
        let mut known = self.report.place.clone();
        let mut rows = Vec::new();
        for change in &self.report.changes {
            let mut what = describe(change);
            if change.place != known && change.from.is_none() {
                let path = full_path(&change.place);
                let is_same_file = change.place.file == known.file;
                what.put_in_front(&if is_same_file {
                    path
                } else {
                    format!("{} {path}", clean(&change.place.file))
                });
                known = change.place.clone();
            }
            if let Some(from) = &change.from {
                known = place_before(&known, &change.place, &from.place);
            }
            rows.push((change, what));
        }
        let most = room.saturating_sub(GAP.len() + SHORTEST_SUBJECT);
        let widths = rows.iter().map(|(_, what)| width(&what.on_one_line()));
        let column = widths.filter(|width| *width <= most).max().unwrap_or(0);
        let mut text = String::new();
        for (change, what) in rows {
            let whole = what.on_one_line();
            let subject = |room: usize| {
                let subject = change.commit.as_ref().map(|commit| clean(&commit.subject));
                self.paint(FAINT, &shorten(&subject.unwrap_or_default(), room))
            };
            let start = format!("{}{GAP}{}{GAP}", self.start(change), self.kind(change.kind, kind));
            if width(&whole) <= column {
                let subject = subject(room - column - GAP.len());
                push_line(&mut text, &format!("{start}{}{GAP}{subject}", fill(&whole, column)));
            } else if width(&whole) <= room {
                push_line(&mut text, &format!("{start}{whole}"));
            } else {
                push_line(&mut text, &format!("{start}{}", subject(room)));
                self.add_below(&mut text, &what, 4);
            }
            self.add_reasons(&mut text, change, used);
            self.add_lines(&mut text, change);
        }
        text
    }

    /// Each commit with the changes below it.
    fn grouped(&self) -> String {
        const INDENT: &str = "  ";
        const SHORTEST_VALUE: usize = 20;
        let kind = self.kind_width();
        let used = INDENT.len() + kind + GAP.len();
        let room = self.room(used);
        let longest = room.saturating_sub(GAP.len() + SHORTEST_VALUE);
        let mut text = String::new();
        let mut file = &self.report.place.file;
        let mut rest = self.report.changes.as_slice();
        while let Some(first) = rest.first() {
            let length = rest.iter().take_while(|change| change.commit == first.commit).count();
            let (group, after) = rest.split_at(length);
            rest = after;
            let subject = first
                .commit
                .as_ref()
                .map(|commit| clean(&commit.subject))
                .unwrap_or_default();
            let subject = shorten(&subject, self.room(self.start_width() + GAP.len()));
            push_line(&mut text, &format!("{}{GAP}{subject}", self.start(first)));
            let widths = group.iter().map(|change| width(&full_path(&change.place)));
            let column = widths.filter(|width| *width <= longest).max().unwrap_or(0);
            for change in group {
                if change.place.file != *file {
                    file = &change.place.file;
                    let name = shorten_start(&clean(file), self.layout.width.saturating_sub(5));
                    push_line(&mut text, &format!("{INDENT}in {name}"));
                }
                let start = format!("{INDENT}{}{GAP}", self.kind(change.kind, kind));
                let path = full_path(&change.place);
                let what = describe(change);
                let whole = what.on_one_line();
                if change.from.is_some() && width(&whole) <= room {
                    push_line(&mut text, &format!("{start}{whole}"));
                } else if change.from.is_none() && column.max(width(&path)) + GAP.len() + width(&whole) <= room {
                    push_line(&mut text, &format!("{start}{}{GAP}{whole}", fill(&path, column)));
                } else {
                    push_line(&mut text, &format!("{start}{}", shorten_middle(&path, room)));
                    self.add_below(&mut text, &what, used);
                }
                self.add_reasons(&mut text, change, used);
                self.add_lines(&mut text, change);
            }
        }
        text
    }

    /// Old and new on lines of their own.
    fn add_below(&self, text: &mut String, what: &What, indent: usize) {
        let room = self.room(indent);
        let (first, second) = what.shortened(room);
        let space = " ".repeat(indent);
        push_line(text, &format!("{space}{first}"));
        if let Some(second) = second {
            let arrow = format!("{:>indent$}", "-> ");
            push_line(text, &format!("{arrow}{second}"));
        }
    }

    /// The rule and the numbers behind a guess.
    fn add_reasons(&self, text: &mut String, change: &Change, indent: usize) {
        let room = self.room(indent);
        let indent = " ".repeat(indent);
        let mut add = |line: &str| push_line(text, &format!("{indent}{}", self.paint(FAINT, &shorten(line, room))));
        if let Some(from) = &change.from {
            add(&format!("guess: {}", reason(&from.matching)));
        }
        if let Some(to) = &change.to {
            let file = if to.place.file == change.place.file {
                ""
            } else {
                &clean(&to.place.file)
            };
            let path = full_path(&to.place);
            let place = if file.is_empty() || to.place.path.is_empty() {
                format!("{file}{path}")
            } else {
                format!("{file} {path}")
            };
            let place = if to.place.path.is_empty() {
                clean(&to.place.file)
            } else {
                place
            };
            add(&format!("went to {}", shorten_start(&place, room.saturating_sub(8))));
            add(&format!("guess: {}", reason(&to.matching)));
        }
    }

    /// The lines of the file, old ones with `-` and new ones with `+`.
    fn add_lines(&self, text: &mut String, change: &Change) {
        if !self.layout.has_lines {
            return;
        }
        const INDENT: &str = "    ";
        let lines = |piece: &Option<Piece>| piece.as_ref().map(|piece| piece.lines.clone()).unwrap_or_default();
        let (mut old, mut new) = (lines(&change.old), lines(&change.new));
        if change.from.is_some() {
            // only the line with the name
            for lines in [&mut old, &mut new] {
                *lines = lines.lines().next().unwrap_or_default().to_string();
            }
            if old == new {
                return;
            }
        }
        if let Some(piece) = change.new.as_ref().or(change.old.as_ref()) {
            let place = format!("{INDENT}{}:{}", clean(&change.place.file), piece.line);
            push_line(text, &self.paint(FAINT, &place));
        }
        for line in compare(&old, &new) {
            let line = match line {
                Line::Old(line) => self.paint(RED, &format!("-{}", visible(line))),
                Line::New(line) => self.paint(GREEN, &format!("+{}", visible(line))),
                Line::Same(line) => format!(" {}", visible(line)),
                Line::Skipped(count) => {
                    let lines = if count == 1 { "line" } else { "lines" };
                    self.paint(FAINT, &format!(" ... {count} {lines} the same"))
                }
            };
            push_line(text, &format!("{INDENT}{line}"));
        }
    }
}

fn push_line(text: &mut String, line: &str) {
    text.push_str(line.trim_end());
    text.push('\n');
}

fn reason(matching: &Match) -> String {
    match matching.rule {
        Rule::OnlyValue => "the value was only there".into(),
        Rule::AllValues => format!("all {} values match", matching.of),
        Rule::HalfOfTheValues if matching.of == 1 => "its only value matches".into(),
        Rule::HalfOfTheValues => format!("{} of {} values match", matching.same, matching.of),
    }
}

/// The place that a value had before a key above it, or the file, was renamed.
fn place_before(known: &Place, new: &Place, old: &Place) -> Place {
    let rest = if new.path.is_empty() {
        Some(known.path.as_str())
    } else {
        known.path.strip_prefix(new.path.as_str())
    };
    let Some(rest) = rest else {
        return known.clone();
    };
    let has_mark = old.path.is_empty() || rest.is_empty() || rest.starts_with(['.', '[']);
    let path = match (old.path.as_str(), rest) {
        ("", rest) => rest.strip_prefix('.').unwrap_or(rest).to_string(),
        (path, rest) if has_mark => format!("{path}{rest}"),
        (path, rest) => format!("{path}.{rest}"),
    };
    Place { path, ..old.clone() }
}

/// What happened: one text, or an old and a new one.
#[derive(Clone, PartialEq, Eq, Debug)]
struct What {
    first: String,
    second: Option<String>,
}

impl What {
    fn one(text: String) -> What {
        What {
            first: text,
            second: None,
        }
    }

    fn pair(old: String, new: String) -> What {
        What {
            first: old,
            second: Some(new),
        }
    }

    fn put_in_front(&mut self, path: &str) {
        self.first = format!("{path}: {}", self.first);
    }

    fn on_one_line(&self) -> String {
        match &self.second {
            Some(second) => format!("{} -> {second}", self.first),
            None => self.first.clone(),
        }
    }

    /// Cut to a number of columns. Two long texts lose the start that they share, so that the difference is seen.
    fn shortened(&self, room: usize) -> (String, Option<String>) {
        const KEPT: usize = 10;
        let Some(second) = &self.second else {
            return (shorten(&self.first, room), None);
        };
        let pairs = self.first.chars().zip(second.chars());
        let same = pairs.take_while(|(old, new)| old == new).count();
        let is_long = width(&self.first).max(width(second)) > room;
        let shown = |text: &str| {
            if is_long && same > KEPT + 3 {
                let rest: String = text.chars().skip(same - KEPT).collect();
                shorten(&format!("...{rest}"), room)
            } else {
                shorten(text, room)
            }
        };
        (shown(&self.first), Some(shown(second)))
    }
}

/// What happened, without the path.
fn describe(change: &Change) -> What {
    let old = change.old.as_ref().map(show).unwrap_or_default();
    let new = change.new.as_ref().map(show).unwrap_or_default();
    match (&change.from, change.kind) {
        (Some(from), ChangeKind::Renamed) if change.place.path.is_empty() && change.place.document.is_none() => {
            What::pair(clean(&from.place.file), clean(&change.place.file))
        }
        (Some(from), ChangeKind::Renamed) => What::pair(full_path(&from.place), full_path(&change.place)),
        (Some(from), _) => What::one(format!("from {}", show_place(from, change))),
        (None, ChangeKind::Changed | ChangeKind::Comment) if change.old.is_some() && change.new.is_some() => {
            What::pair(old, new)
        }
        (None, ChangeKind::Comment) if change.new.is_none() => What::one(format!("{old} (removed)")),
        (None, ChangeKind::Removed) => What::one(old),
        _ => What::one(new),
    }
}

fn show_place(guess: &Guess, change: &Change) -> String {
    let path = full_path(&guess.place);
    match (guess.place.file == change.place.file, guess.place.path.is_empty()) {
        (true, _) => path,
        (false, true) => clean(&guess.place.file),
        (false, false) => format!("{} {path}", clean(&guess.place.file)),
    }
}

/// The path with its document in front.
fn full_path(place: &Place) -> String {
    let path = if place.path.is_empty() {
        "the whole file"
    } else {
        &place.path
    };
    match &place.document {
        Some(document) if place.path.is_empty() => clean(&format!("document {document}")),
        Some(document) => clean(&format!("{document}: {path}")),
        None => clean(path),
    }
}

/// A value on one line.
fn show(piece: &Piece) -> String {
    let count = |word: &str| format!("a {word} with {}", plural(piece.values, "value"));
    match (&piece.value, piece.type_name.as_str()) {
        (None, _) if piece.values == 1 && !piece.raw.contains(['\n', ':', '-']) => clean(&piece.raw),
        (None, "seq") => count("list"),
        (None, "alias") => clean(&piece.raw),
        (None, _) => count("map"),
        (Some(_), _) if piece.raw.is_empty() => "(empty)".into(),
        (Some(_), _) if !piece.raw.contains(['\n', '\r']) => clean(&piece.raw),
        (Some(value), _) => {
            let lines = value.lines().count();
            let first = value.lines().find(|line| !line.trim().is_empty()).unwrap_or_default();
            format!("{} ... ({})", clean(first), plural(lines, "line"))
        }
    }
}

fn plural(count: usize, word: &str) -> String {
    if count == 1 {
        format!("1 {word}")
    } else {
        format!("{count} {word}s")
    }
}

/// Text that cannot change the terminal, on one line.
fn clean(text: &str) -> String {
    visible(text).replace(['\n', '\t'], " ")
}

/// The number of columns that a text needs in a terminal.
fn width(text: &str) -> usize {
    text.chars().map(columns).sum()
}

fn columns(character: char) -> usize {
    match u32::from(character) {
        0..0x300 => 1,
        0x300..=0x36F | 0x200B..=0x200D | 0xFE00..=0xFE0F | 0x20D0..=0x20FF => 0,
        0x1100..=0x115F
        | 0x2E80..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1FAFF
        | 0x20000..=0x3FFFD => 2,
        _ => 1,
    }
}

/// Fills a text with spaces up to a number of columns.
fn fill(text: &str, columns: usize) -> String {
    format!("{text}{}", " ".repeat(columns.saturating_sub(width(text))))
}

/// Cuts the end of a text that is too long.
fn shorten(text: &str, room: usize) -> String {
    cut(text.chars(), room).into_iter().collect()
}

/// Cuts the start, because the end of a path says more.
fn shorten_start(text: &str, room: usize) -> String {
    cut(text.chars().rev(), room).into_iter().rev().collect()
}

/// Cuts the middle of a path: the start says which part it is, and the last step which value.
fn shorten_middle(text: &str, room: usize) -> String {
    const DOTS: &str = "...";
    const SHORTEST_START: usize = 8;
    if width(text) <= room {
        return text.to_string();
    }
    let last = if text.ends_with(']') {
        text.rfind('[')
    } else {
        text.rfind('.').map(|dot| dot + 1)
    };
    let last = last.and_then(|start| text.get(start..)).unwrap_or(text);
    let left = room.saturating_sub(DOTS.len() + width(last));
    if left < SHORTEST_START {
        let start = room / 3;
        return format!("{}{}", keep(text, start), shorten_start(text, room - start));
    }
    format!("{}{DOTS}{last}", keep(text, left))
}

/// The first columns of a text.
fn keep(text: &str, room: usize) -> String {
    let mut left = room;
    let fits = |character: &char| {
        left.checked_sub(columns(*character))
            .inspect(|rest| left = *rest)
            .is_some()
    };
    text.chars().take_while(fits).collect()
}

fn cut(characters: impl Iterator<Item = char> + Clone, room: usize) -> Vec<char> {
    if characters.clone().map(columns).sum::<usize>() <= room {
        return characters.collect();
    }
    let mut kept = Vec::new();
    let mut left = room.saturating_sub(3);
    for character in characters {
        let Some(rest) = left.checked_sub(columns(character)) else {
            break;
        };
        left = rest;
        kept.push(character);
    }
    kept.extend(std::iter::repeat_n('.', room.min(3)));
    kept
}

/// The whole answer as JSON, with nothing cut. The names of the fields stay the same in all versions.
pub fn to_json(report: &Report) -> String {
    let mut json = Json::default();
    json.open('{');
    json.place(&report.place);
    json.list("changes", &report.changes, |json, change| json.change(change));
    json.list("skipped", &report.skipped, |json, (commit, reason)| {
        json.open('{');
        json.optional("commit", commit.as_ref().map(|commit| commit.id.as_str()));
        json.text("reason", reason);
        json.close('}');
    });
    json.list("ends_at", &report.ends, |json, commit| json.string(&commit.id));
    json.list("notes", &report.notes, |json, note| json.string(note));
    json.close('}');
    json.text.push('\n');
    json.text
}

#[derive(Default)]
struct Json {
    text: String,
    depth: usize,
    has_item: bool,
}

impl Json {
    fn open(&mut self, mark: char) {
        self.text.push(mark);
        self.depth += 1;
        self.has_item = false;
    }

    fn close(&mut self, mark: char) {
        self.depth = self.depth.saturating_sub(1);
        if self.has_item {
            self.new_line();
        }
        self.text.push(mark);
        self.has_item = true;
    }

    fn new_line(&mut self) {
        self.text.push('\n');
        self.text.push_str(&GAP.repeat(self.depth));
    }

    fn next(&mut self) {
        if self.has_item {
            self.text.push(',');
        }
        self.new_line();
        self.has_item = true;
    }

    fn key(&mut self, key: &str) {
        self.next();
        self.string(key);
        self.text.push_str(": ");
    }

    fn string(&mut self, text: &str) {
        self.text.push('"');
        for character in text.chars() {
            match character {
                '"' => self.text.push_str("\\\""),
                '\\' => self.text.push_str("\\\\"),
                '\n' => self.text.push_str("\\n"),
                '\t' => self.text.push_str("\\t"),
                '\r' => self.text.push_str("\\r"),
                _ if visible(character.encode_utf8(&mut [0; 4])).chars().count() > 1 => {
                    let _ = write!(self.text, "\\u{:04x}", u32::from(character));
                }
                _ => self.text.push(character),
            }
        }
        self.text.push('"');
    }

    fn text(&mut self, key: &str, text: &str) {
        self.key(key);
        self.string(text);
    }

    fn optional(&mut self, key: &str, text: Option<&str>) {
        self.key(key);
        match text {
            Some(text) => self.string(text),
            None => self.text.push_str("null"),
        }
    }

    fn number(&mut self, key: &str, number: usize) {
        self.key(key);
        let _ = write!(self.text, "{number}");
    }

    fn list<Item>(&mut self, key: &str, items: &[Item], mut add: impl FnMut(&mut Json, &Item)) {
        self.key(key);
        self.open('[');
        for item in items {
            self.next();
            add(self, item);
            self.has_item = true;
        }
        self.close(']');
    }

    fn place(&mut self, place: &Place) {
        self.text("file", &place.file);
        self.optional("document", place.document.as_deref());
        self.text("path", &place.path);
    }

    fn change(&mut self, change: &Change) {
        self.open('{');
        let commit = change.commit.as_ref();
        self.optional("commit", commit.map(|commit| commit.id.as_str()));
        self.optional("author", commit.map(|commit| commit.author.as_str()));
        self.optional("email", commit.map(|commit| commit.email.as_str()));
        self.optional("date", commit.map(|commit| commit.date.as_str()));
        self.optional("subject", commit.map(|commit| commit.subject.as_str()));
        self.text("change", &change.kind.word().replace(' ', "-"));
        self.place(&change.place);
        self.piece("old", change.old.as_ref());
        self.piece("new", change.new.as_ref());
        self.guess("from", change.from.as_ref());
        self.guess("to", change.to.as_ref());
        self.close('}');
    }

    fn piece(&mut self, key: &str, piece: Option<&Piece>) {
        let Some(piece) = piece else {
            return;
        };
        self.key(key);
        self.open('{');
        self.optional("value", piece.value.as_deref());
        self.text("type", &piece.type_name);
        self.text("raw", &piece.raw);
        self.number("values", piece.values);
        self.number("line", piece.line);
        if !piece.lines.is_empty() {
            let lines: Vec<_> = piece.lines.lines().collect();
            self.list("lines", &lines, |json, line| json.string(line));
        }
        self.close('}');
    }

    fn guess(&mut self, key: &str, guess: Option<&Guess>) {
        let Some(guess) = guess else {
            return;
        };
        self.key(key);
        self.open('{');
        self.place(&guess.place);
        let rule = match guess.matching.rule {
            Rule::HalfOfTheValues => "half-of-the-values",
            Rule::OnlyValue => "only-value",
            Rule::AllValues => "all-values",
        };
        self.text("rule", rule);
        self.number("same", guess.matching.same);
        self.number("of", guess.matching.of);
        self.close('}');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_cut_to_their_columns() {
        assert_eq!(shorten("abcdefgh", 8), "abcdefgh");
        assert_eq!(shorten("abcdefghi", 8), "abcde...");
        assert_eq!(shorten_start("services.web.image", 12), "...web.image");
        assert_eq!(width("日本"), 4);
        assert_eq!(shorten("日本日本", 7), "日本...");
        assert_eq!(fill("ä", 3), "ä  ");
    }

    #[test]
    fn a_long_pair_shows_where_it_is_different() {
        let tag = |tag: &str| format!("registry.example.org/a/rather/long/way/to/the/shop/web:{tag}");
        let what = What::pair(tag("1.4.0"), tag("1.5.0"));
        assert_eq!(
            what.shortened(40),
            ("...hop/web:1.4.0".to_string(), Some("...hop/web:1.5.0".to_string()))
        );
        assert_eq!(what.shortened(80), (tag("1.4.0"), Some(tag("1.5.0"))));
        let what = What::pair("a".repeat(90), "b".repeat(90));
        assert_eq!(width(&what.shortened(33).0), 33);
    }

    #[test]
    fn a_long_path_keeps_its_start_and_its_end() {
        let path = "services.currency.environment[OTEL_EXPORTER_OTLP_ENDPOINT=]";
        assert_eq!(
            shorten_middle(path, 48),
            "services.curren...[OTEL_EXPORTER_OTLP_ENDPOINT=]"
        );
        assert_eq!(shorten_middle(path, 30), "services.c...R_OTLP_ENDPOINT=]");
        assert_eq!(
            shorten_middle("spec.template.spec.replicas", 20),
            "spec.temp...replicas"
        );
        assert_eq!(shorten_middle("short", 20), "short");
    }

    #[test]
    fn the_place_before_a_rename_is_worked_out() {
        let place = |file: &str, path: &str| Place {
            file: file.into(),
            document: None,
            path: path.into(),
        };
        let before = |known, new, old| place_before(&place("f", known), &place("f", new), &place("g", old)).path;
        assert_eq!(before("a.web.image", "a.web", "a.app"), "a.app.image");
        assert_eq!(before("image", "", "a.web"), "a.web.image");
        assert_eq!(before("a.web.image", "a.web", ""), "image");
        assert_eq!(before("a", "b", "c"), "a");
    }
}
