//! The real terminal: it is taken over when the view starts and always given back, also after a mistake, when somebody
//! closes it or stops the program.

use super::theme::Rgb;
use crate::editor::{self, PrivateFile};
use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event, KeyCode, KeyModifiers,
};
use crossterm::style::{Attribute, Color as Ink, Print, SetAttribute, SetBackgroundColor, SetForegroundColor};
use crossterm::terminal::{self, Clear, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{Command, execute};
use ratatui_core::backend::{Backend, ClearType, WindowSize};
use ratatui_core::buffer::Cell;
use ratatui_core::layout::{Position, Size};
use ratatui_core::style::{Color, Modifier};
use ratatui_core::terminal::{Frame, Terminal};
use std::io::{self, Write, stdout};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(unix)]
use std::sync::{Arc, LazyLock};
use std::sync::{Mutex, Once, PoisonError};
#[cfg(unix)]
use std::time::{Duration, Instant};
use ymlio_core::{Problem, Result};

/// The saved text, and why the editor ended if it ended with an error.
pub(super) type Edited = Result<(String, Option<Problem>)>;

/// Where the view is drawn. The tests have one without a terminal.
pub(super) trait Surface {
    fn draw(&mut self, draw: &mut dyn FnMut(&mut Frame)) -> io::Result<()>;
    /// Lets somebody edit a text in another program, which gets the terminal for this time. The saved text also comes back
    /// if the program ended with an error.
    fn edit(&mut self, text: &str, line: usize) -> Edited;
    /// Sends a text to the clipboard of the terminal. Nobody can know if it is allowed there.
    fn copy(&mut self, text: &str) -> io::Result<()>;
    /// Moves the hidden cursor.
    fn rest(&mut self, place: (u16, u16)) -> io::Result<()>;
    /// Draws everything again the next time, because another program has written into the terminal.
    fn forget(&mut self) -> io::Result<()>;
}

pub(super) struct Screen {
    terminal: Terminal<Painter>,
    has_mouse: bool,
}

impl Screen {
    pub(super) fn open(has_mouse: bool) -> io::Result<Screen> {
        prepare_for_the_end();
        enter(has_mouse)?;
        match Terminal::new(Painter::default()) {
            Ok(terminal) => Ok(Screen { terminal, has_mouse }),
            Err(error) => {
                give_back();
                Err(error)
            }
        }
    }
}

impl Surface for Screen {
    fn draw(&mut self, draw: &mut dyn FnMut(&mut Frame)) -> io::Result<()> {
        self.terminal.draw(draw).map(|_| ())
    }

    fn edit(&mut self, text: &str, line: usize) -> Edited {
        give_back();
        let edited = edit(text, line);
        let is_back = enter(self.has_mouse).and_then(|()| self.terminal.clear());
        is_back.map_err(|error| Problem::new("terminal", format!("the terminal does not come back: {error}"), ""))?;
        edited
    }

    fn copy(&mut self, text: &str) -> io::Result<()> {
        let mut output = stdout().lock();
        write!(output, "\x1b]52;c;{}\x07", base64(text.as_bytes()))?;
        output.flush()
    }

    fn rest(&mut self, place: (u16, u16)) -> io::Result<()> {
        let painter = self.terminal.backend_mut();
        painter.set_cursor_position(place)?;
        Backend::flush(painter)
    }

    fn forget(&mut self) -> io::Result<()> {
        self.terminal.clear()
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        give_back();
    }
}

fn edit(text: &str, line: usize) -> Edited {
    let problem = |message: String| Problem::new("editor", message, "the variable EDITOR names your editor");
    let editor = editor::find().ok_or_else(|| problem("no editor was found".into()))?;
    let file = PrivateFile::new("part.yml", text)
        .map_err(|error| problem(format!("there is no place for a file to edit: {error}")))?;
    let edited = lend(file.folder(), || file.edit(&editor, line));
    let text = String::from_utf8(edited.text).map_err(|_| problem("the edited text is not UTF-8".into()))?;
    Ok((text, edited.problem.map(problem)))
}

// ---- taking and giving back

static IS_TAKEN: AtomicBool = AtomicBool::new(false);
/// Another program has the terminal, and ctrl-c is meant for that one.
static IS_LENT: AtomicBool = AtomicBool::new(false);
/// Somebody pressed ctrl-c, and the thread for signals has not looked at it yet.
#[cfg(unix)]
static IS_UNSEEN: LazyLock<Arc<AtomicBool>> = LazyLock::new(Arc::default);
/// Held while a file is written, so that nothing ends in the middle of it.
static BUSY: Mutex<()> = Mutex::new(());
/// A folder of our own that nobody needs any more when the program ends.
static REST: Mutex<Option<PathBuf>> = Mutex::new(None);

fn enter(has_mouse: bool) -> io::Result<()> {
    terminal::enable_raw_mode()?;
    IS_TAKEN.store(true, Ordering::SeqCst);
    // a terminal without a second screen still shows what was there before
    let clear = Clear(terminal::ClearType::All);
    execute!(stdout(), EnterAlternateScreen, clear, EnableBracketedPaste, Hide)?;
    if has_mouse {
        execute!(stdout(), EnableMouseCapture)?;
    }
    Ok(())
}

/// Gives the terminal back as it was. A terminal that is gone already is no problem.
fn give_back() {
    if !IS_TAKEN.swap(false, Ordering::SeqCst) {
        return;
    }
    let _ = execute!(stdout(), DisableMouseCapture);
    let _ = execute!(stdout(), DisableBracketedPaste, SetAttribute(Attribute::Reset), Show);
    let _ = execute!(stdout(), LeaveAlternateScreen);
    let _ = terminal::disable_raw_mode();
}

/// Runs something that must not be cut off when somebody stops the program.
pub(super) fn undisturbed<Value>(work: impl FnOnce() -> Value) -> Value {
    let _busy = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
    work()
}

/// Runs another program in the terminal, with a folder that also goes if a signal ends everything.
fn lend<Value>(folder: &Path, work: impl FnOnce() -> Value) -> Value {
    let remember = |rest: Option<PathBuf>| *REST.lock().unwrap_or_else(PoisonError::into_inner) = rest;
    remember(Some(folder.to_path_buf()));
    IS_LENT.store(true, Ordering::SeqCst);
    let value = work();
    #[cfg(unix)]
    wait_for_a_look();
    IS_LENT.store(false, Ordering::SeqCst);
    remember(None);
    value
}

/// A ctrl-c that was meant for the other program must not be taken for one of our own, only because it is seen too late.
#[cfg(unix)]
fn wait_for_a_look() {
    const LONGEST: Duration = Duration::from_secs(1);
    let start = Instant::now();
    while IS_UNSEEN.load(Ordering::SeqCst) && start.elapsed() < LONGEST {
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn prepare_for_the_end() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let screen = std::thread::current().id();
        let show = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |information| {
            // the other threads catch their own mistakes
            if std::thread::current().id() == screen {
                give_back();
                show(information);
            }
        }));
        #[cfg(unix)]
        wait_for_signals();
    });
}

/// Without this a closed terminal would leave a program behind that nobody can reach, and a stopped program would leave a
/// terminal behind that does not work.
#[cfg(unix)]
fn wait_for_signals() {
    use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};
    let Ok(mut signals) = signal_hook::iterator::Signals::new([SIGHUP, SIGINT, SIGQUIT, SIGTERM]) else {
        return;
    };
    for signal in [SIGINT, SIGQUIT] {
        // without it only the look at a ctrl-c can come too late
        let _ = signal_hook::flag::register(signal, Arc::clone(&IS_UNSEEN));
    }
    std::thread::spawn(move || {
        for signal in signals.forever() {
            if IS_LENT.load(Ordering::SeqCst) && matches!(signal, SIGINT | SIGQUIT) {
                IS_UNSEEN.store(false, Ordering::SeqCst);
                continue;
            }
            let _busy = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
            give_back();
            if let Some(folder) = REST.lock().unwrap_or_else(PoisonError::into_inner).take() {
                let _ = std::fs::remove_dir_all(folder);
            }
            std::process::exit(128 + signal);
        }
    });
}

// ---- drawing

/// Turns cells into what the terminal understands.
#[derive(Default)]
struct Painter {
    waiting: String,
    cursor: Position,
}

impl Painter {
    /// Always as a sequence. `queue!` would ask Windows, and change its console at once and not in this order.
    fn add(&mut self, command: impl Command) -> io::Result<()> {
        command.write_ansi(&mut self.waiting).map_err(io::Error::other)
    }
}

impl Backend for Painter {
    type Error = io::Error;

    fn draw<'a, Cells: Iterator<Item = (u16, u16, &'a Cell)>>(&mut self, cells: Cells) -> io::Result<()> {
        let mut next = None;
        let mut pen = Cell::default();
        self.add(SetAttribute(Attribute::Reset))?;
        for (x, y, cell) in cells {
            if next != Some((x, y)) {
                self.add(MoveTo(x, y))?;
            }
            next = Some((x + 1, y));
            if cell.modifier != pen.modifier {
                // nothing switches only one of them off on every terminal
                self.add(SetAttribute(Attribute::Reset))?;
                (pen.fg, pen.bg) = (Color::Reset, Color::Reset);
                for (modifier, attribute) in ATTRIBUTES {
                    if cell.modifier.contains(modifier) {
                        self.add(SetAttribute(attribute))?;
                    }
                }
                pen.modifier = cell.modifier;
            }
            if cell.fg != pen.fg {
                self.add(SetForegroundColor(ink(cell.fg)))?;
                pen.fg = cell.fg;
            }
            if cell.bg != pen.bg {
                self.add(SetBackgroundColor(ink(cell.bg)))?;
                pen.bg = cell.bg;
            }
            self.add(Print(cell.symbol()))?;
        }
        self.add(SetAttribute(Attribute::Reset))
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        self.add(Hide)
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        self.add(Show)
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        // some terminals never answer this question, and nobody else moves the cursor
        Ok(self.cursor)
    }

    fn set_cursor_position<Place: Into<Position>>(&mut self, place: Place) -> io::Result<()> {
        self.cursor = place.into();
        self.add(MoveTo(self.cursor.x, self.cursor.y))
    }

    fn clear(&mut self) -> io::Result<()> {
        self.clear_region(ClearType::All)
    }

    fn clear_region(&mut self, region: ClearType) -> io::Result<()> {
        let region = match region {
            ClearType::All => terminal::ClearType::All,
            ClearType::AfterCursor => terminal::ClearType::FromCursorDown,
            ClearType::BeforeCursor => terminal::ClearType::FromCursorUp,
            ClearType::CurrentLine => terminal::ClearType::CurrentLine,
            ClearType::UntilNewLine => terminal::ClearType::UntilNewLine,
        };
        self.add(Clear(region))
    }

    fn size(&self) -> io::Result<Size> {
        terminal::size().map(Size::from)
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        Ok(WindowSize {
            columns_rows: self.size()?,
            pixels: Size::default(),
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut output = stdout().lock();
        output.write_all(self.waiting.as_bytes())?;
        self.waiting.clear();
        output.flush()
    }
}

const ATTRIBUTES: [(Modifier, Attribute); 4] = [
    (Modifier::BOLD, Attribute::Bold),
    (Modifier::ITALIC, Attribute::Italic),
    (Modifier::UNDERLINED, Attribute::Underlined),
    (Modifier::REVERSED, Attribute::Reverse),
];

/// Only the colours that the themes have.
fn ink(colour: Color) -> Ink {
    match colour {
        Color::Rgb(r, g, b) => Ink::Rgb { r, g, b },
        Color::Indexed(index) => Ink::AnsiValue(index),
        Color::Red => Ink::DarkRed,
        Color::Green => Ink::DarkGreen,
        Color::Yellow => Ink::DarkYellow,
        Color::Magenta => Ink::DarkMagenta,
        Color::Cyan => Ink::DarkCyan,
        Color::DarkGray => Ink::DarkGrey,
        _ => Ink::Reset,
    }
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let byte = |place: usize| u32::from(group.get(place).copied().unwrap_or(0));
        let number = byte(0) << 16 | byte(1) << 8 | byte(2);
        for place in 0..4 {
            let letter = LETTERS.get((number >> (18 - 6 * place) & 63) as usize);
            let is_filled = place <= group.len();
            text.push(letter.filter(|_| is_filled).map_or('=', |letter| char::from(*letter)));
        }
    }
    text
}

// ---- the colours of the terminal

/// The background of the terminal and the colour of its letters, if it tells them.
#[cfg(unix)]
pub(super) fn ask_for_colours() -> Option<(Rgb, Rgb)> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use std::io::Read;
    // every terminal answers the last question, so this time only passes if nobody is there
    const LONGEST: Duration = Duration::from_secs(1);
    const QUESTIONS: &[u8] = b"\x1b]10;?\x1b\\\x1b]11;?\x1b\\\x1b[c";

    let mut terminal = std::fs::File::options().read(true).write(true).open("/dev/tty").ok()?;
    terminal::enable_raw_mode().ok()?;
    let mut answers = Vec::new();
    let end = Instant::now() + LONGEST;
    let mut ask = || -> io::Result<()> {
        terminal.write_all(QUESTIONS)?;
        while !has_last_answer(&answers) {
            let left = Timespec::try_from(end.saturating_duration_since(Instant::now())).map_err(io::Error::other)?;
            if poll(&mut [PollFd::new(&terminal, PollFlags::IN)], Some(&left))? == 0 {
                break;
            }
            let mut piece = [0; 256];
            match terminal.read(&mut piece)? {
                0 => break,
                count => answers.extend(piece.iter().take(count)),
            }
        }
        Ok(())
    };
    let asked = ask();
    let _ = terminal::disable_raw_mode();
    asked.ok()?;
    read_colours(&answers)
}

#[cfg(not(unix))]
pub(super) fn ask_for_colours() -> Option<(Rgb, Rgb)> {
    None
}

/// True if there is an answer such as `ESC [ ? 6 c`.
#[cfg(any(unix, test))]
fn has_last_answer(answers: &[u8]) -> bool {
    let start = answers.windows(3).position(|piece| piece == b"\x1b[?");
    start.is_some_and(|start| answers.iter().skip(start).any(|byte| *byte == b'c'))
}

#[cfg(any(unix, test))]
fn read_colours(answers: &[u8]) -> Option<(Rgb, Rgb)> {
    let answers = String::from_utf8_lossy(answers);
    let colour = |number: &str| {
        let (_, rest) = answers.split_once(&format!("\x1b]{number};rgb:"))?;
        let mut parts = rest.split(|letter: char| !letter.is_ascii_hexdigit()).map(|part| {
            // one to four digits, and more of them only make the number more exact
            let number = u32::from_str_radix(part.get(..4).unwrap_or(part), 16).ok()?;
            let most = (1 << (4 * part.len().min(4))) - 1;
            u8::try_from(number * 255 / most).ok()
        });
        Some((parts.next()??, parts.next()??, parts.next()??))
    };
    Some((colour("11")?, colour("10")?))
}

/// Takes an answer out of what was typed, if it comes so late that it looks like keys.
#[derive(Default)]
pub(super) struct LateAnswer {
    is_open: bool,
}

impl LateAnswer {
    pub(super) fn is_part(&mut self, event: &Event) -> bool {
        let Event::Key(key) = event else {
            return false;
        };
        let has_alt = key.modifiers.contains(KeyModifiers::ALT);
        let is_colour = |letter: char| letter.is_ascii_hexdigit() || ";rgb:/".contains(letter);
        match key.code {
            KeyCode::Char(']') if has_alt => {
                self.is_open = true;
                true
            }
            KeyCode::Char(letter) if self.is_open => {
                let is_end = has_alt && letter == '\\' || key.modifiers.contains(KeyModifiers::CONTROL);
                let is_part = is_end || is_colour(letter);
                self.is_open = is_part && !is_end;
                is_part
            }
            _ => {
                self.is_open = false;
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyEvent;

    #[cfg(unix)]
    #[test]
    fn the_terminal_is_not_taken_back_before_a_ctrl_c_was_seen() {
        IS_UNSEEN.store(true, Ordering::SeqCst);
        let late = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(50));
            IS_UNSEEN.store(false, Ordering::SeqCst);
        });
        lend(Path::new("there-is-no-such-file"), || ());
        assert!(!IS_UNSEEN.load(Ordering::SeqCst));
        late.join().unwrap();
    }

    #[test]
    fn base64_is_right_for_every_length() {
        for (text, expected) in [
            ("", ""),
            ("a", "YQ=="),
            ("ab", "YWI="),
            ("abc", "YWJj"),
            ("abcd", "YWJjZA=="),
            ("äö?>", "w6TDtj8+"),
        ] {
            assert_eq!(base64(text.as_bytes()), expected);
        }
    }

    #[test]
    fn the_answer_of_a_terminal_is_read() {
        let answers = b"\x1b]10;rgb:d8d8/dada/d8d8\x1b\\\x1b]11;rgb:1d/1f/21\x07\x1b[?62;4c";
        assert!(has_last_answer(answers));
        assert_eq!(read_colours(answers), Some(((0x1d, 0x1f, 0x21), (0xd8, 0xda, 0xd8))));
        assert!(!has_last_answer(b"\x1b]10;rgb:cccc/cccc/cccc\x1b\\"));
        assert_eq!(read_colours(b"\x1b[?6c"), None);
        assert_eq!(read_colours(b"\x1b]11;rgb:zz/1/1\x07\x1b]10;rgb:1/1/1\x07"), None);
    }

    #[test]
    fn a_late_answer_is_no_key() {
        let mut late = LateAnswer::default();
        let key = |letter, modifiers| Event::Key(KeyEvent::new(KeyCode::Char(letter), modifiers));
        assert!(!late.is_part(&key('d', KeyModifiers::NONE)));
        assert!(late.is_part(&key(']', KeyModifiers::ALT)));
        assert!(
            "11;rgb:1d1d/1f1f/2121"
                .chars()
                .all(|letter| late.is_part(&key(letter, KeyModifiers::NONE)))
        );
        assert!(late.is_part(&key('\\', KeyModifiers::ALT)));
        assert!(!late.is_part(&key('d', KeyModifiers::NONE)));
        assert!(late.is_part(&key(']', KeyModifiers::ALT)));
        assert!(!late.is_part(&key('s', KeyModifiers::NONE)));
        assert!(!late.is_part(&key('d', KeyModifiers::NONE)));
    }

    #[test]
    fn cells_become_the_sequences_of_a_terminal() {
        let mut painter = Painter::default();
        let mut cell = Cell::default();
        cell.set_char('a').set_fg(Color::Rgb(1, 2, 3));
        let bold = {
            let mut bold = cell.clone();
            bold.modifier = Modifier::BOLD;
            bold
        };
        painter
            .draw([(4, 1, &cell), (5, 1, &bold), (9, 1, &bold)].into_iter())
            .unwrap();
        assert_eq!(
            painter.waiting,
            "\x1b[0m\x1b[2;5H\x1b[38;2;1;2;3ma\x1b[0m\x1b[1m\x1b[38;2;1;2;3ma\x1b[2;10Ha\x1b[0m"
        );
    }
}
