//! Moving, searching and what the page shows.

use super::*;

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

/// The arrows go through the text after esc, and there a line can be in a part that was closed.
#[test]
fn keys_work_only_at_an_entry_that_the_tree_shows() {
    let page = |name: &str| format!("  {name}:\n    title: {name}\n    url: /{name}\n    pages:\n      - old {name}\n");
    let text = format!(
        "menu:\n{}footer: 1\n",
        ["a", "b", "c", "d", "e", "f", "g"].map(page).concat()
    );
    let mut player = Player::new(&text);
    player
        .press("/menu a<enter>")
        .has("▌  ▸ a")
        .press("i<esc>")
        .has("nothing changed");
    player.press("<down><down>").has("▌      url  /a");
    assert_eq!(player.here(), "menu.a.url");
    player.press("d").has_not("url  /a").has("menu.a.url is gone");
    assert_eq!(player.text(), text.replace("    url: /a\n", ""));
    // the same with tab, a click and the wheel
    let is_shown = |player: &Player| {
        let session = &player.view.session;
        session.rows.get(session.row).copied() == session.here
    };
    let mut player = Player::new(&text);
    player.press("<tab>G<up><up>");
    assert!(
        player.here().starts_with("menu.g.") && is_shown(&player),
        "{}",
        player.screen()
    );
    player.click_on("title: f");
    assert_eq!(player.here(), "menu.f.title");
    player.has("▌      title  f");
    for _ in 0..3 {
        player.mouse(MouseEventKind::ScrollUp, 60, 5);
    }
    assert!(is_shown(&player), "{}", player.screen());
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

#[test]
fn a_trap_in_a_file_without_entries_chooses_none() {
    let mut player = Player::new("# a\u{10}b\n");
    player.press("w").has("trap 1 of 1");
    assert_eq!(player.view.session.here, None);
}

#[test]
fn json_is_described_as_json_programs_read_it() {
    let size = (140, 34);
    let open = |name: &str, text: &str| Player::with_file(name, text, size, Options::default());
    // the parts would be YAML files, and those cannot hold the comments
    let commented = "{\n  // c\n  \"a\": {\"b\": 1, \"c\": 2}\n}\n";
    let mut player = open("launch.json", commented);
    player.has_not("take apart");
    player
        .press("p")
        .has("ymlio split launch.json --json makes .json files");
    open("a.json", &commented.replace("// c", "")).has("take apart");
    // lint says the same
    let mut player = open("a.json", "{\n  \"a\": 1,\n  'b': 2\n}\n");
    player.has("1 trap").press("w").has("only JSON5 allows single quotes");
    player.has_not("put quotes");
    let mut player = open("a.json", "{\n  \"a\": 1,\n  \"b\": True\n}\n");
    player.press("w").has("needs double quotes in JSON").has("put quotes");
    // below the mistake, the keys of two maps look like those of one
    let two = "{\n  \"v\": 1\n  \"l\": [\n    {\n      \"a\": 1\n    },\n    {\n      \"a\": 2\n    }\n  ]\n}\n";
    open("a.json", two).has("mistake on line 3").has_not("trap");
    // above it, two equal keys are still sure
    Player::with("a: 1\na: 2\nb: \"\n", size, Options::default()).has("2 traps");
}

#[test]
fn the_command_names_the_document() {
    let mut player = Player::with("a: 1\n---\na: 2\n", (140, 34), Options::default());
    player.press("+gj").has("ymlio get shop.yml a --document 1");
    player.press("G").has("ymlio get shop.yml a --document 2");
    let mut player = Player::with("a: 1\n", (140, 34), Options::default());
    player.has("ymlio get shop.yml a").has_not("--document");
}
