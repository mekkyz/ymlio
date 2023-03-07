//! The whole view without a terminal: keys go in, and the screen is read.

use super::app::{Mode, View};
use super::past::{Past, PastChange, PastCommit, PastQuestion};
use super::session::Session;
use super::theme::Theme;
use super::wild::{Paper, key_named, play};
use super::{Options, plain};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use ymlio_core::{Problem, Result, SetOptions, parse};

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

    fn with(text: &str, (width, height): (u16, u16), options: Options) -> Player {
        let folder = new_folder();
        let file = folder.join("shop.yml");
        std::fs::write(&file, text).unwrap();
        let session = Session::new(Some(file), "shop.yml".into(), text.into()).unwrap();
        let paper = Paper::new(width, height);
        let mut view = View::new(session, Theme::without_colours(), paper, options);
        view.draw().unwrap();
        Player { view, folder }
    }

    /// Presses keys. A name such as <enter> is one key, everything else is typed letter by letter.
    fn press(&mut self, keys: &str) -> &mut Player {
        let mut rest = keys;
        while let Some(letter) = rest.chars().next() {
            let named = rest.strip_prefix('<').and_then(|rest| rest.split_once('>'));
            let key = match named.and_then(|(name, behind)| Some((key_named(name)?, behind))) {
                Some((key, behind)) => {
                    rest = behind;
                    key
                }
                None => {
                    rest = rest.strip_prefix(letter).unwrap();
                    KeyEvent::new(KeyCode::Char(letter), KeyModifiers::NONE)
                }
            };
            self.take(Event::Key(key));
        }
        self
    }

    fn take(&mut self, event: Event) {
        self.view.take(event);
        while self.view.session.is_waiting() {
            self.view.session.take_answers();
        }
        self.view.draw().unwrap();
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
                // a wide letter covers the cell behind it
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

    /// Writes the file as another program would do it.
    fn write_outside(&mut self, text: &str) {
        std::fs::write(self.folder.join("shop.yml"), text).unwrap();
        let is_looking = matches!(self.view.mode, Mode::Look);
        self.view.session.look_outside(is_looking);
        self.view.draw().unwrap();
    }
}

// ---- looking around

#[test]
fn the_first_screen_shows_the_tree_and_the_text() {
    let mut player = Player::new(SHOP);
    player
        .has("shop.yml › name")
        .has("1 trap   24 lines")
        .has("▾ services")
        .has("▾ web")
        .has("  8   services:")
        .has("enter change")
        .has("q quit");
}

#[test]
fn every_key_moves_to_its_place() {
    for (keys, expected) in [
        ("<down>", "x-logging"),
        ("jj", "x-logging.driver"),
        ("jjk", "x-logging"),
        ("<down><down><up>", "x-logging"),
        ("G", "volumes"),
        ("<end>", "volumes"),
        ("Gg", "name"),
        ("<end><home>", "name"),
        ("<pagedown>", "volumes"),
        ("<pagedown><pageup>", "name"),
        ("JJ", "services"),
        ("JJK", "x-logging"),
        ("<shift-down><shift-down><shift-up>", "x-logging"),
        ("JJ<right>", "services.web"),
        ("JJ<right><right><right>", "services.web.image"),
        ("JJ<right><right><right><left>", "services.web"),
        ("JJ<right><left><left>", "services"),
        ("<ctrl-d>", "services.web.ports"),
        ("<ctrl-d><ctrl-u>", "name"),
        ("<tab><down><down><down>", "x-logging.driver"),
        ("w", "services.web.environment.DEBUG"),
    ] {
        let mut player = Player::new(SHOP);
        player.press(keys);
        assert_eq!(player.here(), expected, "{keys}");
    }
}

#[test]
fn entries_open_and_close() {
    let mut player = Player::new(SHOP);
    player.press("JJ<right>").has("▾ web").has("image  nginx:1.27");
    player.press(" ").has("▸ web  image, ports +2").has_not("image  nginx");
    player.press("<enter>").has("▾ web").press("<enter>").has("▸ web");
    player.press("<right>").has("▾ web").press("<left>").has("▸ web");
    player.press("<left>+").has("DEBUG  no").has("[1]  8443:443");
    player.press("-").has("▸ services").has_not("web  ");
    // a deep choice opens what is around it
    player.press("/8443<enter>").has("▾ ports");
}

#[test]
fn both_sides_follow_each_other() {
    let mut player = Player::new(SHOP);
    player
        .press("/second<enter>")
        .has(" 20 ┃     command: |")
        .has(" 22 ┃       second");
    player.press("<tab>gjjj");
    assert_eq!(player.here(), "x-logging");
    player.has("▌▾ x-logging").press("jjjjjjj");
    assert_eq!(player.here(), "services.web.ports");
    player.press("<tab>");
    assert_eq!(player.here(), "services.web.ports");
    player.has("▌    ▸ ports");
}

#[test]
fn a_long_line_can_be_read_to_its_end() {
    let text = format!("short: 1\nlong: {}END\n", "x".repeat(300));
    let mut player = Player::new(&text);
    player.press("j<tab>").has_not("END");
    for _ in 0..70 {
        player.press("<right>");
    }
    player.has("END");
    for _ in 0..70 {
        player.press("<left>");
    }
    player.has("  2 ┃ long: xxx");
}

#[test]
fn a_huge_line_with_thousands_of_matches_is_drawn_at_once() {
    let text = format!("a: \"{}\"\nb: [{}]\n", "x ".repeat(100_000), "no, ".repeat(5_000));
    let mut player = Player::new(&text);
    let start = std::time::Instant::now();
    player
        .press("/x<enter><tab>")
        .has("a: \"x x x")
        .press("jG")
        .has("no, no");
    for _ in 0..30 {
        player.press("<right>");
    }
    // without care it takes hours
    assert!(
        start.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn an_alias_leads_to_its_anchor() {
    let mut player = Player::new(SHOP);
    player
        .press("/web logging<enter>")
        .has("*logging points to another place");
    player.press("<enter>").has("*logging points here: x-logging");
    assert_eq!(player.here(), "x-logging");
    player.press("j").press("k").has("1 other place uses it as *logging");
}

// ---- searching

#[test]
fn a_search_shows_only_what_fits() {
    let mut player = Player::new(SHOP);
    player
        .press("/image")
        .has("1 of 2")
        .has("image  nginx:1.27")
        .has_not("driver  json");
    player.press("<down>").has("2 of 2");
    assert_eq!(player.here(), "services.db.image");
    player
        .press("<tab>")
        .has("1 of 2")
        .press("<up>")
        .has("2 of 2")
        .press("<backtab>")
        .has("1 of 2");
    player.press("<enter>").has("match 1 of 2").has("driver  json-file");
    player
        .press("n")
        .has("match 2 of 2")
        .press("n")
        .has("match 1 of 2")
        .press("N")
        .has("match 2 of 2");
    player.press("<esc>").has_not("match");
    player.press("/xyz").has("nothing found").press("<esc>");
    assert_eq!(player.here(), "services.db.image");
    player.press("<ctrl-f>staging<enter>");
    assert_eq!(player.here(), "services.web.image");
    player.press("<esc>n").has("no match in this file");
}

// ---- changing

#[test]
fn a_value_is_shown_in_its_line_while_it_is_typed() {
    let mut player = Player::new(SHOP);
    player.press("/web image<enter><enter><back>9");
    player
        .has("~ 10 ┃     image: nginx:1.29          # keep")
        .has("change services.web.image")
        .has("a text")
        .has("tab number or true/false");
    assert_eq!(player.text(), SHOP);
    player
        .press("<enter>")
        .has("nginx:1.27 is now nginx:1.29")
        .has("1 line changed");
    assert_eq!(player.text(), SHOP.replace("1.27", "1.29"));
    player
        .press("<enter><ctrl-u>no")
        .has("image: \"no\"")
        .has("a text, it stands in quotes");
    player
        .press("<tab>")
        .has("image: no ")
        .has("Programs with YAML 1.1")
        .press("<tab>")
        .has("image: \"no\"");
    player.press("<esc>").has("nothing changed");
    player.press("<enter><enter>").has("nothing changed");
}

#[test]
fn a_value_that_does_not_fit_is_kept_for_another_try() {
    let mut player = Player::new("a: 1\nb: 2\n");
    player
        .press("<enter><ctrl-u>[1")
        .has("the new value")
        .press("<enter>")
        .has("change a");
    assert_eq!(player.text(), "a: 1\nb: 2\n");
    player.press(", 2]<enter>").has("a: 1 is now [1, 2]");
    assert_eq!(player.text(), "a: [1, 2]\nb: 2\n");
    player.press("jj<enter><ctrl-u><enter>").has("the new value is empty");
}

#[test]
fn entries_are_added_to_maps_and_lists() {
    let mut player = Player::new(SHOP);
    player.press("/web ports<enter>a").has("the value of the new item");
    player
        .press("\"9090:90\"")
        .has("+ 14 ┃       - \"9090:90\"")
        .press("<enter>")
        .has("services.web.ports[2] is new");
    player.press("a1:1<enter>").has("services.web.ports[3] is new");
    player
        .press("/web<enter>")
        .press("aimage: x")
        .press("<enter>")
        .has("image is there already")
        .press("<esc>");
    player.press("atag").press("<enter>").has("write it as key: value");
    player.press(": \"a b\"<enter>").has("services.web.tag is new");
    player.press("Gaimages: [1]<enter>").has("volumes.images is new");
    let changed = player.text();
    assert!(changed.contains("      - \"9090:90\"\n      - 1:1\n"), "{changed}");
    assert!(
        changed.contains("    logging: *logging\n    tag: \"a b\"\n"),
        "{changed}"
    );
    assert!(changed.ends_with("volumes:\n  images: [1]\n"), "{changed}");
}

#[test]
fn an_empty_file_gets_its_first_entry() {
    let mut player = Player::new("");
    player.has("the file is empty").has("a adds the first entry");
    player.press("<enter><down>itd<esc><esc>").press("aname: shop<enter>");
    assert_eq!(player.text(), "name: shop\n");
    let mut player = Player::new("# only a comment\n");
    player.press("aname: shop<enter>");
    assert_eq!(player.text(), "# only a comment\nname: shop\n");
}

#[test]
fn the_comment_at_the_top_stays_when_the_first_entry_goes() {
    let mut player = Player::new(SHOP);
    player.press("d").has("name is gone");
    assert!(player.text().starts_with("# The shop. Ask"));
    assert!(!player.text().contains("name: shop"));
    assert_eq!(player.here(), "x-logging");
    player.press("d").has("*logging");
    assert!(player.text().contains("x-logging"), "its anchor is still used");
    player.press("/8080<enter>d").has("ports[0] is gone");
    assert_eq!(player.here(), "services.web.ports[0]");
    player.press("d");
    assert!(player.text().contains("    ports: []\n"));
}

#[test]
fn quotes_are_put_around_a_trap() {
    let mut player = Player::new(SHOP);
    player
        .press("w")
        .has("trap 1 of 1: Programs with YAML 1.1 read no as false")
        .has("t put quotes");
    player
        .press("t")
        .has("DEBUG: \"no\"")
        .has("no is now \"no\"")
        .has_not("trap");
    player.press("t").has("this is a text already");
    player.press("/ports<enter>t").has("only a single value");
    player.press("w").has("no trap in this file");
}

#[test]
fn changes_go_back_and_come_again() {
    let mut player = Player::new(SHOP);
    player
        .press("<enter>2<enter>/db image<enter>d")
        .press("<esc>Gaz: 1<enter>")
        .has("volumes.z is new");
    let last = player.text().to_string();
    player
        .press("u")
        .has("volumes.z is as it was before, 2 changes are left");
    player
        .press("u")
        .has("1 change is left")
        .press("<ctrl-z>")
        .has("no change is left");
    player.press("u").has("there is nothing to take back");
    assert_eq!(player.text(), SHOP);
    player
        .press("U<ctrl-r>U")
        .has("volumes.z is changed again")
        .press("U")
        .has("there is nothing to make again");
    assert_eq!(player.text(), last);
    // a new change ends what could be made again
    player
        .press("uu<esc>g<enter>3<enter>U")
        .has("there is nothing to make again");
}

#[test]
fn a_part_is_edited_in_its_place() {
    let mut player = Player::new(SHOP);
    player
        .press("/web ports<enter>i")
        .has(" 12 ┃       - \"8080:80\"")
        .has("this fits")
        .has("ctrl-s keep");
    player
        .press("<end><enter>- \"9")
        .has("× 14 ┃       - \"8443")
        .has("line 14: ");
    player
        .press("<ctrl-s>")
        .has("line 14: the double quotes end")
        .has("ctrl-s keep");
    player.press("0\"<ctrl-s>").has("services.web.ports is changed");
    let expected = SHOP.replace("      - \"8443:443\"\n", "      - \"90\"\n      - \"8443:443\"\n");
    assert_eq!(player.text(), expected);
    player
        .press("ix")
        .press("<esc>")
        .has("esc again throws this text away")
        .press("<esc>")
        .has("nothing changed");
    player
        .press("i<esc>")
        .has("nothing changed")
        .press("i<ctrl-s>")
        .has("nothing changed");
    assert_eq!(player.text(), expected);
    // a text of several lines opens in the same way
    player
        .press("/command<enter><enter>")
        .has(" 21 ┃     command: |")
        .press("<esc>");
}

#[test]
fn the_editor_gets_a_part_or_the_whole_broken_file() {
    let mut player = Player::new(SHOP);
    player.view.surface.editor = |text| Ok((text.replace("8443:443", "8444:443"), None));
    player.press("/web ports<enter>e").has("services.web.ports is changed");
    assert_eq!(player.text(), SHOP.replace("8443:443", "8444:443"));
    // what does not fit is kept, and the next try starts with it
    player.view.surface.editor = |text| Ok((if text == "[\n" { "[1]\n" } else { "[\n" }.into(), None));
    player
        .press("e")
        .has("this does not fit")
        .press("x")
        .has("this does not fit")
        .press("<esc>")
        .has("nothing changed");
    player.press("ee").has("services.web.ports is changed").has("ports  1");
    player.view.surface.editor = |_| Err(Problem::new("editor", "vi ended with an error", ""));
    player.press("e").has("vi ended with an error");
    let parts = player.view.surface.edited.iter().map(|(text, _)| text.as_str());
    let ports = "- \"8080:80\"\n- \"8444:443\"\n";
    assert_eq!(parts.skip(1).collect::<Vec<_>>(), [ports, ports, "[\n", "[1]\n"]);

    let mut player = Player::new("a: 1\nb: \"x\n");
    player.view.surface.editor = |text| Ok((text.replace("\"x", "\"x\""), None));
    player.press("e").has("the file can be read");
    assert_eq!(player.view.surface.edited, [("a: 1\nb: \"x\n".to_string(), 2)]);
}

#[test]
fn a_text_that_was_saved_stays_if_the_editor_ends_with_an_error() {
    let mut player = Player::new(SHOP);
    player.view.surface.editor = |text| {
        let problem = Problem::new("editor", "vi ended with an error", "");
        Ok((text.replace("8443:443", "8444:443"), Some(problem)))
    };
    player
        .press("/web ports<enter>e")
        .has("your text is not in the file yet")
        .has("vi ended with an error");
    assert_eq!(player.text(), SHOP);
    player.view.surface.editor = |text| Ok((text.into(), None));
    player.press("e").has("services.web.ports is changed");
    assert_eq!(player.text(), SHOP.replace("8443:443", "8444:443"));
    // nothing was saved, so nothing is kept
    player.view.surface.editor = |text| Ok((text.into(), Some(Problem::new("editor", "vi ended with an error", ""))));
    player.press("e").has("vi ended with an error").has_not("edit again");

    let mut player = Player::new("a: 1\nb: \"x\n");
    player.view.surface.editor = |_| Ok(("a: 2\n".into(), Some(Problem::new("editor", "vi ended", ""))));
    player.press("e").has("vi ended. The text that you saved is here");
    assert_eq!(player.text(), "a: 2\n");
    player.press("u");
    assert_eq!(player.text(), "a: 1\nb: \"x\n");
}

#[test]
fn a_broken_file_opens_at_its_mistake_and_is_repaired() {
    let text = "name: shop\nweb:\n  image: x\n  ports:\n    - \"80:80\n    - 443:443\n";
    let mut player = Player::new(text);
    player
        .has("mistake in line 5")
        .has("×  5 ┃     - \"80:80")
        .has("▲ ")
        .has("image  x")
        .has("▲ possible repair, r makes it: ")
        .has("r possible repair")
        .has("i edit here");
    player
        .press("d")
        .has("first the file has to be readable")
        .press("a")
        .has("first the file")
        .press("p");
    player.has("first the file").press("t").has("first the file");
    player
        .press("i")
        .has("line 5:")
        .press("\"")
        .has("this fits")
        .press("<ctrl-s>")
        .has("the file can be read");
    assert_eq!(player.text(), text.replace("\"80:80", "\"80:80\""));
    player
        .press("s")
        .has("save shop.yml?")
        .has("80:80\"")
        .has_not("the same as a command");
    player.press("<enter>").has("is written");
    assert_eq!(player.file(), player.text());
}

#[test]
fn a_possible_repair_is_made_by_a_key_and_taken_back() {
    let text = "name: shop\nweb: a: b\ndb:\n  image: x\n";
    let mut player = Player::new(text);
    player
        .has("mistake in line 2")
        .press("r")
        .has("the possible repair is made")
        .has("u undo");
    assert_eq!(player.text(), text.replace("a: b", "\"a: b\""));
    assert_eq!(player.file(), text, "nothing is written before s");
    player.press("u").has("mistake in line 2");
    assert_eq!(player.text(), text);
    // the next time it is another one
    player.press("r");
    assert_ne!(player.text(), text.replace("a: b", "\"a: b\""));
    assert!(player.view.session.outline.problem.is_none());
    player.press("ur");
    assert_eq!(player.text(), text.replace("a: b", "\"a: b\""));
    player
        .press("r")
        .has("there is nothing to repair")
        .press("s<enter>")
        .has("is written");
    assert_eq!(player.file(), player.text());

    let mut player = Player::new("public void start() {\n  log(\"web: \" + port);\n  run(\"a: b\");\n}\n");
    player.has("this is no YAML, it looks like").has_not("possible repair");
    player
        .press("r")
        .has("there is no repair, because this looks like program code");
}

#[test]
fn a_text_that_is_still_broken_says_so_before_it_is_written() {
    let mut player = Player::new("a: \"1\nb: 2\n");
    player
        .press("ix<ctrl-s>")
        .has("still cannot be read")
        .press("s")
        .has("still cannot be read");
}

#[test]
fn the_code_of_a_template_stays() {
    let text = "{{- if .Values.on }}\nkind: Service\nname: {{ .Values.name }}\nport: 80\nlabels:\n  {{- toYaml .x | nindent 2 }}\n{{- end }}\n";
    let mut player = Player::new(text);
    player.has("template").has("name  {{ .Values.name }}");
    player
        .press("j")
        .has("only the template knows this value")
        .has_not("enter change")
        .has_not("d delete");
    for key in ["<enter>", "t", "d", "i", "e"] {
        player.press("g").press("j").press(key).has("belongs to the template");
        assert!(matches!(player.view.mode, Mode::Look));
    }
    player.press("<end><enter>").press("x: 1");
    player
        .press("<esc><esc>/port<enter><enter><ctrl-u>{{")
        .has("new template action")
        .press("<ctrl-u>81<enter>");
    assert_eq!(player.text(), text.replace("80", "81"));
    player
        .press("sp<esc>")
        .press("s<enter>p")
        .has("this is a template and stays in one piece");
}

#[test]
fn a_key_that_is_there_twice_is_marked_and_one_of_them_goes() {
    let text = "web:\n  image: one\n  port: 80\n  # the second\n  image: two\n";
    let mut player = Player::new(text);
    player.has("image  twice").has("2 traps").has("p take apart");
    player
        .press("w")
        .has("trap 1 of 2: image is in line 5 too, programs take only one of them");
    player
        .press("w")
        .has("trap 2 of 2: image is in line 2 too")
        .press("<enter>")
        .has("web.image is there twice");
    player
        .press("t")
        .has("is there twice")
        .press("d")
        .has("web.image is gone")
        .has_not("twice");
    assert_eq!(player.text(), "web:\n  image: one\n  port: 80\n  # the second\n");
    player.press("u").has("image  twice");
    // in a template only one of them may be written
    let mut player = Player::new("{{ if .x }}\na: 1\n{{ else }}\na: 2\n{{ end }}\n");
    player
        .has("template")
        .has_not("twice")
        .press("<enter>")
        .has("only the template decides");
    let mut player = Player::new("a: {b: 1, b: 2}\n");
    player.press("wd").has("i on a opens its text");
}

#[test]
fn several_documents_have_names() {
    let text = "kind: Service\nmetadata:\n  name: web\n---\nkind: Pod\nmetadata:\n  name: web\nport: 1\n";
    let mut player = Player::new(text);
    player.has("▾ Service/web").has("▾ Pod/web").press("J");
    assert_eq!(player.here(), "Pod/web");
    player
        .press("/port<enter><enter>2<enter>s")
        .has("ymlio set --document 2 shop.yml port 12");
    player
        .press("<enter>")
        .press("<tab>gd")
        .press("<tab>p")
        .has("one file for each document")
        .has("document-2.yml");
}

// ---- saving and leaving

#[test]
fn the_changes_are_shown_before_they_are_written() {
    let mut player = Player::new(SHOP);
    player.press("s").has("nothing to save");
    player.press("/web image<enter><enter><back>9<enter>wt");
    player.press("s");
    player
        .has("save shop.yml?")
        .has("2 lines changed, 22 stay exactly as they are")
        .has("services.web.image")
        .has("10 -     image: nginx:1.27")
        .has("10 +     image: nginx:1.29")
        .has("the same as a command")
        .has("ymlio set shop.yml services.web.image nginx:1.29");
    assert_eq!(player.file(), SHOP);
    player.press("y").has("the command is sent to the clipboard");
    assert_eq!(
        player.view.surface.copied,
        [
            "ymlio set shop.yml services.web.image nginx:1.29\nymlio set --text shop.yml services.web.environment.DEBUG no"
        ]
    );
    player
        .press("<down><pagedown><up><right><left><esc>")
        .has("2 lines changed");
    player
        .press("<ctrl-s><enter>")
        .has("shop.yml is written: 2 lines changed");
    assert_eq!(player.file(), player.text());
    assert!(player.file().contains("DEBUG: \"no\""));
    // what is written can still go back, and then no command can do the same
    player
        .press("u")
        .has("1 line changed")
        .press("s")
        .has("1 line changed")
        .has_not("the same as a command");
    player.press("<esc>Us").has("nothing to save");
}

#[test]
fn the_same_commands_give_the_same_text() {
    let mut player = Player::new(SHOP);
    player.press("/web image<enter><enter><back>9<enter><enter><back>8<enter>");
    player.press("/web ports<enter>a\"9:9\"<enter>/web debug<enter>t/db command<enter>d/name<enter><enter> a'b<enter>");
    player.press("/volumes<enter>adata: {}<enter>");
    let commands = player.view.session.commands().unwrap();
    assert!(commands[0].contains("nginx:1.28") && !commands.concat().contains("nginx:1.29"));
    assert_eq!(run_commands(SHOP, &commands).unwrap(), player.text());
}

#[test]
fn a_command_says_that_an_odd_key_is_meant() {
    let mut player = Player::new("web:\n  image: x\n");
    player.press("aimgae: y<enter>aport: 80<enter>s");
    player
        .has("ymlio set --create shop.yml web.imgae y")
        .has("ymlio set shop.yml web.port 80");
}

#[test]
fn the_view_starts_at_a_line_or_a_place_in_it() {
    let session = |line, column| {
        let mut session = Session::new(None, "shop.yml".into(), SHOP.into()).unwrap();
        session.start_at(line, column);
        let path = session.outline.path_for_people(session.here.unwrap());
        (path, session.line)
    };
    assert_eq!(session(12, None), ("services.web.ports[0]".into(), 11));
    assert_eq!(session(6, Some(30)), ("x-logging.options.max-file".into(), 5));
    assert_eq!(session(6, Some(500)), ("x-logging.options".into(), 5));
    assert_eq!(session(999, None).0, "volumes");
    assert_eq!(session(0, Some(0)).1, 0);
}

/// Does what the commands do, without the program.
fn run_commands(text: &str, commands: &[String]) -> Result<String> {
    let mut text = text.to_string();
    for command in commands {
        let words = shell_words(command);
        let mut words = words.iter().map(String::as_str).skip(1).peekable();
        let name = words.next().unwrap();
        let mut options = SetOptions::default();
        let mut document = 0;
        while let Some(option) = words.next_if(|word| word.starts_with("--")) {
            match option {
                "--text" => options.read_as = ymlio_core::ReadAs::Text,
                "--yaml" => options.read_as = ymlio_core::ReadAs::Yaml,
                "--create" => options.creates_path = true,
                "--" => break,
                "--document" => document = words.next().unwrap().parse::<usize>().unwrap() - 1,
                other => panic!("{other}"),
            }
        }
        words.next().unwrap();
        let tree = parse(&text);
        let mut editor = ymlio_core::Editor::new(&tree)?;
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
    let (mut words, mut word, mut is_quoted) = (Vec::new(), None::<String>, false);
    let command = command.replace("\\\n", " ");
    let mut letters = command.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '\'' => {
                is_quoted = !is_quoted;
                word.get_or_insert_default();
            }
            '\\' if !is_quoted => word.get_or_insert_default().extend(letters.next()),
            ' ' | '\n' if !is_quoted => words.extend(word.take()),
            _ => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    words
}

#[test]
fn nobody_leaves_with_changes_by_accident() {
    let mut player = Player::new(SHOP);
    player
        .press("<enter>2<enter>q")
        .has("not saved yet")
        .has("1 changed line is not written to shop.yml");
    player
        .press("z")
        .has("not saved yet")
        .press("<esc>")
        .has("1 line changed");
    assert!(!player.view.is_over);
    player
        .press("qs")
        .has("save shop.yml?")
        .press("<esc>")
        .press("<ctrl-c>")
        .has("not saved yet");
    player.press("x");
    assert!(player.view.is_over);
    assert_eq!(player.file(), SHOP);
    let mut player = Player::new(SHOP);
    player.press("q");
    assert!(player.view.is_over);
    let mut player = Player::new(SHOP);
    player.press("<enter>2<enter><ctrl-c><ctrl-c>");
    assert!(player.view.is_over);
}

#[test]
fn a_file_that_changes_outside_is_read_again() {
    let mut player = Player::new(SHOP);
    player.press("/db image<enter><esc>");
    player.write_outside(&SHOP.replace("postgres:17", "postgres:18"));
    player
        .has("another program has changed the file, here is the new one")
        .has("image  postgres:18");
    assert_eq!(player.here(), "services.db.image");
    std::fs::remove_file(player.folder.join("shop.yml")).unwrap();
    assert!(player.view.session.look_outside(true));
    player.press("<enter>0<enter>s<enter>").has("is written");
    assert!(player.file().contains("postgres:180"));
}

/// Somebody puts an item or a document in front, and the own change has to stay with the one that it was made for.
#[test]
fn an_own_change_follows_its_item_into_the_new_file() {
    let containers = "c:\n  - name: web\n    pull: Always\n  - name: db\n    pull: Always\n";
    let mut player = Player::new(containers);
    player.view.session.start_at(5, None);
    player.press("<enter>");
    for _ in 0..6 {
        player.press("<back>");
    }
    player.press("Never<enter>");
    let theirs = containers.replace("c:\n", "c:\n  - name: proxy\n    pull: Always\n");
    player.write_outside(&theirs);
    player
        .press("sr")
        .has("read again, 1 own change is made there")
        .press("<enter>");
    assert_eq!(
        player.file(),
        theirs.replace("db\n    pull: Always", "db\n    pull: Never")
    );

    let mut player = Player::new("l: [a, b, c]\nm: 1\n");
    player.press("/b<enter>d").has("is gone");
    player.write_outside("l: [x, a, b, y]\nm: 1\n");
    player.press("sr<enter>").has("is written");
    assert_eq!(player.file(), "l: [x, a, y]\nm: 1\n");
    // nobody can know which one was meant
    let mut player = Player::new("l: [a, a]\n");
    player.press("jjd");
    player.write_outside("l: [x, a, a]\n");
    player
        .press("sr")
        .has("l[1] cannot be found for certain in the new file")
        .has("nothing is written");
    assert_eq!(
        (player.text(), player.file()),
        ("l: [a]\n".into(), "l: [x, a, a]\n".into())
    );
}

#[test]
fn own_changes_are_made_again_in_the_new_file() {
    let outside = format!("new: 1\n{}", SHOP.replace("postgres:17", "postgres:18"));
    let mut player = Player::new(SHOP);
    player.press("/web image<enter><enter><back>9<enter>");
    player.write_outside(&outside);
    player
        .has("changed outside")
        .has("s asks what to do")
        .press("s")
        .has("changed by another program");
    player
        .press("z")
        .has("changed by another program")
        .press("<esc>")
        .has("nothing is written")
        .press("s");
    player
        .press("r")
        .has("1 own change is made there")
        .has("nginx:1.29")
        .press("<enter>")
        .has("is written");
    assert_eq!(player.file(), outside.replace("1.27", "1.29"));
}

#[test]
fn a_change_on_both_sides_is_said_aloud() {
    let mut player = Player::new(SHOP);
    player.press("/web image<enter><enter><back>9<enter>");
    player.write_outside(&SHOP.replace("nginx:1.27", "nginx:2"));
    player
        .press("sr")
        .has("services.web.image was changed by both")
        .has("-     image: nginx:2");
    // an edited part cannot be merged, so nothing happens to either side
    let mut player = Player::new(SHOP);
    player.press("/web<enter>i<end>#x<ctrl-s>");
    let own = player.text().to_string();
    player.write_outside(&SHOP.replace("nginx:1.27", "nginx:2"));
    player
        .press("sr")
        .has("was changed by both")
        .has("your changes are still");
    assert_eq!(player.text(), own);
    assert!(player.file().contains("nginx:2"));
    player.press("s").has("changed by another program");
}

#[test]
fn nothing_is_written_over_a_change_that_nobody_noticed() {
    let mut player = Player::new(SHOP);
    player.press("<enter>2<enter>s");
    std::fs::write(player.folder.join("shop.yml"), "other: 1\n").unwrap();
    player.press("<enter>").has("changed by another program");
    assert_eq!(player.file(), "other: 1\n");
    player.press("r").has("shop.yml");
    assert_eq!(player.file(), "other: 1\n");
}

#[test]
fn a_text_from_standard_input_has_no_file() {
    let session = Session::new(None, "standard input".into(), SHOP.into()).unwrap();
    let paper = Paper::new(80, 24);
    let view = View::new(session, Theme::without_colours(), paper, Options::default());
    let mut player = Player {
        view,
        folder: new_folder(),
    };
    player.view.welcome();
    player.view.draw().unwrap();
    player.has("cannot be saved");
    player
        .press("<enter>2<enter>s")
        .has("the changes of standard input")
        .has("ymlio set - name shop2 < FILE")
        .has_not("write the file")
        .press("<enter>")
        .has("there is no file to write");
    player.press("h").has("there are no older values here");
    player
        .press("q")
        .has("1 changed line is only here, a text from standard input");
}

// ---- taking apart

#[test]
fn a_map_is_taken_apart_into_files() {
    let mut player = Player::new(SHOP);
    let folder = player.folder.join("parts");
    let typed = folder.display().to_string();
    player.press("/services<enter>p");
    player
        .has("take apart shop.yml › services, 2 entries")
        .has("web.yml")
        .has("db.yml")
        .has("2 new files");
    player.has("ymlio split shop.yml --at services -o services");
    player
        .press(&format!("f<ctrl-u>{typed}"))
        .press("<esc>")
        .has("folder  services");
    player.press(&format!("f<ctrl-u>{typed}<enter>")).has("2 new files");
    assert!(!folder.exists());
    player
        .press("j")
        .has("image: postgres:17")
        .press("k")
        .has("image: nginx:1.27");
    player
        .press("<pagedown>")
        .has_not("image: nginx")
        .press("<pageup>")
        .has("image: nginx");
    player
        .press("G")
        .press("g")
        .press("y")
        .has("the command is sent to the clipboard")
        .press("<enter>");
    player.has("2 files are in");
    let web = std::fs::read_to_string(folder.join("web.yml")).unwrap();
    assert!(
        web.starts_with("image: nginx:1.27          # keep in step with staging\n"),
        "{web}"
    );
    // the same again has nothing to write, and a changed file is not overwritten without a word
    let again = format!("pf<ctrl-u>{typed}<enter>");
    player.press(&again).has("all 2 files are there already").press("<esc>");
    std::fs::write(folder.join("db.yml"), "own: 1\n").unwrap();
    player
        .press(&again)
        .has("1 file there holds something else")
        .has("db.yml")
        .has("other");
    player.press("<enter>").has("holds something else");
    assert_eq!(std::fs::read_to_string(folder.join("db.yml")).unwrap(), "own: 1\n");
    player.press("o").has("2 files are in");
    assert!(
        std::fs::read_to_string(folder.join("db.yml"))
            .unwrap()
            .starts_with("image: postgres")
    );
}

#[test]
fn parts_that_cannot_be_made_say_why() {
    let mut player = Player::new(SHOP);
    player.press("/services<enter>pn{kind}.yml<enter>").has("names");
    player
        .press("n<ctrl-u>{key}-x.yml<enter>")
        .has("web-x.yml")
        .has("--name '{key}-x.yml'")
        .press("q");
    player
        .press("/shop<enter><enter>2<enter>p")
        .has("first save your changes");
    let mut player = Player::new("a: 1\n");
    player.press("p").has("all 1 entries");
    let mut player = Player::new("");
    player.press("p").has("the file is empty");
}

#[cfg(unix)]
#[test]
fn parts_of_a_private_file_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let mut player = Player::new(SHOP);
    let file = player.folder.join("shop.yml");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let folder = player.folder.join("parts");
    player.press(&format!("/services<enter>pf<ctrl-u>{}<enter><enter>", folder.display()));
    let rights = std::fs::metadata(folder.join("web.yml")).unwrap().permissions().mode();
    assert_eq!(rights & 0o777, 0o600);
}

// ---- older values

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

#[test]
fn older_values_come_from_the_history() {
    let options = Options {
        history: Some(stand_in),
        ..Options::default()
    };
    let mut player = Player::with(SHOP, (80, 24), options);
    player
        .press("/web image<enter>h")
        .has("older values shop.yml › services.web.image");
    if let Mode::Past(page) = &mut player.view.mode {
        page.wait();
    }
    player.press("j").press("k");
    player
        .has("2026-12-01  changed  nginx:1.26 → nginx:1.27")
        .has("added    web.picture  nginx:1.26")
        .has("2 changes")
        .has("commit   aaaaaaaaaaaa  2026-12-01T10:00:00+01:00  Alice")
        .has("the history ends");
    player
        .press("j")
        .has("commit   bbbbbbbbbbbb")
        .press("y")
        .has("the commit is sent to the clipboard");
    assert_eq!(player.view.surface.copied, ["b".repeat(40)]);
    player.click(5, 1);
    player
        .has("commit   aaaaaaaaaaaa")
        .press("G")
        .press("g")
        .press("<pagedown>")
        .press("<pageup>")
        .press("<esc>");
    player.has("match 1 of 1").press("gh");
    if let Mode::Past(page) = &mut player.view.mode {
        page.wait();
    }
    player
        .press("j")
        .has("this file is in no repository, git init starts one")
        .press("h")
        .has("enter change");
}

// ---- the mouse

#[test]
fn clicks_choose_open_and_change() {
    let mut player = Player::new(SHOP);
    player.click_on("ports  8080");
    assert_eq!(player.here(), "services.web.ports");
    player.has("▸ ports");
    let row = 1 + u16::try_from(player.view.session.row).unwrap();
    player.click(5, row);
    player.has("▾ ports").has("[0]  8080:80");
    player.click(5, row);
    player.has("▸ ports");
    player.click_on("image  nginx");
    player.click_on("image  nginx");
    player.has("change services.web.image").press("<esc>");
    player.click_on("Europe");
    assert_eq!(player.here(), "services.web.environment.TZ");
    // a step of the path, and a key in the last line
    player.click_on("web › env");
    assert_eq!(player.here(), "services.web");
    player.click_on("/ find");
    player.has("names, values and comments");
    player.press("db");
    player.click_on("db");
    assert_eq!(player.here(), "services.db");
    assert!(matches!(player.view.mode, Mode::Look));
    player.click_on("? all keys");
    player.has("look around");
    player.click_on("esc close");
    player.has("shop.yml ›");
}

#[test]
fn a_click_in_a_line_finds_the_innermost_entry() {
    let mut player = Player::with(SHOP, (120, 24), Options::default());
    player.click_on("10m,");
    assert_eq!(player.here(), "x-logging.options.max-size");
    player.click_on("# The shop");
    player.click(100, 22);
}

#[test]
fn the_wheel_moves_the_side_below_it() {
    let text: String = (0..100).map(|number| format!("key{number}: {number}\n")).collect();
    let mut player = Player::new(&text);
    for _ in 0..4 {
        player.mouse(MouseEventKind::ScrollDown, 5, 5);
    }
    player.has("key12  12").has_not("key5  5");
    player.mouse(MouseEventKind::ScrollUp, 5, 5);
    for _ in 0..4 {
        player.mouse(MouseEventKind::ScrollDown, 60, 5);
    }
    assert_eq!(player.view.session.line, player.view.layout.text_top + 3);
    player.press("?");
    player.mouse(MouseEventKind::ScrollDown, 60, 5);
    player.press("<esc>i");
    player.mouse(MouseEventKind::ScrollDown, 60, 5);
    player.mouse(MouseEventKind::Moved, 60, 5);
}

#[test]
fn the_line_between_the_sides_can_be_dragged() {
    let mut player = Player::new(SHOP);
    let edge = player.view.layout.tree.end;
    player.mouse(MouseEventKind::Down(MouseButton::Left), edge, 5);
    player.mouse(MouseEventKind::Drag(MouseButton::Left), 45, 5);
    assert_eq!(player.view.layout.tree.end, 45);
    player.mouse(MouseEventKind::Drag(MouseButton::Left), 2, 5);
    assert_eq!(player.view.layout.tree.end, 16);
    player.mouse(MouseEventKind::Up(MouseButton::Left), 2, 5);
    player.mouse(MouseEventKind::Drag(MouseButton::Left), 50, 5);
    assert_eq!(player.view.layout.tree.end, 16);
}

// ---- pasted text

#[test]
fn a_pasted_text_is_never_read_as_keys() {
    let mut player = Player::new(SHOP);
    player.take(Event::Paste("dddx\nq".into()));
    player.has("to paste a text, open a value");
    assert_eq!(player.text(), SHOP);
    player.press("/");
    player.take(Event::Paste("web image".into()));
    player.press("<enter><enter><ctrl-u>");
    player.take(Event::Paste("httpd:2\n".into()));
    player.has("image: httpd:2 ").press("<enter>");
    assert!(player.text().contains("image: httpd:2 "), "{}", player.text());
    player.press("/web ports<enter>a");
    player.take(Event::Paste("7:7\n".into()));
    player.has("+ 14 ┃       - 7:7").press("<enter><left>i<end>");
    player.take(Event::Paste("\n- \"1:1\"\r\n- \"2:2\"".into()));
    player.has("this fits").press("<ctrl-s>");
    assert!(
        player.text().contains("      - \"1:1\"\n      - \"2:2\"\n"),
        "{}",
        player.text()
    );
}

// ---- the screen itself

#[test]
fn all_keys_are_on_one_page() {
    for size in [(80, 24), (60, 12), (140, 40)] {
        let mut player = Player::with(SHOP, size, Options::default());
        player.press("?").has("all keys").has("one line");
        for _ in 0..40 {
            player.press("j");
        }
        player.has("quit");
        for _ in 0..40 {
            player.press("k");
        }
        player.has("one line").press("<esc>").has("shop.yml");
    }
}

#[test]
fn a_window_may_have_any_size() {
    let mut player = Player::new(SHOP);
    let pages = [
        "",
        "/image",
        "<esc>/web image<enter><enter>",
        "<esc>a",
        "<esc>?",
        "<esc>/services<enter>p",
        "<esc>i",
        "<esc>h",
    ];
    for keys in pages {
        player.press(keys);
        for (width, height) in [
            (1, 1),
            (39, 10),
            (40, 7),
            (40, 8),
            (41, 9),
            (80, 24),
            (300, 90),
            (20, 200),
            (99, 30),
            (100, 30),
        ] {
            player.view.surface.terminal.backend_mut().resize(width, height);
            player.view.draw().unwrap();
            if width < 40 || height < 8 {
                assert!(width < 26 || player.screen().contains("this window is too small"));
            }
        }
    }
}

#[test]
fn a_wide_window_says_more_about_an_entry() {
    let mut player = Player::with(SHOP, (140, 40), Options::default());
    player.press("w");
    player
        .has("─ about this part ─")
        .has("path      services.web.environment.DEBUG")
        .has("trap      Programs with YAML 1.1")
        .has("help      Write \"no\" in quotes")
        .has("command   ymlio get shop.yml");
    player.press("/x-logging<enter>").has("used by   services.web.logging");
    player.press("/web logging<enter>").has("points to x-logging");
    let mut player = Player::with(
        "base: &b {c: 0x10}\nuse: {<<: *b, d: 1}\nmode: 0x10\n",
        (140, 40),
        Options::default(),
    );
    player.press("G").has("read as   the number 16");
}

#[test]
fn nothing_from_the_file_controls_the_terminal() {
    let text = "\"\\e[31mred\\a\": 1\nback: \"x\\u202eevil\"\nwide: 日本語 and 😀\nlong: \"a\u{200b}b\"\ntab: a\tb\n";
    let mut player = Player::with(text, (80, 24), Options::default());
    for keys in [
        "",
        "j",
        "j",
        "j",
        "<tab>",
        "jjjj",
        "<tab>/e",
        "<enter><enter>",
        "<esc>i",
        "<esc>?",
        "<esc>p",
    ] {
        player.press(keys);
        let letters: String = player.screen().replace('\n', "");
        assert!(
            !letters
                .chars()
                .any(|letter| letter.is_control() || "\u{202e}\u{200b}".contains(letter))
        );
    }
    player.press("<esc>").has("日本語 and 😀");
}

#[test]
fn a_very_deep_text_still_shows_its_names() {
    let text: String = (0..200)
        .map(|depth| format!("{}k{depth}:\n", " ".repeat(depth)))
        .collect();
    let mut player = Player::new(&text);
    player.press("/k150<enter>").has("k150");
    player.press("+G").has("k199");
}

#[test]
fn a_value_stays_where_it_is_when_it_is_opened() {
    for size in [(80, 24), (140, 40)] {
        let mut player = Player::with(SHOP, size, Options::default());
        let name = "   2 ┃ name: shop";
        player.press("<enter>").has(name).has("change name").has_not("  25 ");
        let screen = player.screen();
        let line = screen.lines().position(|line| line.contains(name)).unwrap();
        assert!(
            screen.lines().nth(line + 1).unwrap().contains("change name"),
            "{screen}"
        );
        assert!(!screen.contains("~  2"), "{screen}");
        // the same value again after another one was typed
        player.press("x<back>").has(name).has_not("  25 ");
    }
    let mut player = Player::new("a: 1\nb: 2");
    player.press("j<enter>").has("   2 ┃ b: 2").has_not("   3 ");
}

#[test]
fn a_file_that_is_gone_can_be_written_again() {
    let mut player = Player::new(SHOP);
    let file = player.folder.join("shop.yml");
    std::fs::remove_file(&file).unwrap();
    assert!(player.view.session.look_outside(true));
    player.view.draw().unwrap();
    player.has("the file is gone, s writes it again");
    player
        .press("q")
        .has("shop.yml is gone, and its text is only here")
        .press("<esc>");
    player
        .press("s")
        .has("24 lines added")
        .press("<enter>")
        .has("is written");
    assert_eq!(player.file(), SHOP);
    // and if it comes back by itself
    std::fs::remove_file(&file).unwrap();
    assert!(player.view.session.look_outside(true));
    std::fs::write(&file, SHOP).unwrap();
    assert!(player.view.session.look_outside(true) && !player.view.session.is_changed());
    player.view.draw().unwrap();
    player.has("the file is there again");
}

#[test]
fn nothing_happens_in_a_window_that_is_too_small() {
    let mut player = Player::with(SHOP, (39, 10), Options::default());
    player.press("wds<enter>i<enter>").has("this window is too small");
    player.take(Event::Paste("x".into()));
    player.click(3, 3);
    assert_eq!((player.text(), player.file().as_str()), (SHOP, SHOP));
    assert!(!player.view.is_over);
    player.press("q");
    assert!(player.view.is_over);

    // a change from before needs an answer
    let mut player = Player::new(SHOP);
    player.press("wd").has("is gone");
    player.view.surface.terminal.backend_mut().resize(30, 24);
    player.take(Event::Resize(30, 24));
    player.press("s<enter>q").has("not saved: x leaves, esc stays");
    assert_eq!(player.file(), SHOP);
    player.press("<esc>");
    assert!(!player.view.is_over);
    player.press("qx");
    assert!(player.view.is_over && player.file() == SHOP);
}

#[test]
fn a_file_with_only_comments_shows_and_finds_them() {
    let text = "# Settings of the mail server.\n# option1: a\n# option2: b\n# Option2 again\n";
    let mut player = Player::new(text);
    player
        .has("only comments in this file")
        .has("a adds the first entry")
        .has("# Settings of the mail server.")
        .has("i edit here");
    player.press("/option2").has("1 of 2").has_not("nothing found");
    assert_eq!(player.view.session.line, 2);
    player.press("<tab>").has("2 of 2").press("<esc>");
    Player::new("").has("the file is empty").has("a adds the first entry");
}

#[test]
fn the_text_stops_at_its_longest_line_and_comes_back() {
    let mut player = Player::new(&format!("a: 1\nb: {}end\n", "x".repeat(60)));
    player.press("<tab>");
    for _ in 0..40 {
        player.press("<right>");
    }
    player.has("xxend");
    player.press("<tab>j").has("   1   a: 1");
}

#[test]
fn an_undone_change_that_was_saved_is_still_one() {
    let mut player = Player::new("a: no\n");
    player.press("wts<enter>").has("is written").press("u");
    player
        .has("1 line changed")
        .has("a is as it was before, but different from the saved file, s writes it");
    player.press("s<enter>").has("is written");
    assert_eq!(player.file(), "a: no\n");
}

#[test]
fn a_word_with_capitals_is_found_in_another_form_too() {
    let mut player = Player::new(SHOP);
    player
        .press("/Image")
        .has(" of 2")
        .has_not("nothing found")
        .press("<esc>");
    player.press("/DEBUG").has("1 of 1").press("<esc>");
    player.press("/Nothing").has("nothing found");
}

#[test]
fn the_hidden_cursor_waits_at_the_chosen_line() {
    let mut player = Player::new(SHOP);
    assert_eq!(player.view.surface.rest, (0, 1));
    player.press("jj");
    assert_eq!(player.view.surface.rest, (0, 3));
    player.press("<tab>j");
    let (column, row) = player.view.surface.rest;
    let screen = player.screen();
    let line = format!("{:>4}", player.view.session.line + 1);
    assert!(
        column > 10 && screen.lines().nth(row.into()).unwrap().contains(&line),
        "{screen}"
    );
    player.press("<ctrl-l>");
    assert_eq!(player.view.surface.forgotten, 1);
}

#[test]
fn a_long_text_is_changed_without_waiting() {
    let entry = |number: usize| format!("service-{number}:\n  image: app:{number}\n  debug: no\n  ports: [1, 2]\n");
    let text: String = (0..500).map(entry).collect();
    assert!(text.len() > 20_000);
    let mut player = Player::new(&text);
    player.has("2000 lines").press("/service-400 image<enter><enter>");
    player
        .press("<back>x")
        .has("~")
        .press("<enter>")
        .has("app:400 is now app:40x")
        .has("1 line changed");
    player
        .press("w")
        .has("trap 401 of 500")
        .press("u")
        .has("no change is left");
    assert_eq!(player.text(), text);
    player
        .press("Uid<esc><esc>")
        .press("s")
        .has("1 line changed, 1999 stay")
        .press("<enter>")
        .has("is written");
    assert_eq!(player.file(), text.replace("app:400\n", "app:40x\n"));
}

#[test]
fn the_path_and_the_value_are_copied() {
    let mut player = Player::new(SHOP);
    player
        .press("/web ports<enter>y")
        .has("the path services.web.ports is sent to the clipboard of the terminal");
    player.press("Y").has("2 lines").press("/web debug<enter>Y");
    assert_eq!(
        player.view.surface.copied,
        ["services.web.ports", "- \"8080:80\"\n- \"8443:443\"\n", "no"]
    );
}

// ---- line by line

fn talk(text: &str, lines: &[&str]) -> (String, String) {
    let folder = new_folder();
    let file = folder.join("shop.yml");
    std::fs::write(&file, text).unwrap();
    let session = Session::new(Some(file.clone()), "shop.yml".into(), text.into()).unwrap();
    let options = Options {
        history: Some(stand_in),
        ..Options::default()
    };
    let mut output = Vec::new();
    let input = lines.join("\n") + "\n";
    plain::run(session, &options, &mut input.as_bytes(), &mut output).unwrap();
    let written = std::fs::read_to_string(&file).unwrap();
    std::fs::remove_dir_all(folder).unwrap();
    (String::from_utf8(output).unwrap(), written)
}

#[test]
fn a_screen_reader_can_do_the_same() {
    let (said, written) = talk(
        SHOP,
        &[
            "3",
            "1",
            "find debug",
            "1",
            "text off",
            "back",
            "add LEVEL: 3",
            "changes",
            "undo",
            "redo",
            "top",
            "traps",
            "path services.db",
            "delete",
            "save",
            "yes",
            "quit",
        ],
    );
    for expected in [
        "shop.yml, 24 lines, 1 trap. Type help for the commands.",
        "3. services: map, 2 entries\n",
        "1. web: map, 4 entries\n",
        "services.web, 4 entries:",
        "1 entry found.",
        "1. DEBUG in services.web.environment: no, trap: Programs with YAML 1.1",
        "services.web.environment.DEBUG, line 16: DEBUG: no, trap: Programs",
        "services.web.environment.DEBUG: no is now \"off\"\n",
        "services.web.environment.LEVEL is new\n",
        "Line 16, before: DEBUG: no",
        "Line 16, now: DEBUG: \"off\"",
        "0 entries with a trap.",
        "services.db is gone",
        "Write the file? yes or no > ",
        "shop.yml is written: ",
    ] {
        assert!(said.contains(expected), "no {expected:?} in\n{said}");
    }
    assert!(!said.contains('\x1b'));
    assert!(written.contains("DEBUG: \"off\"\n      LEVEL: 3\n") && !written.contains("postgres"));
}

#[test]
fn line_by_line_everything_can_be_read_out() {
    let items: String = (0..40).map(|number| format!("  - 10.0.0.{number}\n")).collect();
    let text = format!(
        "# keep in step with staging\nimage: nginx:1.27\ngreeting: |\n  Hello\n  We open at 9.\nhosts:\n{items}"
    );
    let (said, _) = talk(
        &text,
        &[
            "find staging",
            "1",
            "read",
            "path greeting",
            "read",
            "path hosts",
            "more",
            "36",
            "more",
            "quit",
        ],
    );
    for expected in [
        "1. image: nginx:1.27, comment # keep in step with staging\n",
        "line 1: # keep in step with staging\nline 2: image: nginx:1.27\n",
        "line 3: greeting: |\nline 4: Hello\nline 5: We open at 9.\n",
        "30. item 29: 10.0.0.29\nThere are 10 more, type more to go on.\n",
        "31. item 30: 10.0.0.30\n",
        "40. item 39: 10.0.0.39\n",
        "hosts[35], line 42: item 35: 10.0.0.35\n",
    ] {
        assert!(said.contains(expected), "no {expected:?} in\n{said}");
    }
    let help = talk("a: 1\n", &["help", "quit"]).0;
    assert!(help.lines().all(|line| line.chars().count() < 80), "{help}");
    let comments = talk("# one\n# two\n", &["read", "find two", "quit"]).0;
    assert!(
        comments.contains("There are only comments here") && comments.contains("line 2: # two\n"),
        "{comments}"
    );
}

/// The traps of a long file come later, and nobody may hear that there are none before they are known.
#[test]
fn line_by_line_the_traps_of_a_long_file_are_counted() {
    let entries: String = (0..3000)
        .map(|number| format!("host-{number}:\n  port: {number}\n"))
        .collect();
    let text = format!("{entries}last:\n  enabled: yes\n");
    assert!(text.len() > 20_000);
    let (said, _) = talk(&text, &["traps", "path last.enabled", "text no", "traps", "quit now"]);
    for expected in [
        "shop.yml, 6002 lines, 1 trap.",
        "1 entry with a trap.\n1. enabled in last: yes, trap: ",
        "enabled: yes, trap: ",
        "0 entries with a trap.",
    ] {
        assert!(said.contains(expected), "no {expected:?} in\n{said}");
    }
}

#[test]
fn line_by_line_nothing_is_lost_by_accident() {
    let (said, written) = talk(
        SHOP,
        &[
            "1", "set x", "nonsense", "77", "quit", "save", "no", "back", "back", "set 1", "path a.b", "path a[",
            "help", "history", "1", "history", "apart /", "quit now",
        ],
    );
    for expected in [
        "I do not know nonsense. Type help.",
        "Type save to write the file, or quit now to leave without it.",
        "Nothing is written.",
        "This is the top.",
        "First open a single value with its number.",
        "There is nothing at a.b.",
        "has a [ without a ]",
        "A number opens an entry.",
        "Not possible: this file is in no repository",
        "First save your changes",
    ] {
        assert!(said.contains(expected), "no {expected:?} in\n{said}");
    }
    assert_eq!(written, SHOP);
}

#[test]
fn line_by_line_a_map_is_taken_apart_and_history_is_read() {
    let folder = new_folder();
    let apart = format!("apart {}", folder.join("parts").display());
    let (said, _) = talk(SHOP, &["path services", &apart, "path services.web.image", "history"]);
    assert!(said.contains("2 files are in "), "{said}");
    assert!(folder.join("parts/web.yml").exists());
    assert!(
        said.contains("changed from nginx:1.26 to nginx:1.27: 2026-12-01"),
        "{said}"
    );
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn line_by_line_a_broken_and_an_empty_file_say_what_to_do() {
    let (said, _) = talk("a: 1\nb: \"x\n", &["1", "set 2"]);
    assert!(said.contains("The file cannot be read from line 2: "), "{said}");
    assert!(
        said.contains("Not possible: first the file has to be readable"),
        "{said}"
    );
    assert!(
        said.contains("Possible repair: write \" at the end of the value. Type repair to make it"),
        "{said}"
    );
    let (said, written) = talk("a: 1\nb: \"x\n", &["repair", "save", "y"]);
    assert!(
        said.contains("the possible repair is made") && said.contains("The top, 2 entries"),
        "{said}"
    );
    assert_eq!(written, "a: 1\nb: \"x\"\n");
    let (said, written) = talk("", &["add name: shop", "save", "y"]);
    assert!(said.contains("There is no entry here."), "{said}");
    assert_eq!(written, "name: shop\n");
}

// ---- keys that nobody planned

/// The same random numbers in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        // the steps of xorshift
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % sides as u64).unwrap()
    }
}

fn play_wildly(text: &str, seed: u64, count: usize) {
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let keys: Vec<u8> = (0..count).map(|_| dice.roll(256) as u8).collect();
    play_in_a_folder(text, &keys);
}

fn play_in_a_folder(text: &str, keys: &[u8]) {
    let folder = new_folder();
    let names_here = || -> Vec<_> {
        let files = std::fs::read_dir(".").unwrap();
        files.map(|file| file.unwrap().file_name()).collect()
    };
    let before = names_here();
    let options = Options {
        history: Some(stand_in),
        ..Options::default()
    };
    play(text, keys, &folder.join("shop.yml"), options);
    assert_eq!(names_here(), before, "the test has written files where it runs");
    std::fs::remove_dir_all(folder).unwrap();
}

/// Every input with which a random text or a random key broke a promise.
#[test]
fn what_broke_the_view_once_is_solved() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/found/view");
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|file| file.unwrap().path())
        .collect();
    files.sort();
    for file in files {
        println!("{}", file.display());
        let input = std::fs::read(file).unwrap();
        super::wild::play_input(&input, play_in_a_folder);
    }
}

#[test]
fn random_keys_break_nothing() {
    let texts = [
        SHOP,
        "",
        "a: &x {b: 1, b: 2}\nc: *x\n---\n- |\n  text\n-\n- {{ x }}\n",
        "{{- if .x }}\na: 1\n{{- else }}\na: {{ .b }}\n{{- end }}\nlist:\n  - 1\n",
        "a: \"x\nb: [1\nc:\td\n",
        "a: 1\r\nb:\r\n  - x: 日本\r\n    y: no\r\n",
    ];
    for (number, text) in texts.iter().enumerate() {
        for seed in 0..4 {
            play_wildly(text, number as u64 * 100 + seed + 1, 300);
        }
    }
    with_listed_files(|_, text| play_wildly(text, text.len() as u64 + 1, 150));
}

// ---- real files

/// Does something with every file of the list that `YMLIO_FILES` names. Without the variable there is none.
fn with_listed_files(work: impl Fn(&Path, &str) + Sync) {
    let Ok(list) = std::env::var("YMLIO_FILES") else { return };
    let list = std::fs::read_to_string(list).unwrap();
    let files: Vec<&Path> = list.lines().map(Path::new).collect();
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Ok(text) = std::fs::read_to_string(file) {
                        work(file, &text);
                    }
                }
            });
        }
    });
}

/// Each file is opened, every page of it is drawn, and parts and values go there and back.
#[test]
fn real_files_are_opened_changed_and_stay_as_they_were() {
    let count = Mutex::new(Count::default());
    let check = |file: &Path, text: &str| {
        let mut own = Count::default();
        check_text(text, file, &mut own);
        count.lock().unwrap().add(own);
    };
    check(Path::new("shop.yml"), SHOP);
    with_listed_files(check);
    let count = count.into_inner().unwrap();
    println!("{count:?}");
    assert!(count.problems.is_empty(), "{:#?}", count.problems);
}

#[derive(Default, Debug)]
struct Count {
    files: usize,
    broken: usize,
    templates: usize,
    parts: usize,
    parts_beside: usize,
    values: usize,
    refused: usize,
    commands: usize,
    problems: Vec<String>,
}

impl Count {
    fn add(&mut self, other: Count) {
        self.files += other.files;
        self.broken += other.broken;
        self.templates += other.templates;
        self.parts += other.parts;
        self.parts_beside += other.parts_beside;
        self.values += other.values;
        self.refused += other.refused;
        self.commands += other.commands;
        self.problems.extend(other.problems);
    }
}

fn check_text(text: &str, file: &Path, count: &mut Count) {
    const LONGEST: usize = 2_000_000;
    if text.len() > LONGEST {
        return;
    }
    count.files += 1;
    let session = match Session::new(Some("no/file.yml".into()), "file.yml".into(), text.into()) {
        Ok(session) => session,
        Err(problem) => return count.problems.push(format!("{}: {problem}", file.display())),
    };
    let paper = Paper::new(80, 24);
    let view = View::new(session, Theme::without_colours(), paper, Options::default());
    let mut player = Player {
        view,
        folder: new_folder(),
    };
    let mut wrong = |what: String| count.problems.push(format!("{}: {what}", file.display()));
    for (width, height) in [(80, 24), (140, 40), (41, 9)] {
        player.view.surface.terminal.backend_mut().resize(width, height);
        for keys in [
            "",
            "+",
            "<end>",
            "<pageup>",
            "<tab>",
            "<pagedown>",
            "<pagedown>",
            "<right>",
            "<left>",
            "<home>",
            "<tab>",
            "/a",
            "m",
            "<down>",
            "<enter>",
            "n",
            "w",
            "?",
            "<esc>",
            "-",
            "<esc>",
            "c",
            "J",
            "K",
            "i",
            "<esc>",
            "<esc>",
            "p",
            "<esc>",
        ] {
            player.press(keys);
            if player
                .screen()
                .chars()
                .any(|letter| letter.is_control() && letter != '\n')
            {
                wrong("a control character is on the screen".into());
            }
        }
    }
    if player.text() != text {
        wrong("looking around has changed the text".into());
    }
    let is_template = player.view.session.outline.is_template;
    if player.view.session.outline.problem.is_some() {
        count.broken += 1;
        return;
    }
    count.templates += usize::from(is_template);
    let session = &mut player.view.session;
    let entries = session.outline.entries.len();
    // parts go out and come back the same
    for id in (0..entries).step_by((entries / 25).max(1)) {
        session.here = Some(id);
        let Ok(area) = session.start_area() else { continue };
        if area.target.is_none() {
            continue;
        }
        count.parts += 1;
        let place = &area.place;
        let last = area.line_count() - 1;
        let is_same = (0..=last).all(|row| {
            let before = if row == 0 { place.before.as_str() } else { "" };
            let behind = if row == last { place.behind.as_str() } else { "" };
            let line = session.outline.line(place.first + row);
            let rest = line.strip_prefix(before).unwrap_or_default();
            rest.trim() == format!("{}{behind}", area.line(row)).trim()
        });
        count.parts_beside += usize::from(is_same && place.covers == area.line_count());
        if let Err(problem) = session.finish_area(&area) {
            count
                .problems
                .push(format!("{}: a part that nobody changed: {problem}", file.display()));
        }
    }
    if session.outline.text != text {
        count
            .problems
            .push(format!("{}: parts came back in another form", file.display()));
        return;
    }
    // values are set, the commands do the same, and everything goes back
    let single: Vec<_> = (0..entries)
        .filter(|id| {
            let entry = session.outline.entry(*id);
            entry.key.is_some() && !entry.is_collection() && !entry.has_action
        })
        .collect();
    let mut changed = 0;
    for (place, value) in [
        (0, "no"),
        (single.len() / 2, "3.10"),
        (single.len().saturating_sub(1), "a: b # c"),
    ] {
        let Some(id) = single.get(place).copied() else { continue };
        match session.set(id, value, ymlio_core::ReadAs::LikeBefore) {
            Ok(()) => changed += 1,
            Err(_) => count.refused += 1,
        }
    }
    count.values += changed;
    if session.is_changed()
        && let Some(commands) = session.commands()
    {
        count.commands += 1;
        let result = run_commands(text, &commands);
        if result.as_ref().ok() != Some(&session.outline.text) {
            count.problems.push(format!(
                "{}: the commands {commands:?} do not do the same",
                file.display()
            ));
        }
    }
    while session.has_steps() {
        session.undo().unwrap();
    }
    if session.outline.text != text {
        count
            .problems
            .push(format!("{}: the old text does not come back", file.display()));
    }
}
