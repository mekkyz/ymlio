//! The view in a pseudo terminal, for what only a terminal can show. Keys and pages are tested in `src/view/tests`.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a test may panic")]

use confq::view::{Options, choose, open};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{Pid, Signal, kill_process};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{Winsize, tcsetwinsize};
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SHOP: &str = "\
# the shop
name: shop
services:
  web:
    image: nginx:1.27 # staging
    debug: no
  db:
    image: postgres:17
";

/// Names the file for the copy of this program that runs in the terminal.
const OPENS: &str = "CONFQ_TEST_OPENS";
/// Long enough for a computer that is busy with other things.
const PATIENCE: Duration = Duration::from_secs(30);

/// This is not a test of its own: the others start this program once more with a file, and then the view is here.
#[test]
fn opens_the_file_of_another_test() {
    let Some(file) = std::env::var_os(OPENS) else { return };
    let options = Options::with_history();
    let file = if file.is_empty() {
        choose(&options).unwrap()
    } else {
        Some(PathBuf::from(file))
    };
    if let Some(file) = file
        && let Err(problem) = open(&file, &options)
    {
        eprintln!("{problem}");
        std::process::exit(2);
    }
}

// ---- a terminal

/// The letters on the screen, and which modes the program has switched on.
struct Screen {
    cells: Vec<Vec<char>>,
    row: usize,
    column: usize,
    modes: Vec<String>,
    raw: Vec<u8>,
    /// Where the sequences start that are not complete yet.
    read: usize,
}

impl Screen {
    fn new(width: u16, height: u16) -> Screen {
        Screen {
            cells: vec![vec![' '; width.into()]; height.into()],
            row: 0,
            column: 0,
            modes: Vec::new(),
            raw: Vec::new(),
            read: 0,
        }
    }

    fn text(&self) -> String {
        let lines = self
            .cells
            .iter()
            .map(|line| line.iter().collect::<String>().trim_end().to_string());
        lines.collect::<Vec<_>>().join("\n")
    }

    fn take(&mut self, bytes: &[u8]) {
        self.raw.extend(bytes);
        let open = self.raw[self.read..].to_vec();
        let valid = match std::str::from_utf8(&open) {
            Ok(text) => text,
            Err(error) => std::str::from_utf8(&open[..error.valid_up_to()]).unwrap(),
        };
        let mut rest = valid;
        while let Some(letter) = rest.chars().next() {
            let used = if letter == '\x1b' {
                let Some(length) = self.sequence(rest) else { break };
                length
            } else {
                self.letter(letter);
                letter.len_utf8()
            };
            rest = rest.get(used..).unwrap();
            self.read += used;
        }
    }

    fn letter(&mut self, letter: char) {
        match letter {
            '\r' => self.column = 0,
            '\n' => {
                self.row += 1;
                if self.row >= self.cells.len() {
                    self.row = self.cells.len() - 1;
                    self.cells.remove(0);
                    self.cells.push(vec![' '; self.cells[0].len()]);
                }
            }
            letter => {
                if let Some(cell) = self.cells.get_mut(self.row).and_then(|line| line.get_mut(self.column)) {
                    *cell = letter;
                }
                self.column += 1;
            }
        }
    }

    /// Does what a sequence means and returns its length, `None` if its end is not there yet.
    fn sequence(&mut self, text: &str) -> Option<usize> {
        let kind = text.chars().nth(1)?;
        if kind == ']' || kind == 'P' {
            let end = [text.find('\x07').map(|at| at + 1), text.find("\x1b\\").map(|at| at + 2)];
            return end.into_iter().flatten().min();
        }
        if kind != '[' {
            return Some(1 + kind.len_utf8());
        }
        let end = text
            .char_indices()
            .skip(2)
            .find(|(_, letter)| ('@'..='~').contains(letter))?;
        let parameters = text.get(2..end.0).unwrap();
        let number = |place: usize| {
            let part = parameters.split(';').nth(place).unwrap_or_default();
            part.parse::<usize>().unwrap_or(1).max(1) - 1
        };
        match end.1 {
            'H' => (self.row, self.column) = (number(0), number(1)),
            'J' => self.cells.iter_mut().for_each(|line| line.fill(' ')),
            'h' => self.modes.push(parameters.into()),
            'l' => self.modes.retain(|mode| mode != parameters),
            _ => {}
        }
        Some(end.0 + 1)
    }
}

struct Terminal {
    side: Option<File>,
    /// Tells the thread that reads the screen to let the terminal go.
    is_closed: Arc<AtomicBool>,
    /// True as soon as the terminal has said its colours.
    has_answered: Arc<AtomicBool>,
    screen: Arc<Mutex<Screen>>,
    child: Child,
    folder: PathBuf,
}

/// What a test wants to be different.
struct Wish<'w> {
    text: &'w str,
    /// The program that runs in the terminal, with `VIEW` for this one.
    shell: Option<&'w str>,
    variables: &'w [(&'w str, &'w str)],
    /// What the terminal says about its colours, and how long it thinks about it.
    answer: Option<(&'static str, Duration)>,
}

impl Default for Wish<'_> {
    fn default() -> Self {
        Wish {
            text: SHOP,
            shell: None,
            variables: &[],
            answer: Some((DARK, Duration::ZERO)),
        }
    }
}

const DARK: &str = "\x1b]10;rgb:d8d8/dada/d8d8\x1b\\\x1b]11;rgb:1d1d/1f1f/2121\x1b\\\x1b[?6c";
const LIGHT: &str = "\x1b]10;rgb:2424/2929/2e2e\x07\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[?62;22c";

impl Terminal {
    fn new() -> Terminal {
        Terminal::with(&Wish::default())
    }

    fn with(wish: &Wish) -> Terminal {
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("confq-terminal-{}-{number}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("shop.yml"), wish.text).unwrap();

        let side = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC).unwrap();
        grantpt(&side).unwrap();
        unlockpt(&side).unwrap();
        let name = std::ffi::OsString::from_vec(ptsname(&side, Vec::new()).unwrap().into_bytes());
        resize(&side, 80, 24);
        let other = File::options().read(true).write(true).open(name).unwrap();
        let itself = std::env::current_exe().unwrap();
        // with one thread the name of the test is in front of the first line
        let itself = format!(
            "{} --exact opens_the_file_of_another_test --nocapture --test-threads=2",
            itself.display()
        );
        let command = wish.shell.unwrap_or("exec VIEW").replace("VIEW", &itself);
        // the terminal belongs to the program, so that it hears when the terminal is closed
        let child = Command::new("setsid")
            .args(["--ctty", "sh", "-c", &command])
            .current_dir(&folder)
            .env_clear()
            .envs([
                ("TERM", "xterm-256color"),
                ("COLORTERM", "truecolor"),
                ("PATH", "/usr/bin:/bin"),
                (OPENS, "shop.yml"),
            ])
            .env("TMPDIR", &folder)
            .env("HOME", env!("CARGO_TARGET_TMPDIR"))
            .envs(wish.variables.iter().copied())
            .stdin(Stdio::from(other.try_clone().unwrap()))
            .stdout(Stdio::from(other.try_clone().unwrap()))
            .stderr(Stdio::from(other))
            .spawn()
            .unwrap();

        let screen = Arc::new(Mutex::new(Screen::new(80, 24)));
        let side = File::from(side);
        let is_closed = Arc::new(AtomicBool::new(false));
        let (shown, mut reader, answer) = (Arc::clone(&screen), side.try_clone().unwrap(), wish.answer);
        let is_over = Arc::clone(&is_closed);
        let has_answered = Arc::new(AtomicBool::new(false));
        let answered = Arc::clone(&has_answered);
        std::thread::spawn(move || {
            let mut bytes = [0; 4096];
            let moment = Timespec::try_from(Duration::from_millis(20)).unwrap();
            while !is_over.load(Ordering::SeqCst) {
                if poll(&mut [PollFd::new(&reader, PollFlags::IN)], Some(&moment)).unwrap() == 0 {
                    continue;
                }
                let Ok(count @ 1..) = reader.read(&mut bytes) else {
                    break;
                };
                let is_asked = bytes[..count].windows(3).any(|piece| piece == b"\x1b[c");
                shown.lock().unwrap().take(&bytes[..count]);
                if let Some((text, pause)) = answer.filter(|_| is_asked) {
                    std::thread::sleep(pause);
                    reader.write_all(text.as_bytes()).unwrap();
                    answered.store(true, Ordering::SeqCst);
                }
            }
        });
        Terminal {
            side: Some(side),
            is_closed,
            has_answered,
            screen,
            child,
            folder,
        }
    }

    fn type_keys(&mut self, keys: &str) -> &mut Terminal {
        self.side.as_mut().unwrap().write_all(keys.as_bytes()).unwrap();
        self
    }

    fn wait_until(&self, what: &str, is_there: impl Fn(&Screen) -> bool) -> &Terminal {
        let start = Instant::now();
        while !is_there(&self.screen.lock().unwrap()) {
            assert!(start.elapsed() < PATIENCE, "no {what:?} on\n{}", self.text());
            std::thread::sleep(Duration::from_millis(5));
        }
        self
    }

    fn wait_for(&mut self, text: &str) -> &mut Terminal {
        self.wait_until(text, |screen| screen.text().contains(text));
        self
    }

    fn text(&self) -> String {
        self.screen.lock().unwrap().text()
    }

    fn raw(&self) -> String {
        String::from_utf8_lossy(&self.screen.lock().unwrap().raw).into_owned()
    }

    /// Replaces the file at once, or the program could read half of it.
    fn write_outside(&self, text: &str) {
        let new = self.folder.join("new");
        std::fs::write(&new, text).unwrap();
        std::fs::rename(new, self.folder.join("shop.yml")).unwrap();
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.folder.join("shop.yml")).unwrap()
    }

    fn resize(&self, width: u16, height: u16) {
        let mut screen = self.screen.lock().unwrap();
        screen.cells = Screen::new(width, height).cells;
        drop(screen);
        resize(self.side.as_ref().unwrap(), width, height);
    }

    fn signal(&self, signal: Signal) {
        kill_process(Pid::from_child(&self.child), signal).unwrap();
    }

    fn wait_for_end(&mut self) -> ExitStatus {
        let start = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(start.elapsed() < PATIENCE, "still running with\n{}", self.text());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The program has given everything back that it has switched on.
    fn check_given_back(&self) {
        self.wait_until("the normal screen", |screen| {
            let is_on = |mode: &str| screen.modes.iter().any(|on| on.split(';').any(|on| on == mode));
            !["?1049", "?2004", "?1000", "?1002", "?1003", "?1006"]
                .into_iter()
                .any(is_on)
                && is_on("?25")
        });
    }

    fn files(&self) -> Vec<String> {
        let files = std::fs::read_dir(&self.folder).unwrap();
        let mut names: Vec<_> = files
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// What the editor `sh editor` does. The script finds the file in `$1`.
    fn write_editor(&self, script: &str) -> &Terminal {
        std::fs::write(self.folder.join("editor"), script).unwrap();
        self
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn resize(side: impl rustix::fd::AsFd, width: u16, height: u16) {
    let size = Winsize {
        ws_row: height,
        ws_col: width,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    tcsetwinsize(side, size).unwrap();
}

// ---- tests

#[test]
fn a_value_is_changed_and_written() {
    let mut terminal = Terminal::new();
    terminal
        .wait_for("shop.yml › name")
        .wait_for("a closed terminal loses them");
    terminal
        .type_keys("/web image\r")
        .wait_for("match 1 of 1")
        .type_keys("\r\x7f9")
        .wait_for("image: nginx:1.29 # sta");
    assert_eq!(terminal.file(), SHOP);
    terminal
        .type_keys("\r")
        .wait_for("is now nginx:1.29")
        .type_keys("s")
        .wait_for("save shop.yml?");
    terminal.type_keys("\r").wait_for("shop.yml is written").type_keys("q");
    assert!(terminal.wait_for_end().success());
    terminal.check_given_back();
    assert_eq!(terminal.file(), SHOP.replace("1.27", "1.29"));
    assert_eq!(terminal.files(), ["shop.yml"]);
}

#[test]
fn a_closed_terminal_ends_the_program_and_changes_nothing() {
    let mut terminal = Terminal::new();
    terminal
        .wait_for("› name")
        .type_keys("\r2\r")
        .wait_for("1 line changed");
    terminal.is_closed.store(true, Ordering::SeqCst);
    terminal.side = None;
    assert_eq!(terminal.wait_for_end().code(), Some(129));
    assert_eq!(terminal.file(), SHOP);
}

#[test]
fn a_stopped_program_gives_the_terminal_back() {
    for (signal, code) in [(Signal::TERM, 143), (Signal::INT, 130), (Signal::QUIT, 131)] {
        let mut terminal = Terminal::new();
        terminal.wait_for("› name").signal(signal);
        assert_eq!(terminal.wait_for_end().code(), Some(code));
        terminal.check_given_back();
    }
}

#[test]
fn the_view_follows_the_size_of_the_window() {
    let mut terminal = Terminal::new();
    terminal.wait_for("› name").resize(140, 40);
    terminal.wait_for("─ about this part ─").resize(39, 10);
    terminal.wait_for("this window is too small").resize(60, 12);
    terminal.wait_for("▾ services").wait_for("enter change").type_keys("q");
    assert!(terminal.wait_for_end().success());
}

#[test]
fn a_pasted_text_is_one_piece_and_no_keys() {
    let mut terminal = Terminal::new();
    terminal
        .wait_for("› name")
        .type_keys("\x1b[200~ddd\rq\x1b[201~")
        .wait_for("to paste a text, open a value");
    terminal
        .type_keys("\r\x15\x1b[200~a \"b\"\n\x1b[201~")
        .wait_for("name: a \"b\"")
        .type_keys("\r");
    terminal.wait_for("shop is now a \"b\"").type_keys("\x03\x03");
    assert!(terminal.wait_for_end().success());
    assert_eq!(terminal.file(), SHOP);
}

#[test]
fn the_mouse_chooses_and_drags() {
    let mut terminal = Terminal::new();
    terminal.wait_for("image  postgres");
    // rows and columns count from 1 here
    let text = terminal.text();
    let row = text.lines().position(|line| line.contains("image  postgres")).unwrap() + 1;
    let click = format!("\x1b[<0;12;{row}M\x1b[<0;12;{row}m");
    terminal.type_keys(&click).wait_for("› db › image");
    terminal
        .type_keys(&click)
        .type_keys(&click)
        .wait_for("change services.db.image");
    terminal.type_keys("\x1b").wait_for("nothing changed");
    terminal
        .type_keys("\x1b[<0;31;5M\x1b[<32;50;5M\x1b[<0;50;5m")
        .wait_until("a wider tree", |screen| screen.cells[5][49] == '│');
}

#[test]
fn colours_fit_the_terminal_and_stay_away_if_somebody_wants_none() {
    let has = |variables: &[(&str, &str)], answer, sequence: &str| {
        let wish = Wish {
            variables,
            answer,
            ..Wish::default()
        };
        let mut terminal = Terminal::with(&wish);
        terminal.wait_for("› name").wait_for("q quit");
        terminal.raw().contains(sequence)
    };
    let (dark, light) = (Some((DARK, Duration::ZERO)), Some((LIGHT, Duration::ZERO)));
    assert!(has(&[], dark, "\x1b[38;2;138;180;248m"));
    assert!(has(&[], light, "\x1b[38;2;11;87;164m"));
    assert!(has(&[("COLORTERM", "")], light, "\x1b[38;5;25m"));
    assert!(has(&[("COLORTERM", ""), ("TERM", "xterm")], None, "\x1b[38;5;6m"));
    for sequence in ["\x1b[38;", "\x1b[48;", "\x1b[3m"] {
        assert!(!has(&[("NO_COLOR", "1")], None, sequence), "{sequence:?}");
    }
}

#[test]
fn an_answer_that_comes_late_is_no_key() {
    let wish = Wish {
        answer: Some((DARK, Duration::from_millis(1500))),
        ..Wish::default()
    };
    let mut terminal = Terminal::with(&wish);
    terminal.wait_for("› name");
    terminal.wait_until("an answer", |_| terminal.has_answered.load(Ordering::SeqCst));
    terminal.type_keys("j").wait_for("› services").type_keys("q");
    assert!(terminal.wait_for_end().success());
}

#[test]
fn the_editor_of_the_person_gets_the_part_and_the_terminal() {
    let wish = Wish {
        variables: &[("EDITOR", "sh editor"), ("VISUAL", "")],
        ..Wish::default()
    };
    let mut terminal = Terminal::with(&wish);
    // ctrl-c in an editor is sent to every program of the terminal
    terminal.write_editor("cp \"$1\" seen; ls -l \"$1\" > rights; kill -INT $PPID; perl -pi -e s/1.27/1.28/ \"$1\"");
    terminal
        .wait_for("› name")
        .type_keys("/web\r\x1be")
        .wait_for("services.web is changed")
        .wait_for("nginx:1.28");
    let read = |name: &str| std::fs::read_to_string(terminal.folder.join(name)).unwrap();
    assert_eq!(read("seen"), "image: nginx:1.27 # staging\ndebug: no\n");
    assert!(read("rights").starts_with("-rw-------"), "{}", read("rights"));
    terminal.write_editor("echo 'image: [' > \"$1\"");
    terminal
        .type_keys("e")
        .wait_for("this does not fit")
        .write_editor("grep -q 'image: \\[$' \"$1\" && echo 'image: 5' > \"$1\"");
    terminal.type_keys("e").wait_for("image  5").write_editor("exit 3");
    terminal
        .type_keys("e")
        .wait_for("ended with an error (exit status 3), nothing changed");
    assert_eq!(terminal.files(), ["editor", "rights", "seen", "shop.yml"]);
}

#[test]
fn a_change_by_another_program_is_noticed() {
    let mut terminal = Terminal::new();
    terminal.wait_for("› name");
    terminal.write_outside(&SHOP.replace("shop\n", "store\n"));
    terminal
        .wait_for("another program has changed the file, here is the new one")
        .wait_for("name  store");
    terminal.type_keys("\r2\r").wait_for("1 line changed");
    terminal.write_outside(SHOP);
    terminal
        .wait_for("changed outside")
        .type_keys("s")
        .wait_for("changed by another program")
        .type_keys("r");
    terminal
        .wait_for("name was changed by both")
        .type_keys("\r")
        .wait_for("is written");
    assert_eq!(terminal.file(), SHOP.replace("name: shop", "name: store2"));
}

/// The page below the YAML is not YAML, so nothing of it may be repaired or changed.
#[test]
fn the_top_of_a_markdown_page_is_changed_and_the_rest_stays() {
    const PAGE: &str = "---\n\n# Hello\n\npassword: hunter2: x\n";
    let command = format!(
        "mv shop.yml shop.md; {} shop.md; mv shop.md shop.yml",
        env!("CARGO_BIN_EXE_confq")
    );
    let text = format!("---\ntitle: a\ntags: [x]\n{PAGE}");
    let wish = Wish {
        text: &text,
        shell: Some(&command),
        ..Wish::default()
    };
    let mut terminal = Terminal::with(&wish);
    terminal
        .wait_for("this is the YAML at the top")
        .type_keys("\rb\r")
        .wait_for("title: a is now ab")
        .type_keys("s")
        .wait_for("confq set shop.md title ab")
        .type_keys("\r")
        .wait_for("is written")
        .type_keys("q");
    assert_eq!(terminal.wait_for_end().code(), Some(0));
    assert!(!terminal.text().contains("hunter2"));
    assert_eq!(terminal.file(), format!("---\ntitle: ab\ntags: [x]\n{PAGE}"));
}

#[test]
fn a_markdown_page_without_yaml_is_not_opened() {
    let command = format!("mv shop.yml shop.md; exec {} shop.md", env!("CARGO_BIN_EXE_confq"));
    let wish = Wish {
        text: "# Hello\n\npassword: hunter2: x\n",
        shell: Some(&command),
        ..Wish::default()
    };
    let mut terminal = Terminal::with(&wish);
    terminal.wait_for("this Markdown file has no YAML at the top");
    assert!(!terminal.text().contains("hunter2"));
    assert_eq!(terminal.wait_for_end().code(), Some(2));
}

#[test]
fn the_older_values_come_from_git() {
    let wish = Wish {
        shell: Some("git init -q; git add -A; git commit -q -m first; perl -pi -e s/1.27/1.28/ shop.yml; VIEW"),
        variables: &[
            ("GIT_AUTHOR_NAME", "Alice"),
            ("GIT_AUTHOR_EMAIL", "alice@example.org"),
            ("GIT_COMMITTER_NAME", "Alice"),
            ("GIT_COMMITTER_EMAIL", "alice@example.org"),
        ],
        ..Wish::default()
    };
    let mut terminal = Terminal::with(&wish);
    terminal
        .wait_for("› name")
        .type_keys("/image: nginx\r")
        .type_keys("\x1bh");
    terminal
        .wait_for("older values")
        .wait_for("nginx:1.27 → nginx:1.28")
        .wait_for("added    nginx:1.27");
    // a letter right after the escape would be one key together with it
    terminal
        .type_keys("\x1b")
        .wait_until("the tree again", |screen| !screen.text().contains("older values"));
    terminal.type_keys("q");
    assert!(terminal.wait_for_end().success());
}

#[test]
fn a_simple_terminal_gets_questions_and_answers() {
    for variables in [[("TERM", "dumb")], [("CONFQ_PLAIN", "1")], [("YMLIO_PLAIN", "1")]] {
        let wish = Wish {
            variables: &variables,
            ..Wish::default()
        };
        let mut terminal = Terminal::with(&wish);
        terminal
            .wait_for("shop.yml, 8 lines, 1 trap.")
            .wait_for(">")
            .type_keys("path services.web.debug\n");
        terminal
            .wait_for("services.web.debug, line 6: debug: no, trap: ")
            .type_keys("text no\n")
            .wait_for("is now \"no\"");
        terminal
            .type_keys("save\n")
            .wait_for("Write the file? yes or no >")
            .type_keys("yes\n")
            .wait_for("is written");
        terminal.type_keys("quit\n");
        assert!(terminal.wait_for_end().success());
        assert!(!terminal.raw().contains('\x1b'), "{:?}", terminal.raw());
        assert_eq!(terminal.file(), SHOP.replace("no\n", "\"no\"\n"));
    }
}

#[test]
fn standard_input_is_shown_and_keys_still_work() {
    let wish = Wish {
        shell: Some("cat shop.yml | VIEW"),
        variables: &[(OPENS, "-")],
        ..Wish::default()
    };
    let mut terminal = Terminal::with(&wish);
    terminal
        .wait_for("standard input › name")
        .type_keys("/db\r")
        .wait_for("› services › db")
        .type_keys("q");
    assert!(terminal.wait_for_end().success());
    terminal.check_given_back();
}

#[test]
fn a_file_is_chosen_and_opened() {
    let wish = Wish {
        variables: &[(OPENS, "")],
        ..Wish::default()
    };
    let mut terminal = Terminal::with(&wish);
    terminal
        .wait_for("which file?")
        .wait_for("1 YAML file")
        .wait_for("image: postgres:17")
        .type_keys("sho\r");
    terminal.wait_for("shop.yml › name").type_keys("q");
    assert!(terminal.wait_for_end().success());
    // a terminal without a second screen would keep the rest of the first page
    assert_eq!(terminal.raw().matches("\x1b[?1049h\x1b[2J").count(), 2);
    let mut terminal = Terminal::with(&wish);
    terminal.wait_for("which file?").type_keys("\x1b");
    assert!(terminal.wait_for_end().success());
    terminal.check_given_back();
}

#[test]
fn what_cannot_be_shown_is_said_in_a_sentence() {
    for (name, sentence) in [
        ("nothing.yml", "there is no file nothing.yml"),
        (".", ". is a folder"),
        ("wrong.yml", "is not UTF-8"),
    ] {
        let wish = Wish {
            shell: Some("printf 'a: \\377\\n' > wrong.yml; exec VIEW"),
            variables: &[(OPENS, name)],
            ..Wish::default()
        };
        let mut terminal = Terminal::with(&wish);
        terminal.wait_for(sentence);
        assert_eq!(terminal.wait_for_end().code(), Some(2));
    }
}
