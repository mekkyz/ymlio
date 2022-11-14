//! The program without a file: the YAML files below this folder, with a look into each one.

use super::Options;
use super::field::Field;
use super::look::{FileLine, Key, Layout, first_row, foot};
use super::outline::Outline;
use super::pen::{Pen, clean, width, width16};
use super::search::{has, words_of};
use super::terminal::{LateAnswer, Screen, Surface};
use super::theme::Theme;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ratatui_core::style::Style;
use ratatui_core::terminal::Frame;
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use ymlio_core::{is_yaml_name, parse};

/// Folders that are full of files which nobody writes by hand.
const LEFT_OUT: [&str; 8] = [
    ".git",
    ".hg",
    ".svn",
    ".tox",
    ".venv",
    "node_modules",
    "target",
    "__pycache__",
];

/// The YAML files below a folder, the closest ones first. It stops early in a huge folder.
pub(super) fn files(start: &Path) -> Vec<PathBuf> {
    const MOST_FILES: usize = 5000;
    const DEEPEST: usize = 8;
    const LONGEST: Duration = Duration::from_millis(500);
    let begin = Instant::now();
    let mut found = Vec::new();
    let mut open = VecDeque::from([(PathBuf::new(), 0)]);
    while let Some((folder, depth)) = open.pop_front() {
        let Ok(entries) = std::fs::read_dir(start.join(&folder)) else {
            continue;
        };
        let (mut files, mut folders) = (Vec::new(), Vec::new());
        for entry in entries.flatten() {
            let name = entry.file_name();
            // a link to a folder could lead around in a circle
            let Ok(kind) = entry.file_type() else { continue };
            let is_file = kind.is_file() || kind.is_symlink() && entry.path().is_file();
            if kind.is_dir() && !LEFT_OUT.iter().any(|left_out| name == *left_out) {
                folders.push(folder.join(name));
            } else if is_file && name.to_str().is_some_and(is_yaml_name) {
                files.push(folder.join(name));
            }
        }
        files.sort();
        folders.sort();
        found.append(&mut files);
        if found.len() >= MOST_FILES || begin.elapsed() > LONGEST {
            break;
        }
        if depth < DEEPEST {
            open.extend(folders.into_iter().map(|folder| (folder, depth + 1)));
        }
    }
    found.truncate(MOST_FILES);
    found
}

/// What somebody sees without a terminal to choose in, or without any YAML file.
pub(super) fn start_page(files: &[PathBuf]) -> String {
    const MOST_SHOWN: usize = 8;
    let mut page = String::from(
        "ymlio takes YAML files apart and puts them together again.\nWhat you do not touch stays as it is.\n\n",
    );
    if files.is_empty() {
        page.push_str("There is no YAML file in this folder or below it.\n\n");
    } else {
        page.push_str("YAML files here:\n");
        for file in files.iter().take(MOST_SHOWN) {
            page.push_str(&format!("  {}\n", clean(&file.to_string_lossy())));
        }
        if files.len() > MOST_SHOWN {
            page.push_str(&format!("  and {} more\n", files.len() - MOST_SHOWN));
        }
        page.push('\n');
    }
    let first = files
        .first()
        .map_or("compose.yml".into(), |file| file.to_string_lossy());
    let call = format!("ymlio {}", super::commands::quoted(&clean(&first)));
    let room = width(&call).max(12);
    page.push_str(&format!(
        "  {call}{}   look around in it and change it\n",
        " ".repeat(room - width(&call))
    ));
    page.push_str(&format!(
        "  ymlio --help{}   all commands, with examples\n",
        " ".repeat(room - 12)
    ));
    page
}

pub(super) struct Chooser<'f> {
    all: &'f [PathBuf],
    /// The numbers of the files that have the typed words.
    shown: Vec<usize>,
    field: Field,
    row: usize,
    top: usize,
    /// What the files hold that were looked at.
    known: HashMap<usize, Outline>,
    layout: Layout,
    /// The columns of the list.
    list: u16,
}

/// What a key has decided.
#[derive(PartialEq, Eq, Debug)]
pub(super) enum Choice {
    None,
    Quit,
    File(PathBuf),
}

impl<'f> Chooser<'f> {
    pub(super) fn new(all: &'f [PathBuf]) -> Chooser<'f> {
        Chooser {
            all,
            shown: (0..all.len()).collect(),
            field: Field::default(),
            row: 0,
            top: 0,
            known: HashMap::new(),
            layout: Layout::default(),
            list: 0,
        }
    }

    fn filter(&mut self) {
        let words = words_of(self.field.text());
        let files = self.all.iter().enumerate();
        let fitting = files.filter(|(_, file)| {
            let name = file.to_string_lossy();
            words.iter().all(|word| has(&name, word))
        });
        self.shown = fitting.map(|(number, _)| number).collect();
        self.row = 0;
    }

    fn chosen(&self) -> Choice {
        let file = self.shown.get(self.row).and_then(|number| self.all.get(*number));
        file.map_or(Choice::None, |file| Choice::File(file.clone()))
    }

    fn go_to(&mut self, row: usize) {
        self.row = row.min(self.shown.len().saturating_sub(1));
    }

    pub(super) fn take(&mut self, event: &Event) -> Choice {
        const PAGE: usize = 15;
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => match key.code {
                KeyCode::Esc => return Choice::Quit,
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return Choice::Quit,
                KeyCode::Enter => return self.chosen(),
                KeyCode::Down | KeyCode::Tab => self.go_to(self.row + 1),
                KeyCode::Up | KeyCode::BackTab => self.go_to(self.row.saturating_sub(1)),
                KeyCode::PageDown => self.go_to(self.row + PAGE),
                KeyCode::PageUp => self.go_to(self.row.saturating_sub(PAGE)),
                _ => {
                    let before = self.field.text().to_string();
                    self.field.press(key);
                    if self.field.text() != before {
                        self.filter();
                    }
                }
            },
            Event::Paste(text) => {
                self.field.insert(text.trim_end());
                self.filter();
            }
            Event::Mouse(mouse) => match mouse.kind {
                MouseEventKind::ScrollDown => self.go_to(self.row + 1),
                MouseEventKind::ScrollUp => self.go_to(self.row.saturating_sub(1)),
                MouseEventKind::Down(MouseButton::Left) => return self.click(mouse.column, mouse.row),
                _ => {}
            },
            _ => {}
        }
        Choice::None
    }

    fn click(&mut self, x: u16, y: u16) -> Choice {
        if y == self.layout.foot_row {
            let key = self.layout.foot.iter().find(|(place, _)| place.contains(&x));
            return match key.map(|(_, key)| *key) {
                Some(key) => self.take(&Event::Key(key)),
                None => Choice::None,
            };
        }
        let row = self.top + usize::from(y.saturating_sub(1));
        if x >= self.list || y == 0 || row >= self.shown.len() {
            return Choice::None;
        }
        // the second click opens the file
        if row == self.row {
            return self.chosen();
        }
        self.row = row;
        Choice::None
    }

    /// Reads the start of the chosen file once.
    fn look_into_file(&mut self) {
        const START: u64 = 100_000;
        let Some(number) = self.shown.get(self.row).copied() else {
            return;
        };
        let all = self.all;
        self.known.entry(number).or_insert_with(|| {
            let mut bytes = Vec::new();
            let file = all.get(number).map(File::open);
            if let Some(Ok(file)) = file {
                let _ = file.take(START).read_to_end(&mut bytes);
            }
            Outline::new(&parse(&String::from_utf8_lossy(&bytes)))
        });
    }

    pub(super) fn draw(&mut self, frame: &mut Frame, theme: &Theme) {
        self.look_into_file();
        let (width, height) = (frame.area().width, frame.area().height);
        if width < 30 || height < 4 {
            return;
        }
        let mut pen = Pen {
            buffer: frame.buffer_mut(),
        };
        let bar = theme.bar;
        self.list = (width * 2 / 5).clamp(20, 60);
        pen.fill(0..width, 0, bar);
        let x = pen.put(1, 0, width, "which file?  ", theme.accent.patch(bar));
        let count = match (self.field.text().is_empty(), self.all.len()) {
            (true, 1) => "1 YAML file".into(),
            (true, count) => format!("{count} YAML files"),
            (false, count) => format!("{} of {count}", self.shown.len()),
        };
        pen.put_right(x, 0, width - 1, &count, theme.faint.patch(bar));
        let end = width.saturating_sub(width16(&count) + 3);
        pen.put(x, 0, end, self.field.text(), theme.base.patch(bar));
        let cursor = (x + width16(self.field.before_cursor())).min(end);
        let room = usize::from(height - 2);
        self.top = first_row(self.top, self.row, room, self.shown.len());
        self.draw_list(&mut pen, theme, 1..height - 1);
        let outline = self.shown.get(self.row).and_then(|number| self.known.get(number));
        if let Some(outline) = outline {
            for (line, y) in (0..outline.line_count()).zip(1..height - 1) {
                FileLine {
                    outline,
                    line,
                    background: Style::new(),
                    left: 0,
                    marked: Vec::new(),
                }
                .draw(&mut pen, theme, self.list + 2, y, width);
            }
        }
        let keys = vec![
            Key::new("enter", "open", KeyCode::Enter),
            Key::new("↑↓", "choose", KeyCode::Down),
            Key::new("type", "to filter", KeyCode::Null).rank(2),
            Key::new("esc", "quit", KeyCode::Esc),
        ];
        let y = height - 1;
        foot(&mut pen, theme, &mut self.layout, y, width, keys, &[]);
        let hint = "ymlio --help shows all commands";
        let last = self.layout.foot.last().map_or(0, |(place, _)| place.end);
        if last + 4 + width16(hint) < width {
            pen.put_right(last + 2, y, width - 1, hint, theme.faint.patch(bar));
        }
        frame.set_cursor_position((cursor, 0));
    }

    fn draw_list(&self, pen: &mut Pen, theme: &Theme, rows: std::ops::Range<u16>) {
        for y in rows.clone() {
            pen.set(self.list, y, '│', theme.faint);
        }
        if self.shown.is_empty() {
            pen.put(2, rows.start, self.list, "nothing fits", theme.warning);
        }
        for ((row, number), y) in self.shown.iter().enumerate().skip(self.top).zip(rows) {
            let Some(file) = self.all.get(*number) else { continue };
            let is_chosen = row == self.row;
            let background = if is_chosen { theme.chosen } else { Style::new() };
            if is_chosen {
                pen.fill(0..self.list, y, background);
                pen.set(0, y, '▌', theme.on(theme.accent, background));
            }
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let folder = file.parent().filter(|folder| !folder.as_os_str().is_empty());
            let folder = folder
                .map(|folder| format!("{}/", folder.display()))
                .unwrap_or_default();
            let x = pen.put(2, y, self.list, &folder, theme.on(theme.faint, background));
            pen.put(x, y, self.list, &name, theme.on(theme.base, background));
        }
    }
}

pub(super) fn run(files: &[PathBuf], options: &Options) -> io::Result<Option<PathBuf>> {
    let theme = Theme::choose(options.colours);
    let mut screen = Screen::open(!options.without_mouse)?;
    let mut chooser = Chooser::new(files);
    let mut late = LateAnswer::default();
    loop {
        screen.draw(&mut |frame| chooser.draw(frame, &theme))?;
        let event = event::read()?;
        if late.is_part(&event) {
            continue;
        }
        match chooser.take(&event) {
            Choice::None => {}
            Choice::Quit => return Ok(None),
            Choice::File(file) => return Ok(Some(file)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEvent, MouseEvent};
    use ratatui_core::backend::TestBackend;
    use ratatui_core::terminal::Terminal;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("ymlio-choose-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        for file in [
            "b.yml",
            "a.yaml",
            "note.txt",
            "deep/er/c.yml",
            ".github/workflows/ci.yml",
            "node_modules/x.yml",
            ".git/y.yml",
        ] {
            let file = folder.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, format!("name: {}\n", file.file_name().unwrap().display())).unwrap();
        }
        folder
    }

    #[test]
    fn yaml_files_are_found_the_closest_ones_first() {
        let folder = folder("files");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&folder, folder.join("deep/circle")).unwrap();
        let names: Vec<_> = files(&folder)
            .iter()
            .map(|file| file.to_string_lossy().replace('\\', "/"))
            .collect();
        assert_eq!(names, ["a.yaml", "b.yml", ".github/workflows/ci.yml", "deep/er/c.yml"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_start_page_names_the_next_step() {
        assert!(start_page(&[]).contains("There is no YAML file"));
        let many: Vec<PathBuf> = (0..10).map(|number| format!("my file {number}.yml").into()).collect();
        let page = start_page(&many);
        assert!(page.contains("and 2 more") && page.contains("ymlio 'my file 0.yml'   look around"));
    }

    fn screen(chooser: &mut Chooser) -> String {
        let mut terminal = Terminal::new(TestBackend::new(80, 10)).unwrap();
        terminal
            .draw(|frame| chooser.draw(frame, &Theme::without_colours()))
            .unwrap();
        terminal.backend().to_string()
    }

    #[test]
    fn files_are_filtered_chosen_and_opened() {
        let names = ["a.yml", "b.yml", "deep/ab.yml"].map(PathBuf::from);
        let mut chooser = Chooser::new(&names);
        let press = |chooser: &mut Chooser, code| chooser.take(&Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
        assert!(screen(&mut chooser).contains("3 YAML files"));
        assert_eq!(press(&mut chooser, KeyCode::Down), Choice::None);
        assert_eq!(press(&mut chooser, KeyCode::Enter), Choice::File("b.yml".into()));
        press(&mut chooser, KeyCode::Char('a'));
        assert!(screen(&mut chooser).contains("2 of 3"));
        chooser.take(&Event::Paste("b\n".into()));
        assert_eq!(press(&mut chooser, KeyCode::Enter), Choice::File("deep/ab.yml".into()));
        press(&mut chooser, KeyCode::Char('x'));
        assert!(screen(&mut chooser).contains("nothing fits"));
        assert_eq!(press(&mut chooser, KeyCode::Enter), Choice::None);
        assert_eq!(press(&mut chooser, KeyCode::Esc), Choice::Quit);
    }

    #[test]
    fn a_click_chooses_and_a_second_one_opens() {
        let names = ["a.yml", "b.yml"].map(PathBuf::from);
        let mut chooser = Chooser::new(&names);
        screen(&mut chooser);
        let click = |chooser: &mut Chooser, column, row| {
            chooser.take(&Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column,
                row,
                modifiers: KeyModifiers::NONE,
            }))
        };
        assert_eq!(click(&mut chooser, 3, 2), Choice::None);
        assert_eq!(click(&mut chooser, 3, 5), Choice::None);
        assert_eq!(click(&mut chooser, 3, 2), Choice::File("b.yml".into()));
        let quit = chooser.layout.foot.last().unwrap().0.start;
        assert_eq!(click(&mut chooser, quit, 9), Choice::Quit);
    }
}
