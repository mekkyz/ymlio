//! Finds invisible characters.

use super::{Linter, Rule, Scalar};
use crate::invisible::{is_wide_space, name};
use crate::text::Span;

/// An invisible character and its surroundings.
struct Hidden {
    at: usize,
    letter: char,
    /// The second character before it.
    far_before: Option<char>,
    before: Option<char>,
    after: Option<char>,
    line_start: usize,
    /// The line contains right-to-left letters.
    is_right_to_left: bool,
    /// The line is in a language that shows the end of a word with a zero width space.
    is_without_spaces: bool,
}

/// The same character several times in one value, or in one line outside of values.
struct Group {
    place: (usize, char, &'static str),
    fix: &'static str,
    at: Vec<usize>,
}

/// Limits the search, more than a few different ones in one value are rare.
const MOST_OPEN: usize = 8;

fn find(text: &str) -> Vec<Hidden> {
    let mut found = Vec::new();
    let (mut far_before, mut before) = (None, None);
    let (mut line_start, mut line_script) = (0, None);
    for (at, letter) in text.char_indices() {
        if !letter.is_ascii() && name(letter).is_some() && (at > 0 || letter != '\u{FEFF}') {
            let (is_right_to_left, is_without_spaces) = *line_script.get_or_insert_with(|| {
                let line = text.get(line_start..).unwrap_or_default();
                (is_right_to_left(line), is_without_spaces(line))
            });
            found.push(Hidden {
                at,
                letter,
                far_before,
                before,
                after: text.get(at + letter.len_utf8()..).and_then(|rest| rest.chars().next()),
                line_start,
                is_right_to_left,
                is_without_spaces,
            });
        }
        if matches!(letter, '\n' | '\r') {
            (line_start, line_script) = (at + 1, None);
        }
        far_before = before.replace(letter);
    }
    found
}

/// Looks for Hebrew, Arabic, Syriac, Thaana and Nko on the first line.
fn is_right_to_left(text: &str) -> bool {
    text.chars()
        .take_while(|letter| !matches!(letter, '\n' | '\r'))
        .any(|letter| {
            let is_in_block =
                matches!(letter, '\u{590}'..='\u{8FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFE}');
            is_in_block && letter.is_alphabetic()
        })
}

/// Looks for Thai, Lao, Burmese and Khmer on the first line.
fn is_without_spaces(text: &str) -> bool {
    text.chars()
        .take_while(|letter| !matches!(letter, '\n' | '\r'))
        .any(|letter| matches!(letter, '\u{E01}'..='\u{EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}'))
}

impl Linter<'_, '_> {
    pub(super) fn check_hidden(&mut self) {
        for Group { place, fix, at } in self.hidden_groups() {
            let (_, letter, effect) = place;
            let (code, name) = (u32::from(letter), name(letter).unwrap_or_default());
            let message = match at.len() {
                1 => format!("The invisible character U+{code:04X} ({name}) {effect}."),
                count => format!("The invisible character U+{code:04X} ({name}) {effect}. It appears {count} times."),
            };
            let start = at.first().copied().unwrap_or_default();
            let span = Span::new(start, start + letter.len_utf8());
            self.add(Rule::InvisibleCharacter, span, message, fix);
        }
    }

    /// All places of the character that a finding names.
    pub(super) fn hidden_like(&self, first: usize) -> Vec<usize> {
        let groups = self.hidden_groups().into_iter();
        let mut places = groups.map(|group| group.at);
        places.find(|at| at.first() == Some(&first)).unwrap_or_default()
    }

    fn hidden_groups(&self) -> Vec<Group> {
        let text = self.tree.text();
        if text.is_ascii() {
            return Vec::new();
        }
        let lines = self.tree.problems().iter().filter_map(|problem| problem.place);
        let broken: Vec<_> = lines.map(|place| place.line).collect();
        // a repeated character in the same value or line is only counted
        let mut groups: Vec<Group> = Vec::new();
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
                    "is not a space for YAML, which can be the reason for the error on this line",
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
                    // harmless in a comment
                    None => continue,
                }
            };
            let owner = self
                .owner(hidden.at)
                .map_or(hidden.line_start, |scalar| scalar.span.start as usize);
            let place = (owner, hidden.letter, effect);
            match groups
                .iter_mut()
                .rev()
                .take(MOST_OPEN)
                .find(|group| group.place == place)
            {
                Some(group) => group.at.push(hidden.at),
                None => groups.push(Group {
                    place,
                    fix,
                    at: vec![hidden.at],
                }),
            }
        }
        groups
    }

    fn owner(&self, at: usize) -> Option<&Scalar> {
        let behind = self.scalars.partition_point(|scalar| scalar.span.start as usize <= at);
        self.scalars
            .get(behind.checked_sub(1)?)
            .filter(|scalar| at < scalar.span.end as usize)
    }
}

/// The vowel killer of Indic scripts.
fn is_virama(letter: char) -> bool {
    const VIRAMAS: [char; 10] = [
        '\u{94D}', '\u{9CD}', '\u{A4D}', '\u{ACD}', '\u{B4D}', '\u{BCD}', '\u{C4D}', '\u{CCD}', '\u{D4D}', '\u{DCA}',
    ];
    VIRAMAS.contains(&letter)
}

fn is_hyphen(letter: char) -> bool {
    matches!(letter, '-' | '/' | '\u{2010}'..='\u{2015}')
}

impl Hidden {
    fn changes_order(&self) -> bool {
        let is_embedding = matches!(self.letter, '\u{202A}'..='\u{202C}' | '\u{2066}'..='\u{2069}');
        matches!(self.letter, '\u{202D}' | '\u{202E}') || is_embedding && !self.is_right_to_left
    }

    /// Where languages and emoji need these characters.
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
            // in Malayalam and other Indic scripts it joins letters, also at the end of a word
            '\u{200C}' | '\u{200D}' if self.before.is_some_and(is_virama) => true,
            '\u{200B}' if self.is_without_spaces && !is_key => true,
            '\u{200B}'..='\u{200D}' => is_between_other_letters,
            // prevents a line break
            '\u{2060}' => !is_key && [self.before, self.after].into_iter().flatten().any(is_hyphen),
            '\u{3000}' => !is_key || is_between_other_letters,
            '\u{AD}' => !is_key,
            '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202C}' | '\u{2066}'..='\u{2069}' => {
                self.is_right_to_left
            }
            letter if is_wide_space(letter) => {
                // French has one before a colon, Occitan also after it
                let is_behind_colon = self.before == Some(':') && !self.far_before.is_some_and(is_wide_space);
                !is_key && !is_edge(self.before) && !is_edge(self.after) && !is_behind_colon
            }
            _ => false,
        }
    }
}
