//! A line in which somebody types.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub(super) struct Field {
    text: String,
    /// The place of the cursor in bytes, always between two letters.
    at: usize,
}

impl Field {
    pub(super) fn new(text: &str) -> Field {
        Field {
            text: text.into(),
            at: text.len(),
        }
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    pub(super) fn before_cursor(&self) -> &str {
        self.text.get(..self.at).unwrap_or_default()
    }

    fn behind_cursor(&self) -> &str {
        self.text.get(self.at..).unwrap_or_default()
    }

    /// Puts a text in. A line break becomes a space, because this is one line.
    pub(super) fn insert(&mut self, text: &str) {
        let text = text.replace("\r\n", " ").replace(['\n', '\r'], " ");
        self.text.insert_str(self.at, &text);
        self.at += text.len();
    }

    /// Does what a key means in a field. False if it means nothing here.
    pub(super) fn press(&mut self, key: &KeyEvent) -> bool {
        let has_ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let has_alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Char('a') if has_ctrl => self.at = 0,
            KeyCode::Char('e') if has_ctrl => self.at = self.text.len(),
            KeyCode::Char('u') if has_ctrl => self.remove(0, self.at),
            KeyCode::Char('k') if has_ctrl => self.text.truncate(self.at),
            KeyCode::Char('w') if has_ctrl => self.remove(self.word_start(), self.at),
            KeyCode::Char('b') if has_alt => self.at = self.word_start(),
            KeyCode::Char('f') if has_alt => self.at = self.word_end(),
            KeyCode::Char(letter) if has_ctrl == has_alt => self.insert(letter.encode_utf8(&mut [0; 4])),
            KeyCode::Left if has_ctrl || has_alt => self.at = self.word_start(),
            KeyCode::Right if has_ctrl || has_alt => self.at = self.word_end(),
            KeyCode::Left => self.at = self.letter_before(),
            KeyCode::Right => self.at = self.letter_behind(),
            KeyCode::Home => self.at = 0,
            KeyCode::End => self.at = self.text.len(),
            KeyCode::Backspace => self.remove(self.letter_before(), self.at),
            KeyCode::Delete => self.remove(self.at, self.letter_behind()),
            _ => return false,
        }
        true
    }

    fn remove(&mut self, start: usize, end: usize) {
        self.text.replace_range(start..end, "");
        self.at = start;
    }

    fn letter_before(&self) -> usize {
        let last = self.before_cursor().char_indices().next_back();
        last.map_or(0, |(at, _)| at)
    }

    fn letter_behind(&self) -> usize {
        self.at + self.behind_cursor().chars().next().map_or(0, char::len_utf8)
    }

    fn word_start(&self) -> usize {
        let before = self.before_cursor();
        let trimmed = before.trim_end_matches(is_between_words);
        trimmed
            .char_indices()
            .rev()
            .find(|(_, letter)| is_between_words(*letter))
            .map_or(0, |(at, letter)| at + letter.len_utf8())
    }

    fn word_end(&self) -> usize {
        let behind = self.behind_cursor();
        let trimmed = behind.trim_start_matches(is_between_words);
        let end = trimmed.find(is_between_words).unwrap_or(trimmed.len());
        self.at + behind.len() - trimmed.len() + end
    }
}

fn is_between_words(letter: char) -> bool {
    !letter.is_alphanumeric() && letter != '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(field: &mut Field, code: KeyCode, modifiers: KeyModifiers) {
        field.press(&KeyEvent::new(code, modifiers));
    }

    fn show(field: &Field) -> String {
        format!("{}|{}", field.before_cursor(), field.behind_cursor())
    }

    #[test]
    fn every_key_moves_or_changes_the_text() {
        let (none, ctrl, alt) = (KeyModifiers::NONE, KeyModifiers::CONTROL, KeyModifiers::ALT);
        let start = || Field::new("nginx:1.27-ä x");
        for (keys, expected) in [
            (vec![(KeyCode::Char('!'), none)], "nginx:1.27-ä x!|"),
            (vec![(KeyCode::Char('Ä'), KeyModifiers::SHIFT)], "nginx:1.27-ä xÄ|"),
            (vec![(KeyCode::Char('@'), ctrl | alt)], "nginx:1.27-ä x@|"),
            (vec![(KeyCode::Backspace, none); 3], "nginx:1.27-|"),
            (vec![(KeyCode::Left, none); 3], "nginx:1.27-|ä x"),
            (vec![(KeyCode::Left, ctrl); 2], "nginx:1.27-|ä x"),
            (vec![(KeyCode::Char('b'), alt); 3], "nginx:1.|27-ä x"),
            (vec![(KeyCode::Char('w'), ctrl); 2], "nginx:1.27-|"),
            (vec![(KeyCode::Char('u'), ctrl)], "|"),
            (vec![(KeyCode::Home, none), (KeyCode::Delete, none)], "|ginx:1.27-ä x"),
            (
                vec![
                    (KeyCode::Char('a'), ctrl),
                    (KeyCode::Right, ctrl),
                    (KeyCode::Right, none),
                ],
                "nginx:|1.27-ä x",
            ),
            (
                vec![
                    (KeyCode::Home, none),
                    (KeyCode::Char('f'), alt),
                    (KeyCode::Char('k'), ctrl),
                ],
                "nginx|",
            ),
            (
                vec![(KeyCode::Home, none), (KeyCode::Left, none), (KeyCode::End, none)],
                "nginx:1.27-ä x|",
            ),
            (
                vec![(KeyCode::Home, none), (KeyCode::Char('e'), ctrl)],
                "nginx:1.27-ä x|",
            ),
        ] {
            let mut field = start();
            for (code, modifiers) in keys {
                press(&mut field, code, modifiers);
            }
            assert_eq!(show(&field), expected);
        }
        assert!(!start().press(&KeyEvent::new(KeyCode::F(5), none)));
    }

    #[test]
    fn a_pasted_text_stays_on_one_line() {
        let mut field = Field::new("ac");
        press(&mut field, KeyCode::Left, KeyModifiers::NONE);
        field.insert("1\r\n2\n3");
        assert_eq!(show(&field), "a1 2 3|c");
    }
}
