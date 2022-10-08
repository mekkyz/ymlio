//! The changed lines of a text: with colours and line numbers for a person, in the form of `diff -u` for programs.

use crate::failure::Result;
use crate::output::{Colour, Ink, is_person_reading, print_bytes, say, say_line};
use std::io::IsTerminal;
use ymlio_core::preview::{Preview, Row, Side};
use ymlio_core::text::visible;

/// How many unchanged lines are shown next to a change.
const LINES_AROUND: usize = 3;

pub(crate) struct Changes<'text> {
    before: &'text str,
    after: &'text str,
    preview: Preview<'text>,
}

impl<'text> Changes<'text> {
    pub(crate) fn new(before: &'text str, after: &'text str) -> Changes<'text> {
        Changes {
            before,
            after,
            preview: Preview::new(before, after, LINES_AROUND),
        }
    }

    /// Such as "2 lines changed, 42 stay exactly as they are".
    pub(crate) fn summary(&self) -> String {
        self.preview.summary()
    }

    /// Shows what would change, as data.
    pub(crate) fn print(&self, name: &str) -> Result<()> {
        if self.before == self.after {
            say(format!("{name} would stay as it is"));
            return Ok(());
        }
        if is_person_reading() {
            print_bytes(lines_for_person(&self.preview, Ink::for_data()).as_bytes())?;
        } else {
            print_bytes(self.preview.unified(name, &format!("{name} (changed)")).as_bytes())?;
        }
        say(format!(
            "this is only a trial, nothing was written ({})",
            self.summary()
        ));
        Ok(())
    }

    /// Shows only the changed lines to a person at a terminal, after they are written.
    pub(crate) fn show_to_person(&self) {
        if std::io::stderr().is_terminal() && !crate::output::is_build_server() {
            let preview = Preview::new(self.before, self.after, 0);
            say_line(lines_for_person(&preview, Ink::for_messages()).trim_end_matches('\n'));
        }
    }
}

fn lines_for_person(preview: &Preview, ink: Ink) -> String {
    let rows = || preview.hunks.iter().flat_map(|hunk| &hunk.rows);
    let number = |row: &Row| row.old_line.or(row.new_line).unwrap_or_default();
    let width = rows().map(number).max().unwrap_or_default().to_string().len().max(3);
    let mut text = String::new();
    for (place, hunk) in preview.hunks.iter().enumerate() {
        if place > 0 {
            text.push_str(&ink.paint(Colour::Grey, &format!("{:>width$}", "⋮")));
            text.push('\n');
        }
        for row in &hunk.rows {
            let (sign, colour, mark) = match row.side {
                Side::Same => (' ', Colour::Grey, Colour::Grey),
                Side::Old => ('-', Colour::Red, Colour::RedMark),
                Side::New => ('+', Colour::Green, Colour::GreenMark),
            };
            let line = if row.side == Side::New {
                row.new_line
            } else {
                row.old_line
            };
            let line = format!("{:>width$}", line.unwrap_or_default());
            text.push_str(&ink.paint(Colour::Grey, &line));
            text.push(' ');
            text.push_str(&ink.paint(colour, &sign.to_string()));
            text.push(' ');
            for piece in &row.pieces {
                let colour = if piece.is_changed { mark } else { colour };
                text.push_str(&ink.paint(colour, &visible(piece.text)));
            }
            if row.is_break_changed {
                let what = match row.line_break {
                    "" => " (no line break at the end)",
                    "\r\n" => " (Windows line break)",
                    _ => " (line break)",
                };
                text.push_str(&ink.paint(Colour::Yellow, what));
            }
            text.push('\n');
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_sees_numbers_and_signs() {
        let before = "a: 1\nb: 2\nc: 3\nd: 4\ne: 5";
        let after = "a: 1\nb: 5\nc: 3\nd: 4\ne: 5\n";
        let preview = Preview::new(before, after, 0);
        let changes = lines_for_person(&preview, Ink::for_data());
        assert_eq!(
            changes,
            "  2 - b: 2\n  2 + b: 5\n  ⋮\n  5 - e: 5 (no line break at the end)\n  5 + e: 5 (line break)\n"
        );
    }
}
