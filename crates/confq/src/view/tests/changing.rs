//! Values, entries, parts and whole texts.

use super::*;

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
        .has("a text in quotes");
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
fn a_new_key_that_the_program_does_not_know_gets_a_note() {
    let text = "services:\n  web:\n    image: nginx\n";
    let mut player = Player::with_file("compose.yml", text, (130, 24), Options::default());
    player
        .press("/web<enter>arestart: always<enter>")
        .has("services.web.restart is new   u undoes it");
    player
        .press("/web<enter>aprots: []<enter>")
        .has("services.web.prots is new. Compose does not know services.web.prots, did you mean ports");
    assert!(player.text().ends_with("    prots: []\n"));
}

#[test]
fn a_typed_comment_stays_with_the_new_entry() {
    for (typed, line) in [
        ("port: 80 # Ada needs it", "port: 80 # Ada needs it"),
        ("port: {b: 1} # c", "port: {b: 1} # c"),
        ("port: \"80 # no comment\"", "port: \"80 # no comment\""),
        ("{port: 80} # c", "port: 80 # c"),
    ] {
        let mut player = Player::new("a: 1\n");
        player.press("a").press(typed).has(&format!("+  2 ┃ {line}"));
        player.press("<enter>").has("port is new");
        assert_eq!(player.text(), format!("a: 1\n{line}\n"));
    }
    let mut player = Player::new("a: 1\n");
    player
        .press("aport: # why<enter>")
        .has("the new value is only a comment");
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
fn the_entry_above_is_chosen_when_the_last_one_goes() {
    let mut player = Player::new("a: 1\nb: 2\nc: 3\n");
    player.press("Gd").has("c is gone").has("▌  b  2");
    assert_eq!(player.here(), "b");
    player.press("dd").has("a is gone");
    assert_eq!(player.text(), "{}\n");
    player.press("uuu");
    assert_eq!(player.text(), "a: 1\nb: 2\nc: 3\n");
    // inside of a map it is the map
    let mut player = Player::new("a:\n  b: 1\n  c: 2\nd: 3\n");
    player.press("/c<enter>d").has("a.c is gone");
    assert_eq!(player.here(), "a");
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
    player.press("u").has("there is nothing to undo");
    assert_eq!(player.text(), SHOP);
    player
        .press("U<ctrl-r>U")
        .has("volumes.z is changed again")
        .press("U")
        .has("there is nothing to redo");
    assert_eq!(player.text(), last);
    // a new change ends what could be made again
    player.press("uu<esc>g<enter>3<enter>U").has("there is nothing to redo");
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
    let parts = player.view.surface.edited.iter().map(|(_, text, _)| text.as_str());
    let ports = "- \"8080:80\"\n- \"8444:443\"\n";
    assert_eq!(parts.skip(1).collect::<Vec<_>>(), [ports, ports, "[\n", "[1]\n"]);

    let mut player = Player::new("a: 1\nb: \"x\n");
    player.view.surface.editor = |text| Ok((text.replace("\"x", "\"x\""), None));
    player.press("e").has("the file can be read");
    assert_eq!(
        player.view.surface.edited,
        [("document.yml".to_string(), "a: 1\nb: \"x\n".to_string(), 2)]
    );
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
        .has("mistake on line 5")
        .has("×  5 ┃     - \"80:80")
        .has("▲ ")
        .has("image  x")
        .has("▲ possible repair, r makes it: ")
        .has("r possible repair")
        .has("i edit here");
    player
        .press("d")
        .has("the file has to be readable first")
        .press("a")
        .has("the file has to be")
        .press("p");
    player.has("the file has to be").press("t").has("the file has to be");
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
fn a_possible_repair_at_the_bottom_is_seen_as_a_whole() {
    let text = format!("a:\n{}  - b: \"80\n  - c: 1\n", "  - x\n".repeat(40));
    for height in 8..30 {
        let mut player = Player::with(&text, (110, height), Options::default());
        player
            .has("× 42 ┃   - b: \"80")
            .has("possible repair, r makes it: write \" at the end of the")
            .has("│         value");
    }
}

#[test]
fn a_possible_repair_is_made_by_a_key_and_undone() {
    let text = "name: shop\nweb: a: b\ndb:\n  image: x\n";
    let mut player = Player::new(text);
    player
        .has("mistake on line 2")
        .press("r")
        .has("the possible repair is made")
        .has("u undo");
    assert_eq!(player.text(), text.replace("a: b", "\"a: b\""));
    assert_eq!(player.file(), text, "nothing is written before s");
    player.press("u").has("mistake on line 2");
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
    player.has("this is not YAML, it looks like").has_not("possible repair");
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
fn an_alias_without_an_anchor_is_never_written() {
    let no_anchor = "the alias \"*x\" has no anchor before it";
    let wide = |text: &str| Player::with(text, (160, 24), Options::default());
    let mut player = wide("a: 1\nb: [1]\n");
    player.press("<enter><ctrl-u>*x<enter>").has(no_anchor).press("<esc>");
    player.press("ac: *x<enter>").has(no_anchor).press("<esc>");
    player.press("i<back>*x<ctrl-s>").has(no_anchor);
    assert_eq!(player.text(), "a: 1\nb: [1]\n");

    for text in ["", "# c\n"] {
        let mut player = wide(text);
        player.press("aa: *x<enter>").has(no_anchor).press("<esc>");
        assert_eq!(player.text(), text);
        player
            .press("i<home>a: *x<enter><ctrl-s>")
            .has("cannot be read")
            .has(no_anchor);
        player.press("s").has("this cannot be written").press("<enter>");
        assert_eq!(player.file(), text);
        assert!(player.view.session.save().is_err());
        assert_eq!(player.file(), text);
    }
    let mut player = wide("");
    player.press("ia: [1<ctrl-s>").press("s").has("this cannot be written");
    assert_eq!(player.file(), "");

    // the mistake was there before
    let mut player = wide("a: *x\nb: 1\n");
    player
        .press("jj<enter><ctrl-u>2<enter>")
        .press("s")
        .has("still cannot be read")
        .press("<enter>");
    assert_eq!(player.file(), "a: *x\nb: 2\n");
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
        .has("trap 1 of 2: image is on line 5 too, programs take only one of them");
    player
        .press("w")
        .has("trap 2 of 2: image is on line 2 too")
        .press("<enter>")
        .has("web.image appears twice");
    player
        .press("t")
        .has("appears twice")
        .press("d")
        .has("web.image is gone")
        .has_not("twice");
    assert_eq!(player.text(), "web:\n  image: one\n  port: 80\n");
    player.press("u").has("image  twice");
    // in a template only one of them may be written
    let mut player = Player::new("{{ if .x }}\na: 1\n{{ else }}\na: 2\n{{ end }}\n");
    player
        .has("template")
        .has_not("twice")
        .press("<enter>")
        .has("only the template decides");
    let mut player = Player::new("a: {b: 1, b: 2}\n");
    player.press("wd").has("a.b is gone");
    assert_eq!(player.text(), "a: {b: 2}\n");
    // another line needs its anchor
    let text = "a:\n  b: &x 1\n  b: 2\nc: *x\n";
    let mut player = Player::new(text);
    player.press("wd").has("i on a opens its text");
    assert_eq!(player.text(), text);
}

#[test]
fn one_of_two_equal_keys_takes_only_its_own_comments_along() {
    let text =
        "a:\n  # about the first x\n  x: 1\n  # about y\n  y: 2\n  x: 3 # beside\n  # below\n\n  # a note\nb: 1\n";
    for (text, line, gone) in [
        (text, 3, "  # about the first x\n  x: 1\n"),
        (text, 6, "  x: 3 # beside\n  # below\n"),
        ("x: 1\ny: 2\nx: 3\n\n# end\n", 3, "x: 3\n"),
        ("# top\nx: 1\n# y\n\"x\": 3\n", 2, "x: 1\n"),
        ("a:\r\n  x: 1\r\n  # x\r\n  x: 3\r\n# b\r\nb: 1\r\n", 2, "  x: 1\r\n"),
        ("- x: 1\n  # x\n  x: 3\n  # y\n  y: 1\n- 1\n", 3, "  # x\n  x: 3\n"),
        (
            "a: 1\n---\nx:\n  y: 1\n# x\nx: |\n  text\n\n# end\n",
            6,
            "# x\nx: |\n  text\n",
        ),
    ] {
        let mut player = Player::new(text);
        player.view.session.start_at(line, None);
        player.press("d").has("x is gone");
        assert_eq!(player.text(), text.replacen(gone, "", 1), "line {line} of {text:?}");
        player.press("u");
        assert_eq!(player.text(), text);
    }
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

#[test]
fn a_pasted_text_with_lines_says_what_happens_to_them() {
    let words = "each line break is a blank now";
    let mut player = Player::new("a: 1\nb: 2\n");
    player.press("<enter><ctrl-u>");
    player.take(Event::Paste("npm ci\nnpm test\n".into()));
    player.has(words).press("<esc>a");
    player.take(Event::Paste("c: npm ci\r\n  npm test".into()));
    player.has(words).press("<esc>a");
    player.take(Event::Paste("c: npm ci\n".into()));
    player.has_not(words);
}

#[test]
fn a_json_file_keeps_its_comments_and_stays_json() {
    let text = "{\n  // the port\n  \"port\": 80, /* web */\n  \"tags\": [],\n}\n";
    let mut player = Player::with_file("shop.jsonc", text, (80, 24), Options::default());
    player.press("<enter><back><back>1e5");
    player.has("a number").has_not("YAML");
    player.press("<enter><down>aweb<enter>");
    let expected = text.replace("80", "1e5").replace("[]", "[\"web\"]");
    assert_eq!(player.text(), expected);
    player.press("s<enter>").has("shop.jsonc is written");
    assert_eq!(
        std::fs::read_to_string(player.folder.join("shop.jsonc")).unwrap(),
        expected
    );
    let broken = "{\n  \"port\": 80 // web\n  \"tags\": []\n}\n";
    let mut player = Player::with_file("shop.json", broken, (80, 24), Options::default());
    player.has("a comma is missing").press("r");
    player.has("80, // web");
}

#[test]
fn a_new_entry_in_json_can_have_its_comma() {
    let new = |text: &str, keys: &str| {
        let mut player = Player::with_file("a.json", text, (80, 24), Options::default());
        player.press(keys);
        player.view.session.outline.text.clone()
    };
    assert_eq!(new("{\"a\": 1}\n", "a\"b\": 80,<enter>"), "{\"a\": 1, \"b\": 80}\n");
    assert_eq!(new("{\"a\": 1}\n", "ab: \"x\",<enter>"), "{\"a\": 1, \"b\": \"x\"}\n");
    assert_eq!(new("[1]\n", "a\"x\",<enter>"), "[1, \"x\"]\n");
    // here the comma is a part of the text
    assert_eq!(new("{\"a\": 1}\n", "ab: x,<enter>"), "{\"a\": 1, \"b\": \"x,\"}\n");
    let mut player = Player::new("a: 1\n");
    player.press("ab: 80,<enter>");
    assert_eq!(player.view.session.outline.text, "a: 1\nb: 80,\n");
}

#[test]
fn a_number_that_json_does_not_have_is_named() {
    let mut player = Player::with_file("a.json", "{\"a\": 1}\n", (120, 24), Options::default());
    player.press("<enter><ctrl-u>007<enter>").has("because JSON has no 007");
}

#[test]
fn the_message_shows_the_value_that_was_changed() {
    let mut player = Player::with_file("a.json", "\"x\"\n", (120, 24), Options::default());
    player.press("<enter><ctrl-u><tab>{\"a\": 5<enter>");
    player
        .press("<esc><enter><ctrl-u><tab>{\"a\": 5}<enter>")
        .has("is now {\"a\": 5}");
}

#[test]
fn quotes_are_offered_only_where_they_help() {
    let open = |text: &str| Player::with(text, (140, 34), Options::default());
    // the item with the dash is a part of the text above it, and quotes would not change that
    let text = "l:\n  - a\n    - b\n";
    let mut player = open(text);
    player.press("w").has("This is no new item").has_not("put quotes");
    player.press("t").has("this is a text already");
    assert_eq!(player.text(), text);
    // the trap is the key
    let mut player = open("on: x\n");
    player.press("w").has("read on as true").has_not("put quotes");
    player.press("t").has("this is a text already");
    let mut player = open("on: no\n");
    player.press("w").has("put quotes").press("t");
    assert_eq!(player.text(), "on: \"no\"\n");
}

#[test]
fn a_whole_document_can_go() {
    let text = "# top\n\na: 1\n---\n# b\nb: 2\nc: 3\n---\nd: 4\n";
    let mut player = Player::with(text, (120, 24), Options::default());
    player.press("-gjd").has("b: 2 is gone, 4 lines");
    assert_eq!(player.text(), "# top\n\na: 1\n---\nd: 4\n");
    assert_eq!(player.here(), "d: 4");
    let commands = player.view.session.commands().unwrap();
    assert_eq!(commands, ["confq delete --whole --document 2 shop.yml"]);
    assert_eq!(run_commands(text, &commands).unwrap(), player.text());
    player.press("u").has("document 2 is as it was before");
    assert_eq!(player.text(), text);
    // the last one is chosen after the last one went
    player.press("G<left>d");
    assert_eq!(player.text(), "# top\n\na: 1\n---\n# b\nb: 2\nc: 3\n");
    // a file with one document stays a file with one
    let mut player = Player::new("- a\n");
    player.press("d");
    assert_eq!(player.text(), "[]\n");
    player.press("d").has("this is the whole document");
}

#[test]
fn a_part_of_json_that_does_not_fit_is_not_said_to_fit() {
    let mut player = Player::with_file("a.json", "{\"m\": {}}\n", (120, 24), Options::default());
    player.press("i").has("this fits");
    player.press("<ctrl-k>\"a\": 1,<enter>\"b\": 2");
    player.has("line 1: a map needs braces in JSON").has_not("this fits");
    player
        .press("<ctrl-k><ctrl-k>{\"a\": 1,<enter>\"b\": 2}")
        .has("this fits");
}
