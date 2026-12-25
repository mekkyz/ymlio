//! Data goes to standard output, everything for people to standard error.

use crate::failure::{Failure, Result};
use confq_core::text::visible;
use confq_core::{Advice, Note};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::io::{ErrorKind, IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Colour {
    Red,
    Green,
    Yellow,
    Cyan,
    Grey,
    RedMark,
    GreenMark,
    Heading,
}

impl Colour {
    fn code(self) -> &'static str {
        match self {
            Colour::Red => "1;31",
            Colour::Green => "32",
            Colour::Yellow => "33",
            Colour::Cyan => "36",
            Colour::Grey => "90",
            Colour::RedMark => "1;31;7",
            Colour::GreenMark => "1;32;7",
            Colour::Heading => "1;36",
        }
    }
}

/// Colours, but only for a person at a terminal.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ink {
    is_on: bool,
}

impl Ink {
    pub(crate) fn for_data() -> Ink {
        Ink {
            is_on: is_person_reading() && has_colours(),
        }
    }

    pub(crate) fn for_messages() -> Ink {
        Ink {
            is_on: std::io::stderr().is_terminal() && has_colours(),
        }
    }

    pub(crate) fn off() -> Ink {
        Ink { is_on: false }
    }

    pub(crate) fn is_on(self) -> bool {
        self.is_on
    }

    pub(crate) fn paint<'text>(self, colour: Colour, text: &'text str) -> Cow<'text, str> {
        if self.is_on && !text.is_empty() {
            Cow::Owned(format!("\x1b[{}m{text}\x1b[0m", colour.code()))
        } else {
            Cow::Borrowed(text)
        }
    }
}

fn is_set(variable: &str) -> bool {
    std::env::var_os(variable).is_some_and(|value| !value.is_empty() && value != "0" && value != "false")
}

pub(crate) fn is_build_server() -> bool {
    is_set("CI")
}

fn has_colours() -> bool {
    let is_dumb = std::env::var_os("TERM").is_some_and(|terminal| terminal == "dumb");
    let is_unwanted = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
    !is_unwanted && !is_dumb && !is_build_server()
}

pub(crate) fn is_person_reading() -> bool {
    std::io::stdout().is_terminal() && !is_build_server()
}

static HAS_PRINTED: AtomicBool = AtomicBool::new(false);

/// True if something is on standard output already.
pub(crate) fn has_printed() -> bool {
    HAS_PRINTED.load(Ordering::Relaxed)
}

/// `None` if the output goes out at once.
static KEPT_OUTPUT: Mutex<Option<Vec<u8>>> = Mutex::new(None);

fn kept_output() -> MutexGuard<'static, Option<Vec<u8>>> {
    KEPT_OUTPUT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// From now on, [`take_output`] gives what a command prints.
pub(crate) fn keep_output() {
    *kept_output() = Some(Vec::new());
}

/// What was printed since the last time.
pub(crate) fn take_output() -> String {
    let content = kept_output().as_mut().map(std::mem::take).unwrap_or_default();
    String::from_utf8_lossy(&content).into_owned()
}

pub(crate) fn print_bytes(content: &[u8]) -> Result<()> {
    if let Some(kept) = kept_output().as_mut() {
        kept.extend_from_slice(content);
        return Ok(());
    }
    HAS_PRINTED.store(true, Ordering::Relaxed);
    let mut output = std::io::stdout().lock();
    match output.write_all(content).and_then(|()| output.flush()) {
        Ok(()) => Ok(()),
        // a reader such as head may stop early
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(Failure::new(format!(
            "the result cannot be written to standard output: {error}"
        ))),
    }
}

/// Like `print_bytes`, but nothing in the text can change the terminal.
pub(crate) fn print_text(text: &str) -> Result<()> {
    if std::io::stdout().is_terminal() {
        print_bytes(visible(text).as_bytes())
    } else {
        print_bytes(text.as_bytes())
    }
}

/// For lines with colours. Anything from a file has to go through `visible` before.
pub(crate) fn say_line(line: &str) {
    // without standard error there is nobody to tell
    let _ = writeln!(std::io::stderr().lock(), "{line}");
}

pub(crate) fn say(text: impl AsRef<str>) {
    say_line(&visible(text.as_ref()));
}

/// Notes that belong into an answer. `None` if a person sees them at once.
static KEPT_NOTES: Mutex<Option<Vec<String>>> = Mutex::new(None);

fn notes_of_answer() -> MutexGuard<'static, Option<Vec<String>>> {
    KEPT_NOTES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// From now on, [`take_notes`] gives all notes and nobody sees them.
pub(crate) fn keep_notes() {
    *notes_of_answer() = Some(Vec::new());
}

pub(crate) fn take_notes() -> Vec<String> {
    notes_of_answer().as_mut().map(std::mem::take).unwrap_or_default()
}

pub(crate) fn say_note(text: impl AsRef<str>) {
    if let Some(notes) = notes_of_answer().as_mut() {
        notes.push(text.as_ref().to_string());
        return;
    }
    let word = Ink::for_messages().paint(Colour::Yellow, "note:");
    say_line(&format!("{word} {}", visible(text.as_ref())));
}

/// Notes that name their file themselves.
pub(crate) fn say_messages(notes: &[Note]) {
    notes.iter().for_each(|note| say_note(&note.message));
}

pub(crate) fn say_tip(text: impl AsRef<str>) {
    say_line(&tip_line(text.as_ref(), Ink::for_messages()));
}

pub(crate) fn tip_line(text: &str, ink: Ink) -> String {
    format!("  {} {}", ink.paint(Colour::Green, "tip:"), visible(text))
}

/// Notes about a file, with their lines and the flag that gives the other result. The same note comes only once.
pub(crate) fn say_notes<'note>(name: &str, notes: impl IntoIterator<Item = &'note Note>) {
    let notes: Vec<&Note> = notes.into_iter().collect();
    let mut lines: HashMap<&str, BTreeSet<usize>> = HashMap::new();
    for note in &notes {
        let same = lines.entry(&note.message).or_default();
        same.extend(note.place.map(|place| place.line));
    }
    for note in notes {
        if let Some(lines) = lines.remove(note.message.as_str()) {
            say_note(format!("{name}: {}", note_text(note, &lines)));
        }
    }
}

fn note_text(note: &Note, lines: &BTreeSet<usize>) -> String {
    const MOST_SHOWN: usize = 3;
    let names: Vec<String> = lines.iter().map(usize::to_string).collect();
    let place = match names.as_slice() {
        [] => String::new(),
        [line] => format!("line {line}: "),
        _ => format!("lines {}: ", some_of(&names, MOST_SHOWN)),
    };
    let advice = match note.advice {
        Some(Advice::ReadAsYaml) => ", use --yaml if it is something else",
        Some(Advice::KeepAsText) => ", use --text to keep it a text",
        Some(Advice::KeepQuotes | Advice::KeepLines) => ", use --text to keep them",
        Some(Advice::LeaveQuotesOut) => ", use --yaml to leave them out",
        Some(Advice::WriteComment) => ", use --yaml to write a comment",
        Some(Advice::ChangeComment) => ", 'VALUE # COMMENT' with --yaml changes both",
        Some(Advice::SplitByDocument) => ", so use --by document from now on",
        Some(Advice::ChangeOthers) => ", nothing changes there",
        None => "",
    };
    format!("{place}{}{advice}", note.message)
}

/// Such as `1 file` and `2 files`.
pub(crate) fn plural(count: usize, word: &str) -> String {
    if count == 1 {
        format!("1 {word}")
    } else {
        format!("{count} {word}s")
    }
}

/// The first ones of some names, and how many more there are.
pub(crate) fn some_of(names: &[String], most: usize) -> String {
    match names.get(..most).filter(|_| names.len() > most + 1) {
        Some(shown) => format!("{} and {} more", shown.join(", "), names.len() - most),
        None => names.join(", "),
    }
}

pub(crate) fn one_line(text: &str, longest: usize) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() > longest {
        words.chars().take(longest).chain(['…']).collect()
    } else {
        words
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_name_their_lines_and_the_other_way() {
        let note = Note::new("8.10 is read as the number 8.1").advise(Advice::KeepAsText);
        for (lines, expected) in [
            (vec![], ""),
            (vec![8], "line 8: "),
            (vec![8, 12], "lines 8, 12: "),
            (vec![8, 12, 13, 14], "lines 8, 12, 13, 14: "),
            (vec![8, 12, 13, 14, 20], "lines 8, 12, 13 and 2 more: "),
        ] {
            assert_eq!(
                note_text(&note, &lines.into_iter().collect()),
                format!("{expected}8.10 is read as the number 8.1, use --text to keep it a text")
            );
        }
    }

    #[test]
    fn long_texts_are_cut() {
        assert_eq!(one_line("a\n  b", 10), "a b");
        assert_eq!(one_line("äöüß", 3), "äöü…");
    }
}
