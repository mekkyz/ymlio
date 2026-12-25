//! Keys, clicks and pasted texts in any order, for the tests and for the fuzz target.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "a broken promise has to stop the test"
)]

use super::Options;
use super::app::{Mode, View};
use super::session::Session;
use super::terminal::{Edited, Surface};
use super::theme::Theme;
use confq_core::parse;
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui_core::backend::TestBackend;
use ratatui_core::terminal::{Frame, Terminal};
use std::io;
use std::path::Path;

/// A screen that only remembers what is drawn on it.
pub(super) struct Paper {
    pub(super) terminal: Terminal<TestBackend>,
    pub(super) copied: Vec<String>,
    pub(super) rest: (u16, u16),
    pub(super) forgotten: usize,
    /// The name, the text and the line that an editor was given, and what it makes of it.
    pub(super) edited: Vec<(String, String, usize)>,
    pub(super) editor: fn(&str) -> Edited,
}

impl Paper {
    pub(super) fn new(width: u16, height: u16) -> Paper {
        Paper {
            terminal: Terminal::new(TestBackend::new(width, height)).unwrap(),
            copied: Vec::new(),
            rest: (0, 0),
            forgotten: 0,
            edited: Vec::new(),
            editor: |text| Ok((text.into(), None)),
        }
    }
}

impl Surface for Paper {
    fn draw(&mut self, draw: &mut dyn FnMut(&mut Frame)) -> io::Result<()> {
        self.terminal.draw(draw).map(|_| ()).map_err(io::Error::other)
    }
    fn edit(&mut self, name: &str, text: &str, line: usize) -> Edited {
        self.edited.push((name.into(), text.into(), line));
        (self.editor)(text)
    }
    fn copy(&mut self, text: &str) -> io::Result<()> {
        self.copied.push(text.into());
        Ok(())
    }
    fn rest(&mut self, place: (u16, u16)) -> io::Result<()> {
        self.rest = place;
        Ok(())
    }
    fn forget(&mut self) -> io::Result<()> {
        self.forgotten += 1;
        Ok(())
    }
}

fn key_named(name: &str) -> Option<KeyEvent> {
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    if let Some(letter) = name.strip_prefix("ctrl-") {
        return Some(KeyEvent::new(
            KeyCode::Char(letter.chars().next()?),
            KeyModifiers::CONTROL,
        ));
    }
    Some(match name {
        "enter" => key(KeyCode::Enter),
        "esc" => key(KeyCode::Esc),
        "tab" => key(KeyCode::Tab),
        "backtab" => key(KeyCode::BackTab),
        "back" => key(KeyCode::Backspace),
        "delete" => key(KeyCode::Delete),
        "up" => key(KeyCode::Up),
        "down" => key(KeyCode::Down),
        "left" => key(KeyCode::Left),
        "right" => key(KeyCode::Right),
        "home" => key(KeyCode::Home),
        "end" => key(KeyCode::End),
        "pageup" => key(KeyCode::PageUp),
        "pagedown" => key(KeyCode::PageDown),
        "shift-up" => KeyEvent::new(KeyCode::Up, KeyModifiers::SHIFT),
        "shift-down" => KeyEvent::new(KeyCode::Down, KeyModifiers::SHIFT),
        _ => return None,
    })
}

/// What each byte of the input does, the last ones take more bytes for their place or their size.
const KEYS: [&str; 62] = [
    "j",
    "k",
    "<down>",
    "<up>",
    "g",
    "G",
    "J",
    "K",
    "<tab>",
    "<right>",
    "<left>",
    " ",
    "+",
    "-",
    "<enter>",
    "<enter>",
    "<enter>",
    "<esc>",
    "<esc>",
    "/",
    "n",
    "N",
    "w",
    "c",
    "i",
    "e",
    "a",
    "d",
    "t",
    "u",
    "U",
    "s",
    "p",
    "h",
    "y",
    "Y",
    "?",
    "<pagedown>",
    "<pageup>",
    "<home>",
    "<end>",
    "<ctrl-d>",
    "<ctrl-u>",
    "<ctrl-s>",
    "<ctrl-z>",
    "<ctrl-k>",
    "<back>",
    "<delete>",
    "<backtab>",
    "x",
    "o",
    "f",
    ":",
    ": ",
    "\"",
    "#",
    "[",
    "{",
    "&a",
    "*a",
    "ä",
    "7",
];

struct Bytes<'i>(std::slice::Iter<'i, u8>);

impl Bytes<'_> {
    fn below(&mut self, limit: usize) -> usize {
        usize::from(self.0.next().copied().unwrap_or_default()) % limit
    }

    fn below16(&mut self, limit: u16) -> u16 {
        u16::from(self.0.next().copied().unwrap_or_default()) % limit
    }
}

/// The text can still be read, what is written is what is shown, and everything can be undone.
pub(super) fn play(text: &str, keys: &[u8], file: &Path, options: Options) {
    std::fs::write(file, text).unwrap();
    let session = Session::new(Some(file.into()), "shop.yml".into(), text.into()).unwrap();
    let paper = Paper {
        editor: |text| Ok((text.replacen('a', "b", 1), None)),
        ..Paper::new(80, 24)
    };
    let mut view = View::new(session, Theme::without_colours(), paper, options);
    view.draw().unwrap();
    // a text without an entry is edited as a whole, and that can stay broken
    let was_broken = view.session.outline.problem.is_some() || view.session.outline.entries.is_empty();
    let is_readable = |text: &str| parse(text).problems().is_empty() && parse(text).unknown_aliases().is_empty();
    let mut written = text.to_string();
    let mut bytes = Bytes(keys.iter());
    while bytes.0.len() > 0 {
        step(&mut view, &mut bytes);
        view.is_over = false;
        let now = &view.session.outline.text;
        assert!(
            was_broken || parse(now).problems().is_empty(),
            "the text is broken now:\n{now:?}\n{text:?} {keys:?}"
        );
        let on_disk = std::fs::read_to_string(file).unwrap();
        if on_disk != written {
            assert_eq!(on_disk, *now, "something else was written, {text:?} {keys:?}");
            assert!(
                is_readable(&on_disk) || !is_readable(&written),
                "no program can read what was written: {on_disk:?}\n{text:?} {keys:?}"
            );
            written = on_disk;
        }
        let session = &view.session;
        if let Some(here) = session.here.filter(|_| matches!(view.mode, Mode::Look)) {
            assert!(
                session.rows.binary_search(&here).is_ok(),
                "keys work at {}, and the tree does not show it, {text:?} {keys:?}",
                session.outline.path_for_people(here)
            );
        }
        let buffer = view.surface.terminal.backend().buffer();
        let is_visible =
            |cell: &ratatui_core::buffer::Cell| !cell.symbol().contains(|letter: char| letter.is_control());
        assert!(
            buffer.content().iter().all(is_visible),
            "a control character, {text:?} {keys:?}"
        );
    }
    view.mode = Mode::Look;
    while view.session.has_steps() {
        view.session.undo().unwrap();
    }
    assert_eq!(view.session.outline.text, text, "not everything was undone, {keys:?}");
}

/// Divides an input into the keys and the text after a line with four equal signs.
pub(super) fn play_input(input: &[u8], play: impl FnOnce(&str, &[u8])) {
    const DIVIDER: &[u8] = b"\n====\n";
    let Some(at) = input.windows(DIVIDER.len()).position(|part| part == DIVIDER) else {
        return;
    };
    if let Ok(text) = confq_core::text::decode(&input[at + DIVIDER.len()..]) {
        play(text, &input[..at]);
    }
}

fn step(view: &mut View<Paper>, bytes: &mut Bytes) {
    // the files of this page would be written into the current folder
    let is_taking_apart = matches!(view.mode, Mode::Parts(_));
    let event = match bytes.below(KEYS.len() + 4) {
        number if number < KEYS.len() => {
            let key = KEYS[number];
            if is_taking_apart && ["<enter>", "o"].contains(&key) {
                return;
            }
            for key in keys_of(key) {
                take(view, Event::Key(key));
            }
            return;
        }
        number if number == KEYS.len() => {
            let (width, height) = (bytes.below16(120) + 1, bytes.below16(50) + 1);
            view.surface.terminal.backend_mut().resize(width, height);
            Event::Resize(width, height)
        }
        number if number == KEYS.len() + 1 => {
            const PASTED: [&str; 4] = ["b: 1\n- c\n", "x", "&a [1, 2]", "a: b # c"];
            Event::Paste(PASTED[bytes.below(PASTED.len())].into())
        }
        _ => {
            let mouse = |kind, column, row| {
                Event::Mouse(MouseEvent {
                    kind,
                    column,
                    row,
                    modifiers: KeyModifiers::NONE,
                })
            };
            let (column, row) = (bytes.below16(80), bytes.below16(24));
            if is_taking_apart && row == view.layout.foot_row {
                return;
            }
            take(view, mouse(MouseEventKind::Down(MouseButton::Left), column, row));
            mouse(MouseEventKind::Up(MouseButton::Left), column, row)
        }
    };
    take(view, event);
}

/// A name such as <enter> is one key, everything else is typed letter by letter.
pub(super) fn keys_of(keys: &str) -> Vec<KeyEvent> {
    let mut found = Vec::new();
    let mut rest = keys;
    while let Some(letter) = rest.chars().next() {
        let named = rest.strip_prefix('<').and_then(|rest| rest.split_once('>'));
        let (key, behind) = match named.and_then(|(name, behind)| Some((key_named(name)?, behind))) {
            Some(found) => found,
            None => {
                let key = KeyEvent::new(KeyCode::Char(letter), KeyModifiers::NONE);
                (key, rest.strip_prefix(letter).unwrap())
            }
        };
        found.push(key);
        rest = behind;
    }
    found
}

/// Waits for every answer and draws the page.
pub(super) fn take(view: &mut View<Paper>, event: Event) {
    view.take(event);
    while view.session.is_waiting() {
        view.session.take_answers();
    }
    view.draw().unwrap();
}
