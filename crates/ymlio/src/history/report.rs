//! The answer as a table for people and as JSON for programs.

use super::lines::{Line, compare};
use super::origin::{Match, Rule};
use super::repository::short_id;
use super::walk::{ChangeKind, Piece};
use super::{Change, Commit, Guess, Place, Report};
use crate::output::plural;
use std::fmt::Write as _;
use ymlio_core::text::visible;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout {
    /// The number of columns. Without it, as in a pipe, nothing is cut and each change is on one line.
    pub width: Option<usize>,
    pub has_colour: bool,
    /// Show the lines of each change below it.
    pub has_lines: bool,
    /// In seconds since 1970. With it, recent changes are shown with their time of day.
    pub now: Option<i64>,
}

const RED: &str = "31";
const GREEN: &str = "32";
const YELLOW: &str = "33";
const FAINT: &str = "2";
const BOLD: &str = "1";

/// The columns of the day, of the day with a time, and of the commit.
const DAY: usize = 10;
const TIME: usize = 16;
const ID: usize = 8;
/// Longer names are shown too, but the other lines do not wait for them.
const WIDEST_AUTHOR: usize = 20;
const GAP: &str = "  ";

/// In seconds.
const RECENT: i64 = 7 * 24 * 60 * 60;

/// Wider texts do not push everything else to the right.
const WIDEST_COLUMN: usize = 60;

/// The table for people. Paths, subjects and lines of the file are never cut. Long values are, if there is a width.
pub fn to_text(report: &Report, layout: &Layout) -> String {
    let author = report
        .changes
        .iter()
        .filter_map(|change| change.commit.as_ref())
        .map(|commit| width(&author_of(commit)))
        .max();
    let mut commits = report.changes.iter().filter_map(|change| change.commit.as_deref());
    let table = Table {
        report,
        layout,
        date: if commits.any(|commit| is_recent(commit, layout)) {
            TIME
        } else {
            DAY
        },
        author: author.unwrap_or(0).min(WIDEST_AUTHOR),
    };
    let changes = if report.is_overview && layout.width.is_none() {
        table.overview_for_pipes()
    } else if report.is_overview {
        table.overview()
    } else if report.is_single {
        table.single()
    } else {
        table.grouped()
    };
    if !report.has_other_place {
        return changes;
    }
    format!("{}\n{changes}", table.paint(BOLD, &file_and_path(&report.place)))
}

fn is_recent(commit: &Commit, layout: &Layout) -> bool {
    layout.now.is_some_and(|now| commit.time > now.saturating_sub(RECENT))
}

struct Table<'all> {
    report: &'all Report,
    layout: &'all Layout,
    /// The columns of the date.
    date: usize,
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

    /// Date, commit and author, and how many columns they need.
    fn start(&self, change: &Change) -> (String, usize) {
        let columns = self.below() + ID + GAP.len() + self.author;
        let Some(commit) = &change.commit else {
            // whether it is committed is only known if there is something to compare it with
            let is_known = change.kind != ChangeKind::Present;
            let text = if is_known { "not committed yet" } else { "on the disk" };
            return (self.paint(YELLOW, &fill(text, columns)), columns);
        };
        let date = commit.local.as_deref().unwrap_or(UNKNOWN);
        let is_recent = self.date == TIME && is_recent(commit, self.layout);
        let date = date.get(..if is_recent { TIME } else { DAY }).unwrap_or(date);
        let date = fill(date, self.date);
        let author = fill(&author_of(commit), self.author);
        let columns = columns + width(&author) - self.author;
        let id = self.paint(YELLOW, short_id(&commit.id));
        (format!("{date}{GAP}{id}{GAP}{author}"), columns)
    }

    fn value(&self, change: &Change) -> String {
        let value = change.new.as_ref().filter(|_| !self.report.hides_values);
        value.map(show).unwrap_or_default()
    }

    fn describe(&self, change: &Change) -> What {
        let what = describe(change);
        if !self.report.hides_values || what.has_places {
            return what;
        }
        What::one(String::new())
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
        const LEAST: usize = 10;
        match self.layout.width {
            Some(width) => width.saturating_sub(used).max(LEAST),
            None => usize::MAX,
        }
    }

    fn add_commit(&self, text: &mut String, change: &Change) {
        let ((start, columns), subject) = (self.start(change), subject_of(change));
        if width(&subject) <= self.room(columns + GAP.len()) {
            push_line(text, &format!("{start}{GAP}{subject}"));
        } else {
            push_line(text, &start);
            self.add_subject(text, &subject);
        }
    }

    /// What does not fit on the line of a commit starts below its id.
    fn below(&self) -> usize {
        self.date + GAP.len()
    }

    fn add_subject(&self, text: &mut String, subject: &str) {
        let below = self.below();
        for line in wrap(subject, self.room(below)) {
            push_line(text, &format!("{}{}", " ".repeat(below), self.paint(FAINT, &line)));
        }
    }

    /// Each commit with the values below it that were not changed since then.
    fn overview(&self) -> String {
        const INDENT: usize = 2;
        const SHORTEST_VALUE: usize = 20;
        let room = self.room(INDENT);
        let longest = room.saturating_sub(GAP.len() + SHORTEST_VALUE).min(WIDEST_COLUMN);
        let mut text = String::new();
        for group in self.report.changes.chunk_by(|one, two| one.commit == two.commit) {
            if let Some(first) = group.first() {
                self.add_commit(&mut text, first);
            }
            let paths = group.iter().map(|change| width(&full_path(&change.place)));
            let column = paths.filter(|width| *width <= longest).max().unwrap_or(0);
            for change in group {
                let path = fill(&full_path(&change.place), column);
                let value = self.value(change);
                if width(&value) <= room.saturating_sub(width(&path) + GAP.len()) {
                    push_line(&mut text, &format!("{GAP}{path}{GAP}{value}"));
                } else {
                    push_line(&mut text, &format!("{GAP}{path}"));
                    let indent = " ".repeat(2 * INDENT);
                    push_line(
                        &mut text,
                        &format!("{indent}{}", shorten(&value, self.room(2 * INDENT))),
                    );
                }
                self.add_lines(&mut text, change);
            }
        }
        text
    }

    /// One line for each value, so that other programs can search in it.
    fn overview_for_pipes(&self) -> String {
        let paths = self.report.changes.iter();
        let paths = paths.map(|change| width(&full_path(&change.place)));
        let column = paths.filter(|width| *width <= WIDEST_COLUMN).max().unwrap_or(0);
        let mut text = String::new();
        for change in &self.report.changes {
            let path = fill(&full_path(&change.place), column);
            let value = self.value(change);
            let ((start, _), subject) = (self.start(change), subject_of(change));
            push_line(&mut text, &format!("{start}{GAP}{path}{GAP}{value}{GAP}{subject}"));
            self.add_lines(&mut text, change);
        }
        text
    }

    /// One line for each change of one value, and more lines if something is long.
    fn single(&self) -> String {
        let kind = self.kind_width();
        let mut known = self.report.place.clone();
        let mut rows = Vec::new();
        for change in &self.report.changes {
            let mut what = self.describe(change);
            if change.place != known && change.from.is_none() {
                let path = full_path(&change.place);
                let is_same_file = change.place.file == known.file;
                what.place = Some(if is_same_file {
                    path
                } else {
                    file_and_path(&change.place)
                });
                known = change.place.clone();
            }
            if let Some(from) = &change.from {
                known = place_before(&known, &change.place, &from.place);
            }
            let (start, columns) = self.start(change);
            let start = format!("{start}{GAP}{}{GAP}", self.kind(change.kind, kind));
            rows.push(Row {
                change,
                start,
                room: self.room(columns + GAP.len() + kind + GAP.len()),
                whole: what.on_one_line(),
                what,
                subject: subject_of(change),
            });
        }
        let short = rows.iter().filter(|row| row.fits(0)).map(|row| width(&row.whole));
        let column = short.filter(|width| *width <= WIDEST_COLUMN).max().unwrap_or(0);
        let mut text = String::new();
        for row in rows {
            let Row { start, whole, .. } = &row;
            if row.fits(column) {
                let subject = self.paint(FAINT, &row.subject);
                push_line(&mut text, &format!("{start}{}{GAP}{subject}", fill(whole, column)));
            } else if width(whole) <= row.room {
                push_line(&mut text, &format!("{start}{whole}"));
                self.add_subject(&mut text, &row.subject);
            } else {
                push_line(&mut text, start);
                self.add_below(&mut text, &row.what, self.below());
                self.add_subject(&mut text, &row.subject);
            }
            self.add_reasons(&mut text, row.change, self.below());
            self.add_lines(&mut text, row.change);
        }
        text
    }

    fn grouped(&self) -> String {
        const INDENT: &str = "  ";
        const SHORTEST_VALUE: usize = 20;
        let kind = self.kind_width();
        let used = INDENT.len() + kind + GAP.len();
        let room = self.room(used);
        let longest = room.saturating_sub(GAP.len() + SHORTEST_VALUE).min(WIDEST_COLUMN);
        let mut text = String::new();
        let mut file = &self.report.place.file;
        for group in self.report.changes.chunk_by(|one, two| one.commit == two.commit) {
            if let Some(first) = group.first() {
                self.add_commit(&mut text, first);
            }
            let widths = group.iter().map(|change| width(&full_path(&change.place)));
            let column = widths.filter(|width| *width <= longest).max().unwrap_or(0);
            for change in group {
                if change.place.file != *file {
                    file = &change.place.file;
                    push_line(&mut text, &format!("{INDENT}in {}", clean(file)));
                }
                let start = format!("{INDENT}{}{GAP}", self.kind(change.kind, kind));
                let path = full_path(&change.place);
                let what = self.describe(change);
                let whole = what.on_one_line();
                let asked = self.report.place.path.as_str();
                let is_inner = change.place.path != asked && change.place.path.starts_with(asked);
                let has_place = change.from.is_some() && (change.kind == ChangeKind::Renamed || !is_inner);
                if has_place && width(&whole) <= room {
                    push_line(&mut text, &format!("{start}{whole}"));
                } else if !has_place && column.max(width(&path)) + GAP.len() + width(&whole) <= room {
                    push_line(&mut text, &format!("{start}{}{GAP}{whole}", fill(&path, column)));
                } else {
                    push_line(&mut text, &format!("{start}{path}"));
                    self.add_below(&mut text, &what, used);
                }
                self.add_reasons(&mut text, change, used);
                self.add_lines(&mut text, change);
            }
        }
        text
    }

    fn add_below(&self, text: &mut String, what: &What, indent: usize) {
        let (first, second) = what.shortened(self.room(indent));
        let space = " ".repeat(indent);
        if let Some(place) = &what.place {
            push_line(text, &format!("{space}{place}:"));
        }
        push_line(text, &format!("{space}{first}"));
        if let Some(second) = second {
            let arrow = format!("{:>indent$}", "-> ");
            push_line(text, &format!("{arrow}{second}"));
        }
    }

    fn add_reasons(&self, text: &mut String, change: &Change, indent: usize) {
        let indent = " ".repeat(indent);
        let mut add = |line: &str| push_line(text, &format!("{indent}{line}"));
        if let Some(from) = &change.from {
            add(&format!("guess: {}", reason(&from.matching)));
        }
        if let Some(to) = &change.to {
            add(&format!("went to {}", show_place(to, change)));
            add(&format!("guess: {}", reason(&to.matching)));
        }
    }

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
                Line::Skipped(count) => self.paint(FAINT, &format!(" ... {} the same", plural(count, "line"))),
            };
            push_line(text, &format!("{INDENT}{line}"));
        }
    }
}

/// A change of one value before it is known how wide the columns are.
struct Row<'all> {
    change: &'all Change,
    start: String,
    room: usize,
    what: What,
    /// What happened on one line.
    whole: String,
    subject: String,
}

impl Row<'_> {
    fn fits(&self, column: usize) -> bool {
        let columns = width(&self.whole).max(column) + GAP.len() + width(&self.subject);
        columns <= self.room
    }
}

const UNKNOWN: &str = "unknown";

fn author_of(commit: &Commit) -> String {
    clean(commit.author.as_deref().unwrap_or(UNKNOWN))
}

fn subject_of(change: &Change) -> String {
    let subject = change.commit.as_ref().map(|commit| clean(&commit.subject));
    subject.unwrap_or_default()
}

/// Breaks a text between its words. A word that is too long stays whole.
fn wrap(text: &str, room: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if width(line) + 1 + width(word) <= room => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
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
    /// The place, if it is another one than in the line above.
    place: Option<String>,
    first: String,
    second: Option<String>,
    /// The texts are places, so they are never cut.
    has_places: bool,
}

impl What {
    fn one(text: String) -> What {
        What {
            place: None,
            first: text,
            second: None,
            has_places: false,
        }
    }

    fn pair(old: String, new: String) -> What {
        What {
            second: Some(new),
            ..What::one(old)
        }
    }

    fn of_places(self) -> What {
        What {
            has_places: true,
            ..self
        }
    }

    fn on_one_line(&self) -> String {
        if let Some(place) = self.place.as_ref().filter(|_| self.first.is_empty()) {
            return place.clone();
        }
        let place = self.place.as_ref().map(|place| format!("{place}: "));
        let second = self.second.as_ref().map(|second| format!(" -> {second}"));
        format!(
            "{}{}{}",
            place.unwrap_or_default(),
            self.first,
            second.unwrap_or_default()
        )
    }

    /// Two long texts lose the start that they share, so that the difference is seen.
    fn shortened(&self, room: usize) -> (String, Option<String>) {
        const KEPT: usize = 10;
        if self.has_places {
            return (self.first.clone(), self.second.clone());
        }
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

fn describe(change: &Change) -> What {
    let old = change.old.as_ref().map(show).unwrap_or_default();
    let new = change.new.as_ref().map(show).unwrap_or_default();
    match (&change.from, change.kind) {
        (Some(from), ChangeKind::Renamed) if change.place.path.is_empty() && change.place.document.is_none() => {
            What::pair(clean(&from.place.file), clean(&change.place.file)).of_places()
        }
        (Some(from), ChangeKind::Renamed) => What::pair(full_path(&from.place), full_path(&change.place)).of_places(),
        (Some(from), _) => What::one(format!("from {}", show_place(from, change))).of_places(),
        (None, ChangeKind::Changed) if old == new && change.new.as_ref().is_some_and(is_alias) => {
            What::one(format!("what {new} stands for"))
        }
        (None, ChangeKind::Changed | ChangeKind::Comment) if change.old.is_some() && change.new.is_some() => {
            if old.is_empty() && new.is_empty() {
                return What::one(String::new());
            }
            What::pair(old, new)
        }
        (None, ChangeKind::Comment) if change.new.is_none() => What::one(format!("{old} (removed)")),
        (None, ChangeKind::Removed) => What::one(old),
        _ => What::one(new),
    }
}

fn show_place(guess: &Guess, change: &Change) -> String {
    if guess.place.file == change.place.file {
        full_path(&guess.place)
    } else {
        file_and_path(&guess.place)
    }
}

/// A place as somebody types it after `ymlio log`.
fn file_and_path(place: &Place) -> String {
    let file = clean(&place.file);
    if place.path.is_empty() && place.document.is_none() {
        file
    } else {
        format!("{file} {}", full_path(place))
    }
}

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

fn is_alias(piece: &Piece) -> bool {
    piece.type_name == "alias"
}

fn show(piece: &Piece) -> String {
    if piece.is_hidden {
        return String::new();
    }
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

/// Text that cannot change the terminal, on one line.
fn clean(text: &str) -> String {
    visible(text).replace(['\n', '\t'], " ")
}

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

fn fill(text: &str, columns: usize) -> String {
    format!("{text}{}", " ".repeat(columns.saturating_sub(width(text))))
}

fn shorten(text: &str, room: usize) -> String {
    const DOTS: &str = "...";
    if width(text) <= room {
        return text.to_string();
    }
    format!("{}{}", keep(text, room.saturating_sub(DOTS.len())), keep(DOTS, room))
}

fn keep(text: &str, room: usize) -> String {
    let mut left = room;
    let fits = |character: &char| {
        left.checked_sub(columns(*character))
            .inspect(|rest| left = *rest)
            .is_some()
    };
    text.chars().take_while(fits).collect()
}

/// The whole answer as JSON, with nothing cut. The names of the fields stay the same in all versions.
pub fn to_json(report: &Report) -> String {
    let mut json = Json {
        hides_values: report.hides_values,
        ..Json::default()
    };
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
    hides_values: bool,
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
                    for unit in character.encode_utf16(&mut [0; 2]) {
                        let _ = write!(self.text, "\\u{unit:04x}");
                    }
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
        self.optional("author", commit.and_then(|commit| commit.author.as_deref()));
        self.optional("email", commit.and_then(|commit| commit.email.as_deref()));
        self.optional("date", commit.and_then(|commit| commit.date.as_deref()));
        self.optional("committed", commit.and_then(|commit| commit.committed.as_deref()));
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
        if !self.hides_values {
            self.optional("value", piece.value.as_deref());
        }
        self.text("type", &piece.type_name);
        if !self.hides_values {
            self.optional("raw", (!piece.is_hidden).then_some(piece.raw.as_str()));
        }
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
        assert_eq!(shorten("abc", 2), "..");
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
    fn places_are_never_cut() {
        let path = |name: &str| format!("services.{name}.environment[OTEL_EXPORTER_OTLP_ENDPOINT=]");
        let what = What::pair(path("currency"), path("money"));
        assert_ne!(what.shortened(30).0, path("currency"));
        assert_eq!(what.of_places().shortened(30), (path("currency"), Some(path("money"))));
    }

    #[test]
    fn a_long_subject_is_broken_between_its_words() {
        assert_eq!(wrap("one two three", 8), ["one two", "three"]);
        assert_eq!(
            wrap("one https://example.org/a x", 8),
            ["one", "https://example.org/a", "x"]
        );
        assert_eq!(wrap("one two", usize::MAX), ["one two"]);
        assert!(wrap("", 8).is_empty());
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
