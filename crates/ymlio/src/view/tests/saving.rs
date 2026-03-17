//! Saving, leaving and other programs that change the file.

use super::*;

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
    assert_eq!((player.text(), player.file()), ("l: [a]\n", "l: [x, a, a]\n".into()));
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
fn the_changes_that_fit_are_made_without_the_others() {
    let mut player = Player::new(SHOP);
    player.press("/web image<enter><enter><back>9<enter>/db image<enter><enter><back>8<enter>");
    player.press("/max-size<enter><enter><ctrl-u>20m<enter>/db image<enter>");
    let own = player.text().to_string();
    let theirs = SHOP.replace("  db:\n", "  database:\n");
    player.write_outside(&theirs);
    player.press("s").has("r read it again").has("y copy the command");
    player
        .press("r")
        .has("not all changes fit")
        .has("services.db.image does not fit there: there is nothing")
        .has("Nothing was written. Only these do not fit there:")
        .has("r make the others there");
    player.press("y").has("the command is sent to the clipboard");
    assert_eq!(
        player.view.surface.copied,
        [player.view.session.commands().unwrap().join("\n")]
    );
    player.press("<esc>").has("nothing is written").has("3 lines changed");
    assert_eq!((player.text(), player.file()), (own.as_str(), theirs.clone()));
    assert_eq!(player.here(), "services.db.image");
    player
        .press("srr")
        .has("read again, 2 own changes are made there, left out: services.db.image")
        .has("2 lines changed")
        .press("<enter>")
        .has("is written");
    let made = theirs.replace("nginx:1.27", "nginx:1.29").replace("10m", "20m");
    assert_eq!(player.file(), made);
}

#[test]
fn what_is_left_out_is_agreed_on_first() {
    let mut player = Player::new(SHOP);
    player.press("/web image<enter><enter><back>9<enter>/db image<enter><enter><back>8<enter>");
    player.press("<enter><back>9<enter>/8080<enter>d");
    let theirs = SHOP.replace("  db:\n", "  database:\n");
    player.write_outside(&theirs);
    player.press("sr").has("not all changes fit");
    // now one more has lost its place
    player.write_outside(&theirs.replace("    ports:\n", "    open:\n"));
    player
        .press("r")
        .has("services.web.ports[0]")
        .has("not all changes fit");
    player
        .press("r")
        .has("1 own change is made there, left out: services.db.image,")
        .has("services.web.ports[0]")
        .press("<esc>");
    // nothing fits into a broken file, but the commands can still be taken along
    player.write_outside("a: [\n");
    player
        .press("sr")
        .has("the new file cannot be read: line 1, column 4: the [ is never closed")
        .has("your changes are still here");
    player.press("sy").has("the command is sent to the clipboard");
}

#[test]
fn a_repair_is_left_out_if_the_new_file_can_be_read() {
    let mut player = Player::new("a: \"1\nb: 2\n");
    player.press("r").has("the possible repair is made");
    player.press("/b<enter><enter><ctrl-u>3<enter>").has("b: 2 is now 3");
    let theirs = "a: 1\nb: 2\nc: 1\n";
    player.write_outside(theirs);
    player
        .press("sr")
        .has("a change of the whole text cannot be repeated there")
        .press("y")
        .has("there is no command for these changes")
        .press("r<enter>");
    assert_eq!(player.file(), theirs.replace('2', "3"));
}

#[test]
fn the_new_file_can_be_read_after_all_changes_are_undone() {
    let mut player = Player::new("a: 1\n");
    player.press("<enter>2<enter>");
    player.write_outside("a: 3\n");
    player.press("u").has("changed outside");
    player
        .press("sr")
        .has("read again, here is the new file")
        .has_not("changed outside");
    assert_eq!(player.text(), "a: 3\n");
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
fn a_file_that_was_changed_and_then_deleted_can_be_written_again() {
    let mut player = Player::new(SHOP);
    player.press("<enter>2<enter>");
    player.write_outside("other: 1\n");
    std::fs::remove_file(player.folder.join("shop.yml")).unwrap();
    assert!(player.view.session.look_outside(true));
    player
        .press("s")
        .has("save shop.yml?")
        .press("<enter>")
        .has("is written");
    assert_eq!(player.file(), SHOP.replace("name: shop", "name: shop2"));
}

#[test]
fn an_undone_change_that_was_saved_is_still_one() {
    let mut player = Player::new("a: no\n");
    player.press("wts<enter>").has("is written").press("u");
    player
        .has("1 line changed")
        .has("a is as it was before, but different from the saved file, s writes it");
    // and made again it is none
    player
        .press("U")
        .has("a is changed again, as in the saved file")
        .press("s")
        .has("nothing to save");
    player
        .press("<enter><ctrl-u>x<enter>u")
        .has("a is as it was before, as in the saved file");
    player.press("u").press("s<enter>").has("is written");
    assert_eq!(player.file(), "a: no\n");
}

#[test]
fn a_file_that_is_the_same_again_is_not_called_changed() {
    let mut player = Player::new(SHOP);
    player.press("<enter>2<enter>");
    player.write_outside("");
    player.has("changed outside").has("s asks what to do");
    player.write_outside(SHOP);
    player
        .has("the file is the same again")
        .has_not("changed outside")
        .press("s<enter>")
        .has("is written");
    assert_eq!(player.file(), SHOP.replace("name: shop", "name: shop2"));
}

#[test]
fn the_command_for_several_deleted_entries_does_the_same() {
    // the second item is the first one after that, and the comment at the top stays only for the first key
    for (text, keys, expected) in [
        (
            "l:\n  - a\n  - b\n  - c\n",
            "jdd",
            vec!["ymlio delete shop.yml 'l[0]'", "ymlio delete shop.yml 'l[0]'"],
        ),
        (
            "a: 1\n# b\nb: 2\nc: 3\n",
            "dd",
            vec!["ymlio delete shop.yml a", "ymlio delete shop.yml b"],
        ),
        ("a: 1\nb: 2\nc: 3\n", "dd", vec!["ymlio delete shop.yml a b"]),
        (
            "l:\n  - a\n  - b\n  - c\n",
            "GdGd",
            vec!["ymlio delete shop.yml 'l[2]' 'l[1]'"],
        ),
    ] {
        let mut player = Player::new(text);
        let commands = player.press(keys).view.session.commands();
        assert_eq!(commands.unwrap(), expected, "{text}");
    }
}

#[test]
fn the_page_of_a_markdown_file_is_written_back_as_it_is_now() {
    let (page, other) = ("---\n\na: b: c\n", "---\n\nanother page: b: c\n");
    let open = || {
        let text = format!("---\na: 1\nb: 2\n{page}");
        let mut player = Player::with_file("page.md", &text, (120, 24), Options::default());
        player.has_not("another page").press("<enter>1<enter>");
        player
    };
    let written = |player: &Player| std::fs::read_to_string(player.folder.join("page.md")).unwrap();
    let mut player = open();
    player.press("s<enter>").has("is written");
    assert_eq!(written(&player), format!("---\na: 11\nb: 2\n{page}"));
    // another program changes only the page, or the YAML too
    let mut player = open();
    std::fs::write(player.folder.join("page.md"), format!("---\na: 1\nb: 2\n{other}")).unwrap();
    player.view.session.look_outside(true);
    player.press("s<enter>").has("is written");
    assert_eq!(written(&player), format!("---\na: 11\nb: 2\n{other}"));
    let mut player = open();
    std::fs::write(player.folder.join("page.md"), format!("---\na: 1\nb: 3\n{other}")).unwrap();
    player.press("s<enter>").has("changed by another program");
    player.press("r<enter>").has("is written");
    assert_eq!(written(&player), format!("---\na: 11\nb: 3\n{other}"));
    // a second line with three dashes would end the YAML there
    let mut player = open();
    player.press("-ggi<end><enter>---<ctrl-s>s<enter>");
    assert_eq!(written(&player), format!("---\na: 1\nb: 2\n{page}"));
}

#[test]
fn the_command_names_the_document_and_a_key_with_an_odd_name() {
    let text = "a: 1\n---\nb: 2\n";
    let mut player = Player::with(text, (120, 24), Options::default());
    player.press("G<left>dG<enter>1<enter>");
    let commands = player.view.session.commands().unwrap();
    let expected = [
        "ymlio delete --whole --document 2 shop.yml",
        "ymlio set --document 1 shop.yml a 11",
    ];
    assert_eq!(commands, expected);
    assert_eq!(run_commands(text, &commands).unwrap(), "a: 11\n");
    // the first change made the key, and only the second one is left
    let mut player = Player::new("image: x\n");
    player.press("aimagee: 1<enter>t");
    assert_eq!(player.text(), "image: x\nimagee: \"1\"\n");
    let commands = player.view.session.commands().unwrap();
    assert_eq!(commands, ["ymlio set --create --text shop.yml imagee 1"]);
}
