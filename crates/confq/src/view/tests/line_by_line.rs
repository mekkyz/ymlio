//! Questions and answers line by line.

use super::*;

fn talk(text: &str, lines: &[&str]) -> (String, String) {
    talk_beside(text, text, lines)
}

/// Another program has written `now` after the view has read `text`.
fn talk_beside(now: &str, text: &str, lines: &[&str]) -> (String, String) {
    talk_about("shop.yml", now, text, lines)
}

fn talk_about(name: &str, now: &str, text: &str, lines: &[&str]) -> (String, String) {
    let folder = new_folder();
    let file = folder.join(name);
    std::fs::write(&file, now).unwrap();
    let session = Session::new(Some(file.clone()), name.into(), text.into()).unwrap();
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
fn everything_can_be_read_out() {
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
fn the_traps_of_a_long_file_are_counted() {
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
fn nothing_is_lost_by_accident() {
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
fn the_changes_that_do_not_fit_are_read_out() {
    let (text, now) = ("a:\n  x: 1\nb: 1\n", "c:\n  x: 1\nb: 1\n");
    let start = ["path a.x", "set 2", "path b", "set 2", "save", "yes", "yes"];
    let (said, written) = talk_beside(now, text, &[&start[..], &["yes", "save", "yes"]].concat());
    for expected in [
        "Read it again and make your changes there? yes or no > ",
        "a.x does not fit there: there is nothing at a: the keys are c, b.\nMake the other changes there? yes or no > ",
        "read again, 1 own change is made there, left out: a.x",
    ] {
        assert!(said.contains(expected), "no {expected:?} in\n{said}");
    }
    assert_eq!(written, now.replace("b: 1", "b: 2"));
    let (said, written) = talk_beside(now, text, &[&start[..], &["no", "changes"]].concat());
    assert!(
        said.contains("your changes are still here.") && said.contains("Line 2, now: x: 2"),
        "{said}"
    );
    assert_eq!(written, now);
}

#[test]
fn a_map_is_taken_apart_and_history_is_read() {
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
fn a_page_has_no_history_here() {
    let page = "---\ntitle: Tasks\n---\n\n- bake a cake\n";
    let (said, _) = talk_about("tasks.md", page, page, &["history", "quit"]);
    assert!(
        said.contains("older values of a Markdown file are not shown here") && !said.contains("cake"),
        "{said}"
    );
}

#[test]
fn a_broken_and_an_empty_file_say_what_to_do() {
    let (said, _) = talk("a: 1\nb: \"x\n", &["1", "set 2"]);
    assert!(said.contains("The file cannot be read from line 2: "), "{said}");
    assert!(
        said.contains("Not possible: the file has to be readable first"),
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
    let left = "Line 2 still cannot be read: the alias \"*foo\" has no anchor before it.\nWrite the file?";
    let (said, written) = talk("a: \"x\nb: *foo\n", &["repair", "save", "y"]);
    assert!(said.contains(left), "{said}");
    assert_eq!(written, "a: \"x\"\nb: *foo\n");
    for text in ["", "a: 1\n"] {
        let (said, written) = talk(text, &["add host: *.example.com", "save", "y"]);
        assert!(said.contains("the alias \"*...\" has no anchor before it"), "{said}");
        assert_eq!(written, text);
    }
    let (said, written) = talk("", &["add name: shop", "save", "y"]);
    assert!(said.contains("There is no entry here."), "{said}");
    assert_eq!(written, "name: shop\n");
}
