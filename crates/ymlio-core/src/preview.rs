//! A line diff for people, with the changed words marked.

use crate::find::plural;
use crate::lines::lines;
use crate::sequence::{Change, changes, common};
use crate::text::visible;
use std::ops::Range;

/// The side of a diff that has a line.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    /// Both texts.
    Same,
    /// Only the old text.
    Old,
    /// Only the new text.
    New,
}

/// A piece of a line.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Piece<'text> {
    /// The raw text. Use [`visible`] before printing it.
    pub text: &'text str,
    /// True if it differs from the matching line on the other side.
    pub is_changed: bool,
}

/// A line of a diff.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Row<'text> {
    /// Which side has the line.
    pub side: Side,
    /// The line number in the old text, counted from 1.
    pub old_line: Option<usize>,
    /// The line number in the new text, counted from 1.
    pub new_line: Option<usize>,
    /// The line without its line break. Only a changed line has changed pieces.
    pub pieces: Vec<Piece<'text>>,
    /// The line break, empty if the text ends without one.
    pub line_break: &'text str,
    /// Only the line break differs.
    pub is_break_changed: bool,
}

/// Changed lines with some context.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Hunk<'text> {
    /// Old lines come before new ones.
    pub rows: Vec<Row<'text>>,
    /// The range in the old text, counted from 0.
    pub old: Range<usize>,
    /// The range in the new text, counted from 0.
    pub new: Range<usize>,
}

/// The difference between two texts.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Preview<'text> {
    /// Empty if nothing changed.
    pub hunks: Vec<Hunk<'text>>,
    /// The number of changed lines.
    pub changed: usize,
    /// The number of new lines.
    pub added: usize,
    /// The number of removed lines.
    pub removed: usize,
    /// The number of lines that are the same.
    pub same: usize,
}

impl<'text> Preview<'text> {
    /// Compares two texts and shows `around` unchanged lines next to each change.
    pub fn new(old: &'text str, new: &'text str, around: usize) -> Preview<'text> {
        let [old, new] = [old, new].map(|text| lines(text).collect::<Vec<_>>());
        let changes = moved_changes(&old, &new);
        let mut preview = Preview {
            same: old.len() - changes.iter().map(|change| change.old.len()).sum::<usize>(),
            ..Preview::default()
        };
        let mut open: Vec<&Change> = Vec::new();
        for change in &changes {
            let is_far = |last: &&Change| change.old.start - last.old.end > around.saturating_mul(2);
            if open.last().is_some_and(is_far) {
                preview.add_hunk(&old, &new, &open, around);
                open.clear();
            }
            open.push(change);
        }
        preview.add_hunk(&old, &new, &open, around);
        preview
    }

    /// A sentence such as "2 lines changed, 1 added, 42 stay exactly as they are".
    pub fn summary(&self) -> String {
        if self.hunks.is_empty() {
            return "nothing changed".into();
        }
        let mut parts: Vec<String> = Vec::new();
        for (count, word) in [
            (self.changed, "changed"),
            (self.added, "added"),
            (self.removed, "removed"),
        ] {
            if count > 0 {
                let is_first = parts.is_empty();
                let count = if is_first {
                    plural(count, "line")
                } else {
                    count.to_string()
                };
                parts.push(format!("{count} {word}"));
            }
        }
        if self.same == 1 {
            parts.push("1 stays exactly as it is".into());
        } else if self.same > 1 {
            parts.push(format!("{} stay exactly as they are", self.same));
        }
        parts.join(", ")
    }

    /// The diff as printed by `diff -u`, with control characters made visible.
    pub fn unified(&self, old_name: &str, new_name: &str) -> String {
        if self.hunks.is_empty() {
            return String::new();
        }
        let mut text = format!("--- {}\n+++ {}\n", visible(old_name), visible(new_name));
        for hunk in &self.hunks {
            text.push_str(&format!("@@ -{} +{} @@\n", numbers(&hunk.old), numbers(&hunk.new)));
            for row in &hunk.rows {
                text.push(match row.side {
                    Side::Same => ' ',
                    Side::Old => '-',
                    Side::New => '+',
                });
                for piece in &row.pieces {
                    text.push_str(&visible(piece.text));
                }
                if row.is_break_changed && row.line_break.starts_with('\r') {
                    text.push_str("\\r");
                }
                text.push('\n');
                if row.line_break.is_empty() {
                    text.push_str("\\ No newline at end of file\n");
                }
            }
        }
        text
    }

    fn add_hunk(&mut self, old: &[&'text str], new: &[&'text str], changes: &[&Change], around: usize) {
        let (Some(first), Some(last)) = (changes.first(), changes.last()) else {
            return;
        };
        let before = around.min(first.old.start);
        let behind = around.min(old.len() - last.old.end);
        let mut hunk = Hunk {
            rows: Vec::new(),
            old: first.old.start - before..last.old.end + behind,
            new: first.new.start - before..last.new.end + behind,
        };
        let (mut old_line, mut new_line) = (hunk.old.start, hunk.new.start);
        let add_same = |hunk: &mut Hunk<'text>, end: usize, old_line: &mut usize, new_line: &mut usize| {
            for line in old.get(*old_line..end).unwrap_or_default() {
                *old_line += 1;
                *new_line += 1;
                hunk.rows.push(row(Side::Same, line, Some(*old_line), Some(*new_line)));
            }
        };
        for change in changes {
            add_same(&mut hunk, change.old.start, &mut old_line, &mut new_line);
            let number = |start: usize| move |(place, line)| (start + place + 1, line);
            let mut old_rows: Vec<_> = in_range(old, &change.old)
                .iter()
                .enumerate()
                .map(number(change.old.start))
                .map(|(number, line)| row(Side::Old, line, Some(number), None))
                .collect();
            let mut new_rows: Vec<_> = in_range(new, &change.new)
                .iter()
                .enumerate()
                .map(number(change.new.start))
                .map(|(number, line)| row(Side::New, line, None, Some(number)))
                .collect();
            let partners = partners(in_range(old, &change.old), in_range(new, &change.new));
            self.changed += partners.len();
            self.removed += change.old.len() - partners.len();
            self.added += change.new.len() - partners.len();
            for (one, two) in partners {
                if let (Some(one), Some(two)) = (old_rows.get_mut(one), new_rows.get_mut(two)) {
                    mark(one, two);
                }
            }
            hunk.rows.append(&mut old_rows);
            hunk.rows.append(&mut new_rows);
            (old_line, new_line) = (change.old.end, change.new.end);
        }
        let end = hunk.old.end;
        add_same(&mut hunk, end, &mut old_line, &mut new_line);
        self.hunks.push(hunk);
    }
}

fn in_range<'list, 'text>(all: &'list [&'text str], range: &Range<usize>) -> &'list [&'text str] {
    all.get(range.clone()).unwrap_or_default()
}

/// A range in the notation of `diff -u`.
fn numbers(range: &Range<usize>) -> String {
    format!("{},{}", range.start + usize::from(!range.is_empty()), range.len())
}

fn row<'text>(side: Side, line: &'text str, old_line: Option<usize>, new_line: Option<usize>) -> Row<'text> {
    let text = line.trim_end_matches(['\n', '\r']);
    let piece = Piece {
        text,
        is_changed: false,
    };
    Row {
        side,
        old_line,
        new_line,
        pieces: if text.is_empty() { Vec::new() } else { vec![piece] },
        line_break: line.get(text.len()..).unwrap_or_default(),
        is_break_changed: false,
    }
}

fn moved_changes(old: &[&str], new: &[&str]) -> Vec<Change> {
    let mut changes = changes(old, new);
    let starts: Vec<_> = changes
        .iter()
        .skip(1)
        .map(|change| change.old.start)
        .chain([old.len()])
        .collect();
    let mut end = 0;
    for (change, next) in changes.iter_mut().zip(starts) {
        let (before, behind) = (change.old.start - end, next - change.old.end);
        match (change.old.is_empty(), change.new.is_empty()) {
            (true, false) => slide(new, &mut change.new, &mut change.old, before, behind),
            (false, true) => slide(old, &mut change.old, &mut change.new, before, behind),
            _ => {}
        }
        end = change.old.end;
    }
    changes
}

/// Moves a run of repeated lines to the least indented key, keeping comments with the line below.
fn slide(lines: &[&str], moving: &mut Range<usize>, other: &mut Range<usize>, before: usize, behind: usize) {
    let rank = |range: &Range<usize>| {
        let line = |place: usize| lines.get(place).map(|line| line.trim()).unwrap_or_default();
        let first = lines.get(range.start).copied().unwrap_or_default();
        let indentation = if line(range.start).is_empty() {
            usize::MAX
        } else {
            first.len() - first.trim_start().len()
        };
        (indentation, line(range.end - 1).starts_with('#'))
    };
    let is_same = |one: usize, two: usize| lines.get(one) == lines.get(two);
    let up = (0..before)
        .take_while(|step| is_same(moving.start - step - 1, moving.end - step - 1))
        .count();
    let down = (0..behind)
        .take_while(|step| is_same(moving.start + step, moving.end + step))
        .count();
    let (first, other_first, length) = (moving.start - up, other.start - up, moving.len());
    let candidates = (0..=up + down).rev().map(|step| first + step..first + step + length);
    if let Some(best) = candidates.min_by_key(rank) {
        let start = other_first + (best.start - first);
        *other = start..start;
        *moving = best;
    }
}

/// Matches old and new lines with the same key or mostly the same text.
fn partners(old: &[&str], new: &[&str]) -> Vec<(usize, usize)> {
    let keys = |lines: &[&'_ str]| lines.iter().map(|line| key(line).to_string()).collect::<Vec<_>>();
    let same = common(&keys(old), &keys(new));
    let mut partners = Vec::new();
    let (mut old_start, mut new_start) = (0, 0);
    for (old_end, new_end) in same.into_iter().chain([(old.len(), new.len())]) {
        if old_end - old_start == new_end - new_start {
            let between = (old_start..old_end).zip(new_start..new_end);
            partners.extend(between.filter(|(one, two)| match (old.get(*one), new.get(*two)) {
                (Some(one), Some(two)) => is_alike(one, two) || is_renamed(one, two),
                _ => false,
            }));
        }
        if old_end < old.len() {
            partners.push((old_end, new_end));
        }
        (old_start, new_start) = (old_end + 1, new_end + 1);
    }
    partners
}

/// The text before the colon or the `=`, or the whole line.
fn key(line: &str) -> &str {
    let text = line.trim().trim_start_matches("- ");
    let is_name = |key: &&str| !key.is_empty() && !key.contains(['"', '\'', ' ', '<', '(']);
    match text.split_once(": ") {
        Some((key, _)) => key,
        None => match text.split_once('=').map(|(key, _)| key.trim_end()).filter(is_name) {
            Some(key) => key,
            None => text.strip_suffix(':').unwrap_or(text),
        },
    }
}

/// True if only the key differs.
fn is_renamed(one: &str, two: &str) -> bool {
    let around = |line: &'_ str| {
        let (before, behind) = line.split_once(key(line))?;
        behind
            .starts_with(':')
            .then(|| (before.to_string(), behind.to_string()))
    };
    around(one).is_some_and(|one| around(two) == Some(one))
}

/// Runs of letters and digits, runs of blanks, and every other character alone.
fn words(line: &str) -> Vec<&str> {
    #[derive(PartialEq)]
    enum Class {
        Word,
        Blank,
        Other,
    }
    let class = |letter: char| match letter {
        '_' => Class::Word,
        _ if letter.is_alphanumeric() => Class::Word,
        _ if letter.is_whitespace() => Class::Blank,
        _ => Class::Other,
    };
    let mut words = Vec::new();
    let mut rest = line;
    while let Some(first) = rest.chars().next() {
        let kind = class(first);
        let end = match kind {
            Class::Other => first.len_utf8(),
            _ => rest.find(|letter| class(letter) != kind).unwrap_or(rest.len()),
        };
        let (word, after) = rest.split_at(end);
        words.push(word);
        rest = after;
    }
    words
}

fn is_alike(old: &str, new: &str) -> bool {
    let (old, new) = (words(old.trim()), words(new.trim()));
    let length = |words: &[&str]| words.iter().map(|word| word.trim().len()).sum::<usize>();
    let same: usize = common(&old, &new)
        .iter()
        .filter_map(|(place, _)| old.get(*place))
        .map(|word| word.trim().len())
        .sum();
    same * 2 >= length(&old).max(length(&new))
}

fn mark<'text>(old: &mut Row<'text>, new: &mut Row<'text>) {
    let text = |row: &Row<'text>| row.pieces.first().map(|piece| piece.text).unwrap_or_default();
    let (old_text, new_text) = (text(old), text(new));
    if old_text == new_text {
        (old.is_break_changed, new.is_break_changed) = (true, true);
        return;
    }
    let (old_words, new_words) = (words(old_text), words(new_text));
    let same = common(&old_words, &new_words);
    old.pieces = pieces(old_text, &old_words, same.iter().map(|(place, _)| *place));
    new.pieces = pieces(new_text, &new_words, same.iter().map(|(_, place)| *place));
}

fn pieces<'text>(line: &'text str, words: &[&str], same: impl Iterator<Item = usize>) -> Vec<Piece<'text>> {
    let mut is_changed = vec![true; words.len()];
    for place in same {
        if let Some(mark) = is_changed.get_mut(place) {
            *mark = false;
        }
    }
    // a lone dot between two changed numbers would only distract
    let is_small = |place: usize| {
        let is_marked = |place: Option<usize>| place.and_then(|place| is_changed.get(place)) == Some(&true);
        let is_sign = words
            .get(place)
            .is_some_and(|word| word.len() == 1 && !word.trim().is_empty());
        is_sign && is_marked(place.checked_sub(1)) && is_marked(place.checked_add(1))
    };
    let is_changed: Vec<_> = (0..words.len())
        .map(|place| is_changed.get(place) == Some(&true) || is_small(place))
        .collect();
    let mut pieces: Vec<Piece> = Vec::new();
    let (mut start, mut at) = (0, 0);
    for (place, word) in words.iter().enumerate() {
        at += word.len();
        let mark = is_changed.get(place).copied().unwrap_or(false);
        if is_changed.get(place + 1) != Some(&mark) {
            pieces.push(Piece {
                text: line.get(start..at).unwrap_or_default(),
                is_changed: mark,
            });
            start = at;
        }
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sequence::tests::Numbers;

    fn unified(old: &str, new: &str) -> String {
        Preview::new(old, new, 1).unified("a", "b")
    }

    /// Changed words are in angle brackets.
    fn marked(old: &str, new: &str) -> Vec<String> {
        let show = |row: &Row| {
            let sign = match row.side {
                Side::Same => " ",
                Side::Old => "-",
                Side::New => "+",
            };
            let pieces = row.pieces.iter().map(|piece| match piece.is_changed {
                true => format!("<{}>", piece.text),
                false => piece.text.to_string(),
            });
            [sign.to_string()].into_iter().chain(pieces).collect::<String>()
        };
        let preview = Preview::new(old, new, 0);
        preview.hunks.iter().flat_map(|hunk| &hunk.rows).map(show).collect()
    }

    fn rebuild(old: &str, preview: &Preview) -> String {
        let old_lines = lines(old).collect::<Vec<_>>();
        let (mut text, mut at) = (String::new(), 0);
        let add = |text: &mut String, row: &Row| {
            row.pieces.iter().for_each(|piece| text.push_str(piece.text));
            text.push_str(row.line_break);
        };
        for hunk in &preview.hunks {
            text.extend(old_lines[at..hunk.old.start].iter().copied());
            assert_eq!(lines(&text).count(), hunk.new.start);
            let mut old_part = String::new();
            for row in &hunk.rows {
                if row.side != Side::New {
                    add(&mut old_part, row);
                }
                if row.side != Side::Old {
                    add(&mut text, row);
                }
            }
            assert_eq!(old_part, old_lines[hunk.old.clone()].concat());
            assert_eq!(lines(&text).count(), hunk.new.end);
            at = hunk.old.end;
        }
        text.extend(old_lines[at..].iter().copied());
        text
    }

    #[test]
    fn only_the_changed_words_are_marked() {
        for (old, new, expected) in [
            ("a: 1\n", "a: 2\n", vec!["-a: <1>", "+a: <2>"]),
            (
                "image: web:1.27.3 # x\n",
                "image: web:2.28.4 # x\n",
                vec!["-image: web:<1.27.3> # x", "+image: web:<2.28.4> # x"],
            ),
            ("v: 3.9\n", "v: \"3.10\"\n", vec!["-v: 3.<9>", "+v: <\">3.<10\">"]),
            ("  a: 1\n", "    a: 1\n", vec!["-<  >a: 1", "+<    >a: 1"]),
            ("a: x\n", "a: x y\n", vec!["-a: x", "+a: x< y>"]),
            ("- one\n", "- something else\n", vec!["-- one", "+- something else"]),
            ("a: 1\nb: 2\n", "b: 3\n", vec!["-a: 1", "-b: <2>", "+b: <3>"]),
            ("größe: 1\n", "größe: 12\n", vec!["-größe: <1>", "+größe: <12>"]),
        ] {
            assert_eq!(marked(old, new), expected);
        }
    }

    #[test]
    fn new_lines_start_with_their_key() {
        let (one, two) = ("a:\n  x: 1\n  y: 2\n", "b:\n  x: 1\n  y: 2\n");
        let both = format!("{one}{two}");
        assert_eq!(marked(one, &both), ["+b:", "+  x: 1", "+  y: 2"]);
        assert_eq!(marked(&both, one), ["-b:", "-  x: 1", "-  y: 2"]);
        let entry = |name: &str| format!("# about\n{name}: 1\n");
        let (old, new) = (entry("c"), entry("b") + &entry("c"));
        assert_eq!(marked(&old, &new), ["+# about", "+b: 1"]);
        let (old, new) = ("a: 1\n\nc: 1\n", "a: 1\n\nb: 1\n\nc: 1\n");
        assert_eq!(marked(old, new), ["+b: 1", "+"]);
    }

    #[test]
    fn a_preview_looks_like_a_unified_difference() {
        let old = "1\n2\n3\n4\n5\n6\n7\n8\n";
        assert_eq!(
            unified(old, "1\ntwo\n3\n4\n5\n6\n7\n8\n9"),
            "--- a\n+++ b\n@@ -1,3 +1,3 @@\n 1\n-2\n+two\n 3\n@@ -8,1 +8,2 @@\n 8\n+9\n\\ No newline at end of file\n"
        );
        assert_eq!(unified("", "a\n"), "--- a\n+++ b\n@@ -0,0 +1,1 @@\n+a\n");
        assert_eq!(
            unified("a", "a\n"),
            "--- a\n+++ b\n@@ -1,1 +1,1 @@\n-a\n\\ No newline at end of file\n+a\n"
        );
        assert_eq!(
            unified("a\r\nb\r\n", "a\nb\r\n"),
            "--- a\n+++ b\n@@ -1,2 +1,2 @@\n-a\\r\n+a\n b\n"
        );
        assert_eq!(
            unified("a: \x1b[31m\n", "a: 1\n"),
            "--- a\n+++ b\n@@ -1,1 +1,1 @@\n-a: \\x1b[31m\n+a: 1\n"
        );
        assert_eq!(unified(old, old), "");
    }

    #[test]
    fn the_summary_counts_lines() {
        let summary = |old, new| Preview::new(old, new, 3).summary();
        assert_eq!(
            summary("a: 1\nb: 1\nc: 1\nd: 1\n", "a: 2\nb: 2\nc: 1\nd: 1\ne: 1\n"),
            "2 lines changed, 1 added, 2 stay exactly as they are"
        );
        assert_eq!(
            summary("a: 1\nb: 1\n", "b: 1\n"),
            "1 line removed, 1 stays exactly as it is"
        );
        assert_eq!(summary("a\n", "a\n"), "nothing changed");
        assert_eq!(summary("", "a\n"), "1 line added");
    }

    #[test]
    fn the_new_text_can_be_made_from_every_preview() {
        let mut numbers = Numbers(7);
        let parts = ["a: 1", "  b: 2", "  b: 3", "- c", "", "# d", "é: \"x y\""];
        let breaks = ["\n", "\n", "\n", "\r\n", "\r"];
        for _ in 0..4000 {
            let mut text = |_| {
                let mut text = String::new();
                for _ in 0..numbers.below(14) {
                    text.push_str(parts[numbers.below(parts.len())]);
                    text.push_str(breaks[numbers.below(breaks.len())]);
                }
                text.push_str(["", "end"][numbers.below(2)]);
                text
            };
            let (old, new) = (text(0), text(1));
            let around = numbers.below(4);
            let preview = Preview::new(&old, &new, around);
            assert_eq!(rebuild(&old, &preview), new, "{old:?}");
            let count = lines(&old).count();
            assert_eq!(preview.same + preview.changed + preview.removed, count);
            assert_eq!(preview.same + preview.changed + preview.added, lines(&new).count());
            assert_eq!(
                preview.same,
                common(&lines(&old).collect::<Vec<_>>(), &lines(&new).collect::<Vec<_>>()).len()
            );
        }
    }

    #[test]
    fn many_changed_lines_are_counted_one_by_one() {
        let text = |key: &str| {
            (0..1500)
                .map(|number| format!("{key}: {number}\nz: 1\n"))
                .collect::<String>()
        };
        let (old, new) = (text("old"), text("new"));
        let expected = "1500 lines changed, 1500 stay exactly as they are";
        assert_eq!(Preview::new(&old, &new, 0).summary(), expected);
    }

    #[test]
    fn a_line_with_only_another_key_is_changed() {
        for (old, new, expected) in [
            ("  db: # x\n", "  database: # x\n", "1 line changed"),
            ("- old: 1\n", "- other: 1\n", "1 line changed"),
            (
                "a: 1\nb: 2\n",
                "a: 1\nlonger: 2\n",
                "1 line changed, 1 stays exactly as it is",
            ),
            ("  a: 1\n", "    other: 1\n", "1 line added, 1 removed"),
            ("a: 1\n", "other: 2\n", "1 line added, 1 removed"),
            ("a\n", "other\n", "1 line added, 1 removed"),
            ("HOST=localhost\n", "HOST=db.internal\n", "1 line changed"),
            ("\turl = https://a.example/x\n", "\turl = b\n", "1 line changed"),
            ("  - PORT=80\n", "  - PORT=https\n", "1 line changed"),
            ("HOST=localhost\n", "PORT=80\n", "1 line added, 1 removed"),
        ] {
            assert_eq!(Preview::new(old, new, 0).summary(), expected, "{old}");
        }
    }
}
