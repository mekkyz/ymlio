//! Editing a text of several lines in its place.

use super::engine::Change;
use super::outline::{EntryId, Outline};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::ops::Range;

/// The spaces of one step to the right.
const STEP: usize = 2;
const PAGE: usize = 15;

#[derive(Clone, PartialEq, Eq, Debug)]
struct Line {
    text: String,
    /// Its line break as it is in the file, empty at the end of a file without one.
    ending: &'static str,
}

/// What goes back with one ctrl-z.
struct Step {
    first: usize,
    old: Vec<Line>,
    new_count: usize,
    cursor: (usize, usize),
}

/// Where an edited part stands in the file.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct Place {
    /// The line of the file where it starts, the first one is 0.
    pub(super) first: usize,
    /// How many lines of the file it covers.
    pub(super) covers: usize,
    /// What stands before its first line, such as a key or a dash.
    pub(super) before: String,
    /// What stands behind its last line, such as the rest of a list in brackets.
    pub(super) behind: String,
    /// How far all other lines are moved in.
    pub(super) indentation: usize,
}

pub(super) struct Area {
    lines: Vec<Line>,
    row: usize,
    /// The cursor, counted in letters.
    column: usize,
    steps: Vec<Step>,
    pub(super) place: Place,
    /// The part, `None` for the whole file.
    pub(super) target: Option<Change>,
    /// Somebody was asked already if the text may go.
    pub(super) is_warned: bool,
}

impl Area {
    pub(super) fn new(text: &str, place: Place, target: Option<Change>) -> Area {
        let mut lines = lines_of(text);
        if lines.is_empty() {
            lines.push(Line {
                text: String::new(),
                ending: "\n",
            });
        }
        Area {
            lines,
            row: 0,
            column: 0,
            steps: Vec::new(),
            place,
            target,
            is_warned: false,
        }
    }

    pub(super) fn text(&self) -> String {
        let pieces = self.lines.iter().flat_map(|line| [line.text.as_str(), line.ending]);
        pieces.collect()
    }

    pub(super) fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub(super) fn line(&self, row: usize) -> &str {
        self.lines.get(row).map_or("", |line| &line.text)
    }

    pub(super) fn row(&self) -> usize {
        self.row
    }

    /// The text of the line of the cursor up to the cursor.
    pub(super) fn before_cursor(&self) -> &str {
        self.line(self.row).get(..self.byte()).unwrap_or_default()
    }

    pub(super) fn is_changed(&self) -> bool {
        !self.steps.is_empty()
    }

    /// Puts the cursor at the end of a line.
    pub(super) fn go_to(&mut self, row: usize) {
        self.row = row.min(self.lines.len().saturating_sub(1));
        self.column = self.letters(self.row);
    }

    pub(super) fn scroll(&mut self, by: isize) {
        self.row = self
            .row
            .saturating_add_signed(by)
            .min(self.lines.len().saturating_sub(1));
        self.column = self.column.min(self.letters(self.row));
    }

    fn letters(&self, row: usize) -> usize {
        self.line(row).chars().count()
    }

    /// The place of the cursor in its line in bytes.
    fn byte(&self) -> usize {
        let line = self.line(self.row);
        line.char_indices().nth(self.column).map_or(line.len(), |(at, _)| at)
    }

    /// Every change of the text goes through here, so that it can go back.
    fn replace(&mut self, rows: Range<usize>, new: Vec<Line>, cursor: (usize, usize)) {
        const MOST_STEPS: usize = 1000;
        let new_count = new.len();
        let first = rows.start;
        let old: Vec<Line> = self.lines.splice(rows, new).collect();
        self.steps.push(Step {
            first,
            old,
            new_count,
            cursor: (self.row, self.column),
        });
        if self.steps.len() > MOST_STEPS {
            self.steps.remove(0);
        }
        (self.row, self.column) = cursor;
        self.is_warned = false;
    }

    fn undo(&mut self) -> bool {
        let Some(step) = self.steps.pop() else { return false };
        self.lines.splice(step.first..step.first + step.new_count, step.old);
        (self.row, self.column) = step.cursor;
        true
    }

    /// Puts a text in, which can have several lines.
    pub(super) fn insert(&mut self, text: &str) {
        let Some(line) = self.lines.get(self.row).cloned() else {
            return;
        };
        let (before, behind) = line.text.split_at_checked(self.byte()).unwrap_or((&line.text, ""));
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let pieces: Vec<&str> = text.split('\n').collect();
        let last = pieces.len() - 1;
        // a new line break is like the one that is there
        let usual = if line.ending.is_empty() {
            self.lines.first().map_or("\n", |line| line.ending)
        } else {
            line.ending
        };
        let usual = if usual.is_empty() { "\n" } else { usual };
        let mut column = 0;
        let new: Vec<Line> = pieces
            .iter()
            .enumerate()
            .map(|(number, piece)| {
                let start = if number == 0 { before } else { "" };
                let mut text = format!("{start}{piece}");
                column = text.chars().count();
                let is_last = number == last;
                if is_last {
                    text.push_str(behind);
                }
                Line {
                    text,
                    ending: if is_last { line.ending } else { usual },
                }
            })
            .collect();
        self.replace(self.row..self.row + 1, new, (self.row + last, column));
    }

    fn set_line(&mut self, text: String, column: usize) {
        let ending = self.lines.get(self.row).map_or("\n", |line| line.ending);
        self.replace(self.row..self.row + 1, vec![Line { text, ending }], (self.row, column));
    }

    /// Joins a line with the one below it.
    fn join(&mut self, row: usize) {
        let (Some(line), Some(below)) = (self.lines.get(row), self.lines.get(row + 1)) else {
            return;
        };
        let column = line.text.chars().count();
        let joined = Line {
            text: format!("{}{}", line.text, below.text),
            ending: below.ending,
        };
        self.replace(row..row + 2, vec![joined], (row, column));
    }

    fn spaces(&self) -> usize {
        let line = self.line(self.row);
        line.len() - line.trim_start_matches(' ').len()
    }

    /// A new line starts where the one above starts, or one step further behind a key.
    fn break_line(&mut self) {
        let before = self.before_cursor().trim_end();
        let goes_in = before.ends_with(':') && !before.trim_start().starts_with('#');
        let spaces = self.spaces().min(self.column) + if goes_in { STEP } else { 0 };
        let (start, behind) = self.line(self.row).split_at_checked(self.byte()).unwrap_or_default();
        let trimmed = behind.trim_start_matches(' ').len();
        let text = format!("{start}{}", behind.get(behind.len() - trimmed..).unwrap_or_default());
        let column = self.column;
        if trimmed < behind.len() {
            self.set_line(text, column);
        }
        self.insert(&format!("\n{}", " ".repeat(spaces)));
    }

    /// Does what a key means here. True if the text is another one now.
    pub(super) fn press(&mut self, key: &KeyEvent) -> bool {
        let has_ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let has_alt = key.modifiers.contains(KeyModifiers::ALT);
        let (last_row, letters) = (self.lines.len().saturating_sub(1), self.letters(self.row));
        let before = self.steps.len();
        match key.code {
            KeyCode::Char('z') if has_ctrl => return self.undo(),
            KeyCode::Char('k') if has_ctrl && last_row > 0 => {
                let row = self.row.min(last_row - 1);
                self.replace(self.row..self.row + 1, Vec::new(), (row, 0));
                self.column = self.spaces();
            }
            KeyCode::Char('k') if has_ctrl => self.set_line(String::new(), 0),
            KeyCode::Char('a') if has_ctrl => self.column = 0,
            KeyCode::Char('e') if has_ctrl => self.column = letters,
            KeyCode::Char(letter) if has_ctrl == has_alt => self.insert(letter.encode_utf8(&mut [0; 4])),
            KeyCode::Tab => self.insert(&" ".repeat(STEP)),
            KeyCode::BackTab => {
                let count = self.spaces().min(STEP);
                if count > 0 {
                    let text = self.line(self.row).get(count..).unwrap_or_default().to_string();
                    self.set_line(text, self.column.saturating_sub(count));
                }
            }
            KeyCode::Enter => self.break_line(),
            KeyCode::Backspace if self.column > 0 => self.remove_letter(self.column - 1),
            KeyCode::Backspace if self.row > 0 => self.join(self.row - 1),
            KeyCode::Delete if self.column < letters => self.remove_letter(self.column),
            KeyCode::Delete => self.join(self.row),
            KeyCode::Up => self.scroll(-1),
            KeyCode::Down => self.scroll(1),
            KeyCode::PageUp => self.scroll(-isize::try_from(PAGE).unwrap_or(1)),
            KeyCode::PageDown => self.scroll(isize::try_from(PAGE).unwrap_or(1)),
            KeyCode::Left if self.column > 0 => self.column -= 1,
            KeyCode::Left if self.row > 0 => self.go_to(self.row - 1),
            KeyCode::Right if self.column < letters => self.column += 1,
            KeyCode::Right if self.row < last_row => (self.row, self.column) = (self.row + 1, 0),
            // the first time to the first letter, then to the start of the line
            KeyCode::Home => self.column = if self.column == self.spaces() { 0 } else { self.spaces() },
            KeyCode::End => self.column = letters,
            _ => {}
        }
        self.steps.len() > before
    }

    fn remove_letter(&mut self, column: usize) {
        let letters = self.line(self.row).chars().enumerate();
        let text = letters
            .filter(|(number, _)| *number != column)
            .map(|(_, letter)| letter)
            .collect();
        self.set_line(text, column);
    }
}

fn lines_of(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find(['\n', '\r']).unwrap_or(rest.len());
        let (line, behind) = rest.split_at_checked(end).unwrap_or((rest, ""));
        let ending = ["\r\n", "\n", "\r"]
            .into_iter()
            .find(|ending| behind.starts_with(ending));
        let ending = ending.unwrap_or("");
        lines.push(Line {
            text: line.into(),
            ending,
        });
        rest = behind.get(ending.len()..).unwrap_or_default();
    }
    lines
}

/// Finds the lines of the file that an edited part came from.
pub(super) fn find_place(outline: &Outline, id: EntryId, part: &str) -> Place {
    let entry = outline.entry(id);
    let (first, last) = outline.lines_of(id);
    let lines = lines_of(part);
    if let [only] = lines.as_slice()
        && let Some(place) = place_in_line(outline, entry.outer_start, &only.text)
    {
        return place;
    }
    // comments above the value belong to a part that has nothing beside its first line
    let is_above = |line: &&Line| line.text.trim().is_empty() || line.text.starts_with('#');
    let above = lines.iter().take_while(is_above).count();
    let value = outline.line_of(entry.outer_start);
    let starts = [value.checked_sub(above), Some(first), Some(first + 1)];
    let found = starts
        .into_iter()
        .flatten()
        .find(|start| is_at(outline, *start, &lines));
    let Some(start) = found else {
        let first_line = outline.line(first);
        let spaces = first_line.len() - first_line.trim_start().len();
        return Place {
            first: first + 1,
            covers: last - first,
            before: " ".repeat(spaces + STEP),
            behind: String::new(),
            indentation: spaces + STEP,
        };
    };
    let before = |number: usize| {
        let (whole, part) = (outline.line(start + number), lines.get(number)?);
        let text = part.text.trim_end();
        let before = whole.trim_end().strip_suffix(text)?;
        (!text.is_empty()).then_some(before)
    };
    let others = (1..lines.len()).filter_map(before).map(str::len);
    let first_line = before(0).unwrap_or_default();
    Place {
        first: start,
        covers: lines.len(),
        before: first_line.into(),
        behind: String::new(),
        indentation: others.min().unwrap_or(first_line.len()),
    }
}

/// The place of a part that is on one line, with what stands around it there.
fn place_in_line(outline: &Outline, start: usize, part: &str) -> Option<Place> {
    let line = outline.line_of(start);
    let (before, rest) = outline.line(line).split_at_checked(start - outline.line_start(line))?;
    let behind = rest.strip_prefix(part)?;
    let indentation = before.len() - before.trim_start_matches(' ').len();
    Some(Place {
        first: line,
        covers: 1,
        before: before.into(),
        behind: behind.into(),
        indentation,
    })
}

/// True if a part stands at these lines of the file. Very few of its lines may be written in another way, such as the mark
/// of a text at the end of a file without a line break.
fn is_at(outline: &Outline, start: usize, lines: &[Line]) -> bool {
    let others = lines.iter().enumerate().filter(|(number, line)| {
        let (whole, part) = (outline.line(start + number).trim_end(), line.text.trim_end());
        match whole.strip_suffix(part) {
            Some(before) => *number > 0 && !before.trim_start_matches([' ', '\t']).is_empty(),
            None => true,
        }
    });
    others.count() <= lines.len() / 10 && !lines.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ymlio_core::parse;

    fn area(text: &str, row: usize) -> Area {
        let mut area = Area::new(text, Place::default(), None);
        area.go_to(row);
        area
    }

    fn press(area: &mut Area, keys: &[KeyCode]) {
        for code in keys {
            area.press(&KeyEvent::new(*code, KeyModifiers::NONE));
        }
    }

    fn press_ctrl(area: &mut Area, letter: char) {
        area.press(&KeyEvent::new(KeyCode::Char(letter), KeyModifiers::CONTROL));
    }

    #[test]
    fn a_text_that_nobody_touches_stays_byte_for_byte() {
        for text in ["", "a", "a\n", "a\r\nb\n\r\nc", "\n\n", "a\rb\r"] {
            let area = Area::new(text, Place::default(), None);
            let expected = if text.is_empty() { "\n" } else { text };
            assert_eq!(area.text(), expected);
        }
    }

    #[test]
    fn every_key_changes_the_text_and_goes_back() {
        use KeyCode::{BackTab, Backspace, Char, Delete, Down, End, Enter, Home, Left, Right, Tab, Up};
        let text = "a:\n  b: 1\r\n  c: 2";
        for (row, keys, expected) in [
            (0, vec![Enter, Char('x')], "a:\n  x\n  b: 1\r\n  c: 2"),
            (1, vec![Enter, Char('x')], "a:\n  b: 1\r\n  x\r\n  c: 2"),
            (2, vec![Enter, Char('x')], "a:\n  b: 1\r\n  c: 2\n  x"),
            (1, vec![Home, Enter], "a:\n  \r\n  b: 1\r\n  c: 2"),
            (1, vec![Left, Left, Enter], "a:\n  b:\r\n    1\r\n  c: 2"),
            (1, vec![Tab], "a:\n  b: 1  \r\n  c: 2"),
            (1, vec![Home, Tab], "a:\n    b: 1\r\n  c: 2"),
            (1, vec![BackTab], "a:\nb: 1\r\n  c: 2"),
            (1, vec![Backspace, Char('ä')], "a:\n  b: ä\r\n  c: 2"),
            (1, vec![Home, Home, Backspace], "a:  b: 1\r\n  c: 2"),
            (1, vec![Delete], "a:\n  b: 1  c: 2"),
            (1, vec![Home, Delete], "a:\n  : 1\r\n  c: 2"),
            (0, vec![Right, Delete], "a:\n b: 1\r\n  c: 2"),
            (2, vec![Home, Home, Left, Char('0')], "a:\n  b: 10\r\n  c: 2"),
            (2, vec![Up, Char('0'), Down, End, Char('0')], "a:\n  b: 10\r\n  c: 20"),
        ] {
            let mut area = area(text, row);
            press(&mut area, &keys);
            assert_eq!(area.text(), expected, "{keys:?}");
            while area.is_changed() {
                press_ctrl(&mut area, 'z');
            }
            assert_eq!(area.text(), text, "{keys:?}");
        }
    }

    #[test]
    fn ctrl_k_removes_a_line() {
        let mut area = area("a\n  b\nc\n", 1);
        press_ctrl(&mut area, 'k');
        assert_eq!((area.text().as_str(), area.row()), ("a\nc\n", 1));
        press_ctrl(&mut area, 'k');
        press_ctrl(&mut area, 'k');
        assert_eq!((area.text().as_str(), area.row()), ("\n", 0));
    }

    #[test]
    fn several_lines_can_be_pasted() {
        let mut area = area("a: 1\nb: 2\n", 0);
        press(&mut area, &[KeyCode::Left]);
        area.insert("x\r\ny\nz");
        assert_eq!((area.text().as_str(), area.row()), ("a: x\ny\nz1\nb: 2\n", 2));
        assert_eq!(area.before_cursor(), "z");
        press_ctrl(&mut area, 'z');
        assert_eq!(area.text(), "a: 1\nb: 2\n");
    }

    #[test]
    fn a_part_is_found_in_its_file() {
        let text = "a: # beside\n  # above\n  b: 1\nc:\n  - d: 1\n    e: |\n      x\n\n# g\ng: &x [1, 2]\n";
        let tree = parse(text);
        let outline = Outline::new(&tree);
        for (path, first, covers, before, behind, indentation) in [
            ("", 0, 10, "", "", 0),
            ("a", 0, 3, "a: ", "", 2),
            ("a.b", 2, 1, "  b: ", "", 2),
            ("c", 4, 3, "  ", "", 2),
            ("c[0]", 4, 3, "  - ", "", 4),
            ("c[0].e", 5, 2, "    e: ", "", 4),
            ("g", 9, 1, "g: ", "", 0),
            ("g[0]", 9, 1, "g: &x [", ", 2]", 0),
        ] {
            let id = outline.find(0, &path.parse().unwrap()).unwrap();
            let part = tree.edit_text(0, &path.parse().unwrap()).unwrap();
            let place = find_place(&outline, id, &part);
            let expected = Place {
                first,
                covers,
                before: before.into(),
                behind: behind.into(),
                indentation,
            };
            assert_eq!(place, expected, "{path}: {part:?}");
        }
    }
}
