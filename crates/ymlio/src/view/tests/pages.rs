//! Taking apart, older values, and what holds for every page.

use super::*;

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
    let json = |name: &str, text: &str| Player::with_file(name, text, (80, 24), Options::default());
    let text = "{\n  \"a\": 1, // one\n  \"b\": 2\n}\n";
    for name in ["a.jsonc", "a.json"] {
        let mut player = json(name, text);
        player.press("p").has("a.json").has("b.json").has("1 // one");
        player.has(&format!("ymlio split {name} --json -o"));
    }
    json("a.jsonl", "{\"a\": 1}\n{\"a\": 2}\n")
        .press("p")
        .has("this file has a JSON value on each line");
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
    player.wait_for_past();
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
    player.wait_for_past();
    player
        .press("j")
        .has("this file is in no repository, git init starts one")
        .press("h")
        .has("enter change");
}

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
