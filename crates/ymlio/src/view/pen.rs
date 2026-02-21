//! Drawing letters. This is the one place for control characters, for the width of letters and for cutting.

use ratatui_core::buffer::Buffer;
use ratatui_core::style::Style;
use std::ops::Range;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const TAB: u16 = 4;

/// Control characters and those that turn the direction of a text are shown as a symbol and never sent to the terminal.
pub(super) fn visible(character: char) -> char {
    match character {
        '\0'..='\x1f' => char::from_u32(0x2400 + u32::from(character)).unwrap_or('?'),
        '\x7f' => '␡',
        '\u{80}'..='\u{9f}'
        | '\u{61c}'
        | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{feff}'
        | '\u{fff9}'..='\u{fffb}' => '¤',
        character => character,
    }
}

pub(super) fn clean(text: &str) -> String {
    text.chars().map(visible).collect()
}

pub(super) fn columns(character: char) -> u16 {
    if character == '\t' {
        return TAB;
    }
    visible(character)
        .width()
        .and_then(|columns| u16::try_from(columns).ok())
        .unwrap_or(0)
}

pub(super) fn width(text: &str) -> usize {
    text.chars().map(|character| usize::from(columns(character))).sum()
}

pub(super) fn width16(text: &str) -> u16 {
    u16::try_from(width(text)).unwrap_or(u16::MAX)
}

/// Breaks a text between words, and inside of words that are too long.
pub(super) fn wrap(text: &str, room: usize) -> Vec<String> {
    let room = room.max(1);
    let (mut lines, mut line) = (Vec::new(), String::new());
    for word in text.split(' ') {
        if !line.is_empty() && width(&line) + 1 + width(word) > room {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        for character in word.chars() {
            if !line.is_empty() && width(&line) + usize::from(columns(character)) > room {
                lines.push(std::mem::take(&mut line));
            }
            line.push(character);
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

pub(super) struct Pen<'a> {
    pub(super) buffer: &'a mut Buffer,
}

impl Pen<'_> {
    /// Writes a text up to the column `right` and returns the next column. A text that does not fit ends with ….
    pub(super) fn put(&mut self, x: u16, y: u16, right: u16, text: &str, style: Style) -> u16 {
        let mut at = x;
        for character in text.chars() {
            let columns = columns(character);
            if at.saturating_add(columns) > right {
                if at > x {
                    self.set(right - 1, y, '…', style);
                }
                return right.max(x);
            }
            self.set(at, y, character, style);
            at += columns;
        }
        at
    }

    /// Returns the column where the text starts.
    pub(super) fn put_right(&mut self, left: u16, y: u16, right: u16, text: &str, style: Style) -> u16 {
        let x = right.saturating_sub(width16(text)).max(left);
        self.put(x, y, right, text, style);
        x
    }

    pub(super) fn set(&mut self, x: u16, y: u16, character: char, style: Style) {
        if character == '\t' {
            for column in 0..TAB {
                self.set(x.saturating_add(column), y, ' ', style);
            }
            return;
        }
        let columns = columns(character);
        if columns == 0 {
            return self.add_mark(x, y, character);
        }
        self.clear_halves(x..x.saturating_add(columns), y);
        if let Some(cell) = self.buffer.cell_mut((x, y)) {
            cell.set_char(visible(character)).set_style(style);
        }
        // a wide letter covers the next cell too
        for column in 1..columns {
            if let Some(cell) = self.buffer.cell_mut((x.saturating_add(column), y)) {
                cell.reset();
                cell.set_style(style);
                cell.set_symbol("");
            }
        }
    }

    /// Half of a wide letter must not stay beside these cells, or the terminal draws nothing there.
    fn clear_halves(&mut self, x: Range<u16>, y: u16) {
        if self
            .buffer
            .cell((x.start, y))
            .is_some_and(|cell| cell.symbol().is_empty())
            && let Some(before) = x.start.checked_sub(1)
            && let Some(cell) = self.buffer.cell_mut((before, y))
        {
            cell.set_char(' ');
        }
        if let Some(cell) = self.buffer.cell_mut((x.end, y)).filter(|cell| cell.symbol().is_empty()) {
            cell.set_char(' ');
        }
    }

    /// Puts an accent or a vowel sign to the letter before it, so that the terminal can draw both together.
    fn add_mark(&mut self, x: u16, y: u16, mark: char) {
        const MOST_BYTES: usize = 32;
        let mut before = (1..=2).filter_map(|back| x.checked_sub(back));
        // the second half of a wide letter is empty
        let is_letter = |x: &u16| self.buffer.cell((*x, y)).is_some_and(|cell| !cell.symbol().is_empty());
        let Some(cell) = before.find(is_letter).and_then(|x| self.buffer.cell_mut((x, y))) else {
            return;
        };
        let both = format!("{}{mark}", cell.symbol());
        // some characters make a letter wider, and then everything after it would move
        if both.len() <= MOST_BYTES && both.width() == cell.symbol().width() {
            cell.set_symbol(&both);
        }
    }

    /// Gives cells another style and keeps what is in them.
    pub(super) fn fill(&mut self, x: Range<u16>, y: u16, style: Style) {
        for x in x {
            if let Some(cell) = self.buffer.cell_mut((x, y)) {
                cell.set_style(style);
            }
        }
    }

    pub(super) fn clear(&mut self, x: Range<u16>, y: Range<u16>) {
        for y in y {
            // half of a wide letter must not stay behind
            if let Some(cell) = x
                .start
                .checked_sub(1)
                .and_then(|before| self.buffer.cell_mut((before, y)))
                && width(cell.symbol()) > 1
            {
                cell.set_char(' ');
            }
            for x in x.clone() {
                if let Some(cell) = self.buffer.cell_mut((x, y)) {
                    cell.reset();
                }
            }
        }
    }

    pub(super) fn frame(&mut self, x: Range<u16>, y: Range<u16>, title: &str, style: Style) {
        self.clear(x.clone(), y.clone());
        let (left, right) = (x.start, x.end.saturating_sub(1));
        let (top, bottom) = (y.start, y.end.saturating_sub(1));
        for x in left + 1..right {
            self.set(x, top, '─', style);
            self.set(x, bottom, '─', style);
        }
        for y in top + 1..bottom {
            self.set(left, y, '│', style);
            self.set(right, y, '│', style);
        }
        for (x, y, corner) in [
            (left, top, '╭'),
            (right, top, '╮'),
            (left, bottom, '╰'),
            (right, bottom, '╯'),
        ] {
            self.set(x, y, corner, style);
        }
        self.put(left + 2, top, right.saturating_sub(1), &format!(" {title} "), style);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui_core::layout::Rect;

    fn draw(width: u16, draw: impl FnOnce(&mut Pen)) -> String {
        let mut buffer = Buffer::empty(Rect::new(0, 0, width, 1));
        draw(&mut Pen { buffer: &mut buffer });
        buffer.content().iter().map(|cell| cell.symbol()).collect()
    }

    #[test]
    fn nothing_from_a_file_reaches_the_terminal() {
        assert_eq!(clean("a\x1b[31m\u{202e}b\x07\u{9b}\u{200b}"), "a␛[31m¤b␇¤¤");
    }

    #[test]
    fn a_long_text_is_cut() {
        assert_eq!(
            draw(6, |pen| assert_eq!(pen.put(1, 0, 6, "abcde", Style::new()), 6)),
            " abcde"
        );
        assert_eq!(
            draw(6, |pen| assert_eq!(pen.put(1, 0, 5, "abcde", Style::new()), 5)),
            " abc… "
        );
        assert_eq!(
            draw(6, |pen| assert_eq!(pen.put(5, 0, 2, "abc", Style::new()), 5)),
            "      "
        );
        assert_eq!(
            draw(6, |pen| assert_eq!(pen.put_right(0, 0, 6, "ab", Style::new()), 4)),
            "    ab"
        );
    }

    #[test]
    fn wide_letters_take_two_cells() {
        assert_eq!(width("日本\tä"), 9);
        assert_eq!(
            draw(5, |pen| assert_eq!(pen.put(0, 0, 5, "日x", Style::new()), 3)),
            "日x  "
        );
        assert_eq!(
            draw(3, |pen| assert_eq!(pen.put(0, 0, 3, "日本", Style::new()), 3)),
            "日…"
        );
        // the end of a line that is cut in the middle of a wide letter
        let shown = draw(4, |pen| {
            pen.put(0, 0, 4, "日本", Style::new());
            pen.set(3, 0, '…', Style::new());
        });
        assert_eq!(shown, "日 …");
        let shown = draw(5, |pen| {
            pen.put(0, 0, 5, "日本x", Style::new());
            pen.set(0, 0, 'a', Style::new());
            pen.set(1, 0, '日', Style::new());
        });
        assert_eq!(shown, "a日 x");
        let cleared = draw(4, |pen| {
            pen.put(0, 0, 4, "日本", Style::new());
            pen.clear(1..4, 0..1);
        });
        assert_eq!(cleared, "    ");
    }

    #[test]
    fn accents_and_vowel_signs_stay_with_their_letter() {
        for text in [
            "Mu\u{308}ller",
            "Tie\u{302}\u{301}ng",
            "\u{5e9}\u{5c1}\u{5b8}",
            "\u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947}",
            "日\u{3099}x",
        ] {
            let shown = draw(12, |pen| {
                pen.put(0, 0, 12, text, Style::new());
            });
            assert_eq!(shown.trim_end(), text);
        }
        // a heart with a character that makes it wider, and a letter with far too many marks
        let shown = draw(4, |pen| {
            assert_eq!(pen.put(0, 0, 4, "\u{2764}\u{fe0f}x", Style::new()), 2)
        });
        assert_eq!(shown, "\u{2764}x  ");
        let shown = draw(2, |pen| {
            pen.put(0, 0, 2, &format!("a{}", "\u{301}".repeat(99)), Style::new());
        });
        assert!(shown.len() < 40);
    }

    #[test]
    fn a_text_is_wrapped_between_words() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefgh i", 3), ["abc", "def", "gh", "i"]);
        assert_eq!(wrap("", 5), [""]);
        assert_eq!(wrap("日本語", 4), ["日本", "語"]);
    }
}
