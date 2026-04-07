//! The whole view without a terminal: keys go in, and the screen is read.

mod changing;
mod line_by_line;
mod looking;
mod mouse;
mod pages;
mod random_keys;
mod saving;

use super::app::{Mode, View};
use super::past::{Past, PastChange, PastCommit, PastQuestion};
use super::session::Session;
use super::theme::Theme;
use super::wild::{Paper, keys_of, play, play_input, take};
use super::{Options, plain};
use crossterm::event::{Event, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use ymlio_core::{Problem, ReadAs, Result, SetOptions, parse};

const SHOP: &str = "\
# The shop. Ask the platform team before you change ports.
name: shop

x-logging: &logging            # shared by all services
  driver: json-file
  options: {max-size: 10m, max-file: \"3\"}

services:
  web:
    image: nginx:1.27          # keep in step with staging
    ports:
      - \"8080:80\"
      - \"8443:443\"
    environment:
      TZ: Europe/Berlin
      DEBUG: no
    logging: *logging
  db:
    image: postgres:17
    command: |
      first
      second

volumes:
";

/// A view of one file in a folder of its own.
struct Player {
    view: View<Paper>,
    folder: PathBuf,
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn new_folder() -> PathBuf {
    static NUMBER: AtomicUsize = AtomicUsize::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("ymlio-view-{}-{number}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

impl Player {
    fn new(text: &str) -> Player {
        Player::with(text, (80, 24), Options::default())
    }

    fn with(text: &str, size: (u16, u16), options: Options) -> Player {
        Player::with_file("shop.yml", text, size, options)
    }

    fn with_file(name: &str, text: &str, (width, height): (u16, u16), options: Options) -> Player {
        let folder = new_folder();
        let file = folder.join(name);
        std::fs::write(&file, text).unwrap();
        let session = Session::new(Some(file), name.into(), text.into()).unwrap();
        let paper = Paper::new(width, height);
        let view = View::new(session, Theme::without_colours(), paper, options);
        let mut player = Player { view, folder };
        player.settle();
        player
    }

    /// Waits for every answer and draws the page.
    fn settle(&mut self) {
        while self.view.session.is_waiting() {
            self.view.session.take_answers();
        }
        self.view.draw().unwrap();
    }

    fn press(&mut self, keys: &str) -> &mut Player {
        for key in keys_of(keys) {
            self.take(Event::Key(key));
        }
        self
    }

    fn take(&mut self, event: Event) {
        take(&mut self.view, event);
    }

    fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
        self.take(Event::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }));
    }

    fn click(&mut self, column: u16, row: u16) {
        self.mouse(MouseEventKind::Down(MouseButton::Left), column, row);
        self.mouse(MouseEventKind::Up(MouseButton::Left), column, row);
    }

    /// Lets the last click be so new that the next one is the second of two.
    fn hurry(&mut self) {
        let clicked = self.view.layout.clicked.as_mut().unwrap();
        clicked.0 = Instant::now() + Duration::from_secs(60);
    }

    /// Clicks on a word of the screen.
    fn click_on(&mut self, word: &str) {
        let screen = self.screen();
        let (row, line) = screen
            .lines()
            .enumerate()
            .find(|(_, line)| line.contains(word))
            .unwrap();
        let before = line.split(word).next().unwrap();
        let column = super::pen::width16(before);
        self.click(column, u16::try_from(row).unwrap());
    }

    fn screen(&self) -> String {
        let buffer = self.view.surface.terminal.backend().buffer();
        let lines = buffer.content().chunks(usize::from(buffer.area.width));
        let read = |cells: &[ratatui_core::buffer::Cell]| {
            let mut line = String::new();
            let mut covered = 0;
            for cell in cells {
                // a wide letter covers the cell after it
                if covered == 0 {
                    line.push_str(cell.symbol());
                    covered = super::pen::width(cell.symbol()).max(1);
                }
                covered -= 1;
            }
            line.trim_end().to_string()
        };
        lines.map(read).collect::<Vec<_>>().join("\n")
    }

    fn has(&mut self, text: &str) -> &mut Player {
        assert!(self.screen().contains(text), "no {text:?} on\n{}", self.screen());
        self
    }

    fn has_not(&mut self, text: &str) -> &mut Player {
        assert!(!self.screen().contains(text), "{text:?} is on\n{}", self.screen());
        self
    }

    fn here(&self) -> String {
        let session = &self.view.session;
        session
            .here
            .map(|here| session.outline.path_for_people(here))
            .unwrap_or_default()
    }

    fn text(&self) -> &str {
        &self.view.session.outline.text
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.folder.join("shop.yml")).unwrap()
    }

    fn wait_for_past(&mut self) {
        while let Mode::Past(page) = &mut self.view.mode
            && page.is_waiting()
        {
            page.take_answer();
            std::thread::yield_now();
        }
    }

    /// Writes the file as another program would do it.
    fn write_outside(&mut self, text: &str) {
        let file = self.folder.join("shop.yml");
        let before = std::fs::metadata(&file).unwrap().modified().unwrap();
        std::fs::write(&file, text).unwrap();
        // the clock of a disk can stand still for some milliseconds
        let file = std::fs::File::options().write(true).open(&file).unwrap();
        file.set_modified(before + Duration::from_secs(1)).unwrap();
        let is_looking = matches!(self.view.mode, Mode::Look);
        self.view.session.look_outside(is_looking);
        self.settle();
    }
}

/// Does what the commands do, without the program.
fn run_commands(text: &str, commands: &[String]) -> Result<String> {
    let mut text = text.to_string();
    for command in commands {
        let words = shell_words(command);
        let mut words = words.iter().map(String::as_str).skip(1).peekable();
        let name = words.next().unwrap();
        let mut options = SetOptions::default();
        let (mut document, mut is_whole) = (0, false);
        while let Some(option) = words.next_if(|word| word.starts_with("--")) {
            match option {
                "--text" => options.read_as = ReadAs::Text,
                "--yaml" => options.read_as = ReadAs::Yaml,
                "--create" => options.creates_path = true,
                "--whole" => is_whole = true,
                "--" => break,
                "--document" => document = words.next().unwrap().parse::<usize>().unwrap() - 1,
                other => panic!("{other}"),
            }
        }
        words.next().unwrap();
        let tree = parse(&text);
        let mut editor = ymlio_core::Editor::new(&tree)?;
        if is_whole {
            editor.delete_document(document)?;
        }
        while let Some(path) = words.next() {
            match name {
                "set" => editor.set(document, &path.parse()?, words.next().unwrap(), options)?,
                "delete" => editor.delete(document, &path.parse()?)?,
                other => panic!("{other}"),
            };
        }
        text = editor.finish()?.text;
    }
    Ok(text)
}

fn shell_words(command: &str) -> Vec<String> {
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    let command = command.replace("\\\n", " ");
    let mut letters = command.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '\'' | '"' if quote.is_none_or(|quote| quote == letter) => {
                quote = quote.is_none().then_some(letter);
                word.get_or_insert_default();
            }
            '\\' if quote.is_none() => word.get_or_insert_default().extend(letters.next()),
            ' ' | '\n' if quote.is_none() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    words
}

fn stand_in(question: &PastQuestion) -> Result<Past> {
    if question.path == "name" {
        return Err(Problem::new(
            "no-repository",
            "this file is in no repository",
            "git init starts one",
        ));
    }
    let change = |id: &str, old: Option<&str>, new: &str| PastChange {
        commit: Some(PastCommit {
            id: id.repeat(40),
            author: "Alice".into(),
            date: "2026-12-01T10:00:00+01:00".into(),
            subject: format!("set {} to {new}", question.path),
        }),
        kind: if old.is_some() { "changed" } else { "added" }.into(),
        old: old.map(String::from),
        new: Some(new.into()),
        place: None,
    };
    Ok(Past {
        changes: vec![
            change("a", Some("nginx:1.26"), "nginx:1.27"),
            PastChange {
                place: Some("web.picture".into()),
                ..change("b", None, "nginx:1.26")
            },
        ],
        notes: vec!["the history ends at a shallow copy".into()],
    })
}
