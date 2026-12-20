//! Characters that nobody sees.

use super::{Linter, Rule, Scalar};
use crate::invisible::{is_wide_space, name};
use crate::text::{BYTE_ORDER_MARK, Span};

/// A character that people cannot see, with what is around it.
struct Hidden {
    at: usize,
    letter: char,
    before: Option<char>,
    after: Option<char>,
    /// The line has letters such as Arabic ones.
    is_right_to_left: bool,
}

fn find(text: &str) -> Vec<Hidden> {
    let mut found = Vec::new();
    let (mut before, mut line_start, mut line_direction) = (None, 0, None);
    for (at, letter) in text.char_indices() {
        if !letter.is_ascii() && name(letter).is_some() && (at > 0 || letter != BYTE_ORDER_MARK) {
            let line = || text.get(line_start..).unwrap_or_default();
            found.push(Hidden {
                at,
                letter,
                before,
                after: text.get(at + letter.len_utf8()..).and_then(|rest| rest.chars().next()),
                is_right_to_left: *line_direction.get_or_insert_with(|| is_right_to_left(line())),
            });
        }
        if matches!(letter, '\n' | '\r') {
            (line_start, line_direction) = (at + 1, None);
        }
        before = Some(letter);
    }
    found
}

/// True if the first line has Hebrew, Arabic, Syriac, Thaana or Nko letters.
fn is_right_to_left(text: &str) -> bool {
    text.chars()
        .take_while(|letter| !matches!(letter, '\n' | '\r'))
        .any(|letter| {
            let is_in_block =
                matches!(letter, '\u{590}'..='\u{8FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFE}');
            is_in_block && letter.is_alphabetic()
        })
}

impl Linter<'_, '_> {
    pub(super) fn check_hidden(&mut self) {
        let text = self.tree.text();
        if text.is_ascii() {
            return;
        }
        let lines = self.tree.problems().iter().filter_map(|problem| problem.place);
        let broken: Vec<_> = lines.map(|place| place.line).collect();
        for hidden in find(text) {
            let (effect, fix) = if matches!(hidden.letter, '\u{85}' | '\u{2028}' | '\u{2029}') {
                (
                    "is a line break for some programs and text for others",
                    "Use a normal line break.",
                )
            } else if hidden.changes_order() {
                (
                    "changes the order in which the line is shown, so it can hide what is really there",
                    "Delete it.",
                )
            } else if broken.contains(&self.lines.line(hidden.at)) {
                (
                    "is not a space for YAML, which can be the reason for the error in this line",
                    "Delete it or type a normal space.",
                )
            } else {
                let fix = if is_wide_space(hidden.letter) {
                    "Type a normal space."
                } else {
                    "Delete it."
                };
                match self.owner(hidden.at) {
                    Some(Scalar { is_key, .. }) if hidden.is_normal(*is_key) => continue,
                    Some(Scalar { is_key: true, .. }) => ("is part of this key, so programs do not find the key", fix),
                    Some(_) => ("is part of this value, so it is not the text that you see", fix),
                    // in a comment it does no harm
                    None => continue,
                }
            };
            let span = Span::new(hidden.at, hidden.at + hidden.letter.len_utf8());
            let (code, name) = (u32::from(hidden.letter), name(hidden.letter).unwrap_or_default());
            let message = format!("The invisible character U+{code:04X} ({name}) {effect}.");
            self.add(Rule::InvisibleCharacter, span, message, fix);
        }
    }

    /// The single value around a place.
    fn owner(&self, at: usize) -> Option<&Scalar> {
        let behind = self.scalars.partition_point(|scalar| scalar.span.start as usize <= at);
        self.scalars
            .get(behind.checked_sub(1)?)
            .filter(|scalar| at < scalar.span.end as usize)
    }
}

impl Hidden {
    fn changes_order(&self) -> bool {
        let is_embedding = matches!(self.letter, '\u{202A}'..='\u{202C}' | '\u{2066}'..='\u{2069}');
        matches!(self.letter, '\u{202D}' | '\u{202E}') || is_embedding && !self.is_right_to_left
    }

    /// Knows the places where languages and emoji need these characters.
    fn is_normal(&self, is_key: bool) -> bool {
        const BLACK_FLAG: char = '\u{1F3F4}';
        let is_tag = |letter| matches!(letter, '\u{E0000}'..='\u{E007F}');
        let is_other_letter =
            |letter: Option<char>| letter.is_some_and(|letter| !letter.is_ascii() && name(letter).is_none());
        let is_edge = |letter: Option<char>| {
            letter.is_none_or(|letter| matches!(letter, ' ' | '\t' | '\n' | '\r') || is_wide_space(letter))
        };
        let is_between_other_letters = is_other_letter(self.before) && is_other_letter(self.after);
        match self.letter {
            letter if is_tag(letter) => self.before.is_some_and(|before| before == BLACK_FLAG || is_tag(before)),
            '\u{200B}'..='\u{200D}' => is_between_other_letters,
            '\u{3000}' => !is_key || is_between_other_letters,
            '\u{AD}' => !is_key,
            '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202C}' | '\u{2066}'..='\u{2069}' => {
                self.is_right_to_left
            }
            letter if is_wide_space(letter) => {
                !is_key && !is_edge(self.before) && !is_edge(self.after) && self.before != Some(':')
            }
            _ => false,
        }
    }
}
