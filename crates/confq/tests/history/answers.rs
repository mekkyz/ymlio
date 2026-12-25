//! The table, the JSON, the messages and the program.

use super::files::{WEB, split_repository};
use super::*;

#[test]
fn the_table_fits_into_80_columns() {
    let repository = Repository::new("width");
    let long = "registry.example.org/a/very/long/way/to/an/image/that/does/not/fit/into/any/line:";
    let text = |tag: &str| {
        format!(
            "services:\n  a-service-with-a-really-long-name-of-its-own:\n    an-equally-long-key-for-a-value: {long}{tag}\n    \
             x: 日本語日本語日本語日本語日本語日本語日本語日本語日本語日本語日本語\n    t: |\n      {}\n      end\n",
            "word ".repeat(40).trim()
        )
    };
    let author = "Somebody With Quite A Long Name";
    let subject = "a subject that goes on and on and on and on and on and on and on and on and on and on";
    repository.commit(author, subject, &[("a.yml", &text("1"))]);
    repository.commit(author, subject, &[("a.yml", &text("2").replace("end", "the end"))]);
    repository.delete("a.yml");
    let folder = "a-folder-with-a-long-name/another-folder-with-a-long-name/one-more-folder/values.yml";
    repository.commit("日本語日本語日本語", subject, &[(folder, &text("2"))]);
    let path = "services.a-service-with-a-really-long-name-of-its-own";
    let key = format!("{path}.an-equally-long-key-for-a-value");
    for path in [Some(path), Some(key.as_str()), Some(""), None] {
        let report = history(&request_for(&repository, folder, path)).unwrap();
        let text = table(&report);
        for line in text.lines() {
            let columns: usize = line
                .chars()
                .map(|character| if character > '\u{2000}' { 2 } else { 1 })
                .sum();
            // only a place is never cut
            let is_place = line.contains(&key) || line.contains(folder);
            assert!(columns <= 80 || is_place, "{columns} columns: {line}");
        }
        // who, when and why for each commit, and the whole place of each change
        let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let commits = report.changes.chunk_by(|one, two| one.commit == two.commit).count();
        assert_eq!(words.matches(subject).count(), commits, "{text}");
        assert!(words.contains(author), "{text}");
        let has_paths = path != Some(key.as_str());
        assert_eq!(words.contains(&key), has_paths, "{text}");
        // without a width everything of a change is on its line, and nothing is cut
        let layout = layout(None, false);
        let text = to_text(&report, &layout);
        assert!(!text.contains("...") || text.contains("word ... (2 lines)"), "{text}");
        let has_whole_lines = path.is_none_or(|path| path == key);
        for line in text.lines().filter(|line| has_whole_lines && !line.contains("guess: ")) {
            assert!(line.starts_with("2026-01-") && line.ends_with(subject), "{line}");
            assert!(path.is_some() || line.contains("  services.a-service-"), "{line}");
        }
    }
    let single = history(&request(&repository, folder, &key)).unwrap();
    assert!(
        table(&single).contains("line:1\n"),
        "the end of both values is shown: {}",
        table(&single)
    );
}

/// What somebody sees who asks for a value and for the whole file.
#[test]
fn a_table_for_a_narrow_terminal_and_one_for_a_pipe() {
    let repository = Repository::new("two-tables");
    let text = |name: &str, tag: &str| {
        let entry = "OTEL_EXPORTER_OTLP_ENDPOINT=http://collector.example.org:4318";
        format!("services:\n  {name}:\n    image: ad:{tag}\n    memory: 300M\n    environment: [{entry}]\n")
    };
    repository.commit(
        "Alice",
        "set memory limits for all of the services (#460)",
        &[("a.yml", &text("adservice", "1"))],
    );
    repository.commit(
        "Bob",
        "[ad] rename adService to ad (#1832)",
        &[("a.yml", &text("ad", "1"))],
    );
    repository.commit("Carol", "new image", &[("a.yml", &text("ad", "2"))]);
    let show = |path: Option<&str>, width| {
        let report = history(&request_for(&repository, "a.yml", path)).unwrap();
        repository.hide_ids(&to_text(&report, &layout(width, false)))
    };
    let memory = Some("services.ad.memory");
    let expected = "\
2026-01-03  ID  Bob    renamed  services.adservice -> services.ad
            [ad] rename adService to ad (#1832)
            guess: 3 of 3 values match
2026-01-02  ID  Alice  added    300M
            set memory limits for all of the services (#460)
";
    assert_eq!(show(memory, Some(80)), expected);
    let expected = "\
2026-01-03  ID  Bob    renamed  services.adservice -> services.ad  [ad] rename adService to ad (#1832)
            guess: 3 of 3 values match
2026-01-02  ID  Alice  added    300M                               set memory limits for all of the services (#460)
";
    assert_eq!(show(memory, Some(130)), expected);
    assert_eq!(show(memory, None), expected);
    let expected = "\
2026-01-04  ID  Carol  new image
  services.ad.image  ad:2
2026-01-02  ID  Alice
            set memory limits for all of the
            services (#460)
  services.ad.memory  300M
  services.ad.environment[OTEL_EXPORTER_OTLP_ENDPOINT=]
    OTEL_EXPORTER_OTLP_ENDPOINT=http://collect...
";
    assert_eq!(show(None, Some(49)), expected);
    let expected = "\
2026-01-04  ID  Carol  services.ad.image                                      ad:2  new image
2026-01-02  ID  Alice  services.ad.memory                                     300M  set memory limits for all of the services (#460)
2026-01-02  ID  Alice  services.ad.environment[OTEL_EXPORTER_OTLP_ENDPOINT=]  OTEL_EXPORTER_OTLP_ENDPOINT=http://collector.example.org:4318  set memory limits for all of the services (#460)
";
    assert_eq!(show(None, None), expected);
}

#[test]
fn the_lines_of_a_change_are_shown() {
    let repository = Repository::new("lines");
    let text = "a:\n  run: |\n    one\n    two\n    three\n    four\n  b: 1\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    repository.commit(
        "Bob",
        "change",
        &[("a.yml", &text.replace("two", "2").replace("  b", "  c"))],
    );
    let mut asked = request(&repository, "a.yml", "a");
    asked.has_lines = true;
    let layout = layout(Some(80), true);
    let report = history(&asked).unwrap();
    let text = repository.hide_ids(&to_text(&report, &layout));
    let expected = "\
2026-01-03  ID  Bob    change
  changed  a.run  one ... (4 lines) -> one ... (4 lines)
    a.yml:2
     ... 1 line the same
         one
    -    two
    +    2
         three
     ... 1 line the same
  added    a.c    1
    a.yml:7
    +  c: 1
  removed  a.b    1
    a.yml:7
    -  b: 1
2026-01-02  ID  Alice  first
  added    a  a map with 2 values
    a.yml:1
    +a:
    +  run: |
    +    one
    +    two
    +    three
    +    four
    +  b: 1
";
    assert_eq!(text, expected);
    let coloured = to_text(
        &report,
        &Layout {
            has_colour: true,
            ..layout
        },
    );
    assert!(coloured.contains("\x1b[31m-    two\x1b[0m") && coloured.contains("\x1b[32m+    2\x1b[0m"));
}

#[test]
fn nothing_from_a_file_reaches_the_terminal_as_it_is() {
    let repository = Repository::new("escape");
    repository.commit("Al\x1b[31mice", "red \x1b[31m", &[("a.yml", "a: \"x\"\n")]);
    repository.commit("Bob", "x", &[("a.yml", "a: \"\u{202e}x\"\nb: \"\\e[2J\"\n")]);
    // the same characters on the old side
    repository.commit("Carol", "y", &[("a.yml", "a: \"y\"\nb: \"z\"\n")]);
    for path in [Some("a"), None, Some("")] {
        let asked = Request {
            has_lines: true,
            ..request_for(&repository, "a.yml", path)
        };
        let report = history(&asked).unwrap();
        let layout = layout(Some(80), true);
        for text in [to_text(&report, &layout), to_json(&report)] {
            assert!(!text.contains(['\x1b', '\u{202e}']), "{text}");
        }
    }
}

#[test]
fn the_json_has_everything() {
    let repository = split_repository("json");
    repository.delete("compose.yml");
    repository.commit(
        "Car\"ol",
        "split \\ it",
        &[("web.yml", &WEB.replace("nginx:1.28", "\"nginx:1.28\""))],
    );
    let mut asked = request(&repository, "web.yml", "image");
    asked.has_lines = true;
    let json = read_json(&to_json(&history(&asked).unwrap()));
    assert_eq!(json.get("file"), &Json::Text("web.yml".into()));
    assert_eq!(json.get("path"), &Json::Text("image".into()));
    let changes = json.get("changes").list();
    assert_eq!(changes.len(), 3);
    assert_eq!(changes[0].get("author").text(), "Car\"ol");
    assert_eq!(changes[0].get("subject").text(), "split \\ it");
    assert_eq!(changes[0].get("change").text(), "moved");
    let from = changes[0].get("from");
    let found = ["file", "path", "rule"].map(|key| from.get(key).text());
    assert_eq!(found, ["compose.yml", "services.web", "half-of-the-values"]);
    assert_eq!(
        (from.get("same"), from.get("of")),
        (&Json::Number("3".into()), &Json::Number("3".into()))
    );
    let new = changes[1].get("new");
    assert_eq!((new.get("value").text(), new.get("type").text()), ("nginx:1.28", "str"));
    assert_eq!(new.get("line"), &Json::Number("3".into()));
    assert_eq!(new.get("lines").list()[0].text(), "    image: nginx:1.28");
    assert_eq!(changes[1].get("old").get("value").text(), "nginx:1.27");
    assert_eq!(changes[1].get("commit").text().len(), 40);
    for key in ["skipped", "ends_at", "notes"] {
        assert!(json.get(key).list().is_empty(), "{key}");
    }
}

#[test]
fn mistakes_are_explained() {
    let repository = Repository::new("mistakes");
    let problem = |file: &str, path: &str| history(&request(&repository, file, path)).unwrap_err();
    repository.write("a.yml", COMPOSE);
    assert_eq!(problem("a.yml", "a").code, "no-commits");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    let wrong = problem("a.yml", "web.image");
    assert_eq!(wrong.message, "there is no key web at the top");
    assert_eq!(wrong.hint, "did you mean services.web.image");
    let wrong = problem("a.yml", "services.web.x");
    assert_eq!(wrong.message, "there is no key x in services.web");
    assert_eq!(
        wrong.hint,
        "there is services.web.image, services.web.restart, services.web.ports"
    );
    assert_eq!(
        problem("a.yml", "services.web.ports[3]").message,
        "there is no entry [3] in services.web.ports"
    );
    assert_eq!(problem("a.yml", "a..b").code, "wrong-path");
    assert_eq!(problem("b.yml", "a").code, "no-such-file");
    repository.write("b.yml", "a: 1\n");
    assert_eq!(problem("b.yml", "a").code, "not-in-git");
    repository.write("folder/c.yml", "a: 1\n");
    assert_eq!(problem("folder", "a").code, "is-folder");
    assert_eq!(problem("a.yml:3", "a").code, "two-places");
    let outside = Request {
        file: repository.outside("no-repository/a.yml", "a: 1\n"),
        path: Some("a".into()),
        ..Request::default()
    };
    assert_eq!(history(&outside).unwrap_err().code, "no-repository");
}

/// In an outage somebody asks what changed lately, and the value that went is the reason.
#[test]
fn the_list_says_how_many_values_were_removed() {
    let repository = Repository::new("removed lately");
    repository.commit(
        "Alice",
        "start",
        &[("a.yml", "web:\n  image: x\n  memory: 512\n  cpu: 1\n")],
    );
    repository.commit("Eve", "clean up", &[("a.yml", "web:\n  image: y\n  cpu: 1\n")]);
    let run = |arguments: &[&str]| {
        let (code, output, messages) = repository.log("", arguments);
        assert_eq!(code, Some(0));
        (output, messages)
    };
    let note = "1 value was removed in this time, confq log a.yml --since 2026-01-02 '' shows it";
    let (list, said) = run(&["a.yml", "--since", "2026-01-02"]);
    assert!(
        list.contains("web.image") && !list.contains("web.memory") && said.contains(note),
        "{list}{said}"
    );
    let (list, _) = run(&["a.yml", "--since", "2026-01-02", ""]);
    assert!(list.contains("removed") && list.contains("web.memory"), "{list}");
    let (json, _) = run(&["a.yml", "--since", "2026-01-02", "--format", "json"]);
    assert!(json.contains("1 value was removed"), "{json}");
    assert!(!run(&["a.yml"]).1.contains("removed in this time"));
}

/// The width comes from the terminal and not from a variable, which a shell keeps for itself.
#[cfg(target_os = "linux")]
#[test]
fn the_program_asks_the_terminal_for_its_width() {
    use std::io::Read;
    let repository = Repository::new("terminal");
    let subject = "a reason that needs more than the eighty columns of a terminal, but not more than two hundred";
    repository.commit("Alice", subject, &[("a.yml", "a: 1\n")]);
    let run = |columns: u16| {
        let terminal = rustix::pty::openpt(rustix::pty::OpenptFlags::RDWR | rustix::pty::OpenptFlags::NOCTTY).unwrap();
        rustix::pty::grantpt(&terminal).unwrap();
        rustix::pty::unlockpt(&terminal).unwrap();
        let name = rustix::pty::ptsname(&terminal, Vec::new()).unwrap();
        let size = rustix::termios::Winsize {
            ws_row: 24,
            ws_col: columns,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        rustix::termios::tcsetwinsize(&terminal, size).unwrap();
        // the other end
        let inner = std::fs::OpenOptions::new()
            .write(true)
            .open(name.to_str().unwrap())
            .unwrap();
        let mut command = log_program();
        command
            .args(["a.yml", "a"])
            .env("NO_COLOR", "1")
            .current_dir(repository.path(""));
        let mut child = command.env("COLUMNS", "40").stdout(inner).spawn().unwrap();
        // the program and the command held the other end, so there is an end now
        drop(command);
        let mut text = Vec::new();
        let _ = std::fs::File::from(terminal).read_to_end(&mut text);
        assert!(child.wait().unwrap().success());
        String::from_utf8(text).unwrap().lines().count()
    };
    assert_eq!((run(200), run(80)), (1, 3));
}

#[test]
fn the_program_has_exit_codes_and_colours_only_for_people() {
    let repository = Repository::new("program");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: [1, 2]\n")]);
    repository.commit("Bob", "second", &[("a.yml", "a: 2\nb: [3, 4]\n")]);
    let run = |arguments: &[&str]| repository.log("", arguments);
    let (code, text, notes) = run(&["a.yml", "a"]);
    assert_eq!((code, notes.as_str()), (Some(0), ""));
    assert_eq!(text.lines().count(), 2);
    assert!(!text.contains('\x1b'));
    let (_, text, notes) = run(&["a.yml", "b[0]"]);
    assert_eq!(text.lines().count(), 2);
    assert!(notes.starts_with("note: entries without name or id"), "{notes}");
    assert_eq!(run(&["a.yml", "a", "-n1"]).1.lines().count(), 1);
    assert_eq!(
        run(&["a.yml", "a", "-n", "1", "--format=json"]).1.lines().next(),
        Some("{")
    );
    let (code, text, notes) = run(&["a.yml", "nothing"]);
    assert_eq!((code, text.as_str()), (Some(2), ""));
    assert!(
        notes.starts_with("error: a.yml: there is nothing at nothing: the keys are a, b, and no older version has it"),
        "{notes}"
    );
    // what only the history knows is said too
    repository.commit(
        "Bob",
        "shared",
        &[("m.yml", "c: &c {image: x}\nweb: {<<: *c}\nenv: [A=1]\n")],
    );
    repository.commit(
        "Bob",
        "twice",
        &[("m.yml", "web: {image: x}\nenv: [A=1]\na: 3\na: 6\n")],
    );
    for (path, expected) in [
        (
            "web.\"<<\".image",
            "error: a value that comes through << has a path without it\n\n  tip: did you mean confq log m.yml web.image\n",
        ),
        ("env.A", "\n\n  tip: did you mean confq log m.yml 'env[A=]'\n"),
    ] {
        let (code, _, notes) = run(&["m.yml", path]);
        assert!(code == Some(2) && notes.contains(expected), "{notes}");
    }
    let (_, text, _) = run(&["m.yml:3"]);
    assert!(
        text.starts_with("m.yml a (key number 1)\n") && text.contains("added  3"),
        "{text}"
    );
    assert!(run(&["m.yml:4"]).1.contains("added  6"));
    // another document has the path
    let document = |name: &str, spec: &str| format!("kind: D\nmetadata: {{name: {name}}}\nspec: {{{spec}}}\n");
    let documents = [
        document("web", "a: 1"),
        document("api", "b: 1"),
        document("old", "b: 1, c: 1"),
    ];
    repository.commit("Bob", "documents", &[("k.yml", &documents.join("---\n"))]);
    for (path, tip) in [
        (
            "spec.c",
            "\n\n  tip: did you mean confq log k.yml spec.c --document D/old\n",
        ),
        ("spec.b", "\n\n  tip: these documents have it: D/api, D/old\n"),
    ] {
        let (code, _, notes) = run(&["k.yml", path, "--document", "D/web"]);
        assert!(code == Some(2) && notes.contains(tip), "{notes}");
    }
    // everything in a pipe is whole and on one line
    let long = "x".repeat(300);
    repository.commit("Carol", &long, &[("a.yml", &format!("a: {long}\n"))]);
    let (_, text, _) = run(&["a.yml", "a", "-n1"]);
    assert!(text.lines().count() == 1 && text.matches(&long).count() == 2, "{text}");
    for arguments in [
        &[][..],
        &["a.yml", "a", "b"],
        &["a.yml", "-x"],
        &["a.yml", "-n", "x"],
        &["a.yml", "--format", "xml"],
        &["a.yml", "a", "-n", "0"],
        &["a.yml", "-n0"],
    ] {
        assert_eq!(run(arguments).0, Some(2), "{arguments:?}");
    }
    assert!(run(&["a.yml", "a", "-n0"]).2.contains("at least 1"));
    let (code, text, _) = run(&["--help"]);
    assert!(code == Some(0) && text.contains("confq log FILE [PATH]"));
    let (code, text, notes) = run(&["a.yml", "a", "--since", "2027-01-01"]);
    assert_eq!((code, text.as_str()), (Some(0), ""));
    assert!(notes.contains("nothing was changed"), "{notes}");
    assert!(!notes.contains("is read as"), "{notes}");
}

/// Git takes nearly every text as a time, and a typo must not look like an answer.
#[test]
fn an_unclear_time_is_named() {
    let repository = Repository::new("unclear-time");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n")]);
    repository.git(&["tag", "v0.1"]);
    repository.git(&["branch", "other"]);
    let first = repository.git(&["log", "-1", "--format=%cI"]);
    let first = first.trim();
    repository.commit("Bob", "second", &[("a.yml", "a: 2\n")]);
    let run = |since: &str| repository.log("", &["a.yml", "a", "--since", since]);
    let (code, list, notes) = run("1.2.2026");
    assert_eq!((code, list), (Some(0), run("2026-02-01").1));
    assert!(
        notes.ends_with("note: --since \"1.2.2026\" is read as 2026-02-01 00:00\n"),
        "{notes}"
    );
    let (code, _, notes) = run("3 monhts ago");
    assert!(
        code == Some(0) && notes.contains("note: --since \"3 monhts ago\" is read as 20"),
        "{notes}"
    );
    let (_, _, notes) = run("v0.1");
    let command = format!("confq log a.yml a --since {first}");
    assert!(
        notes.contains(&format!(", {command} starts at this commit\n")),
        "{notes}"
    );
    let (_, list, notes) = run(first);
    assert_eq!((list.lines().count(), notes.as_str()), (2, ""), "{list}");
    // without a digit nothing looks like a time
    let (code, _, notes) = run("other");
    assert_eq!(code, Some(2));
    assert!(
        notes.contains(&format!("2 weeks ago\", and {first} for this commit")),
        "{notes}"
    );
}

/// The first line of the table names the value if it is not the one that was typed.
#[test]
fn the_table_says_which_value_it_is_about() {
    let repository = Repository::new("which-value");
    let text = "steps:\n  - name: build\n    run: make\n  - name: test\n    run: make test\n\"a.b\": 1\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    let first_line = |file: &str, path: Option<&str>| {
        let report = history(&request_for(&repository, file, path)).unwrap();
        let text = repository.hide_ids(&table(&report));
        text.lines().next().unwrap().to_string()
    };
    for (file, path, expected) in [
        ("a.yml:3", None, "a.yml steps[name=build].run"),
        ("a.yml:1", None, "a.yml steps"),
        ("a.yml", Some("steps[1].run"), "a.yml steps[name=test].run"),
        ("a.yml", Some("steps.1"), "a.yml steps[name=test]"),
    ] {
        assert_eq!(first_line(file, path), expected, "{file} {path:?}");
    }
    for path in [
        Some("steps[name=build].run"),
        Some("\"a.b\""),
        Some("/a.b"),
        Some(""),
        None,
    ] {
        let line = first_line("a.yml", path);
        assert!(line.starts_with("2026-01-02  ID  Alice"), "{path:?}: {line}");
    }
    // the number of an older version
    let other = text.replace("steps:\n", "steps:\n  - name: start\n");
    repository.commit("Bob", "one in front", &[("a.yml", &other)]);
    repository.commit(
        "Carol",
        "only two",
        &[("a.yml", "steps:\n  - name: start\n  - name: test\n    run: make test\n")],
    );
    assert_eq!(first_line("a.yml", Some("steps[2].run")), "a.yml steps[name=test].run");
    // the document that was found
    let documents = "kind: Job\nmetadata: {name: x}\na: 1\n---\nb: 1\n";
    repository.commit("Dave", "documents", &[("d.yml", documents)]);
    assert_eq!(first_line("d.yml", Some("a")), "d.yml Job/x: a");
    // the JSON says it anyway, and the other lines stay the same
    let report = ask(&repository, "a.yml", "steps[1].run");
    let without = ask(&repository, "a.yml", "steps[name=test].run");
    let (long, short) = (table(&report), table(&without));
    assert_eq!(long.split_once('\n').unwrap().1, short);
    assert_eq!(to_json(&report), to_json(&without));
}

/// Two names or values that look the same and are not.
#[test]
fn characters_that_nobody_can_see_are_shown() {
    let repository = Repository::new("unseen");
    let text = "a: \"x\u{200b}y\"\nb: \"to\u{ad}day\"\nc: \"👩\u{200d}🔧\"\nd: \"\u{e0041}\"\n";
    repository.commit("A\u{200b}nn", "see\u{200b}this \u{ad} end", &[("a.yml", text)]);
    let report = list(&repository, "a.yml");
    let layout = layout(None, false);
    let shown = to_text(&report, &layout);
    for expected in [
        "A\\u200bnn",
        "\"x\\u200by\"",
        "\"to\\u00adday\"",
        "see\\u200bthis \\u00ad end",
        "👩\u{200d}🔧",
        "\\U000e0041",
    ] {
        assert!(shown.contains(expected), "{expected}: {shown}");
    }
    // JSON has only 16 bits behind \u
    let json = to_json(&report);
    assert!(
        json.contains("\\udb40\\udc41") && !json.contains(['\u{200b}', '\u{ad}']),
        "{json}"
    );
}

#[test]
fn a_file_in_another_folder_is_suggested() {
    let repository = Repository::new("wrong-folder");
    let files = [
        "docker/compose.yml",
        "web/app/compose.yaml",
        "web/values.yml",
        "a/b/c/compose.yml",
        "z/compose.yml",
    ];
    let files: Vec<_> = files.iter().map(|name| (*name, "a: 1\n")).collect();
    repository.commit("Alice", "first", &files);
    let hint = |file: &str| history(&request(&repository, file, "a")).unwrap_err().hint;
    let path = |file: &str| repository.path(file).replace(std::path::MAIN_SEPARATOR, "/");
    let expected = format!(
        "did you mean {} or {} or {}",
        path("docker/compose.yml"),
        path("z/compose.yml"),
        path("web/app/compose.yaml")
    );
    assert_eq!(hint("compose.yml"), expected);
    assert_eq!(
        hint("web/values.yaml"),
        format!("did you mean {}", path("web/values.yml"))
    );
    assert_eq!(
        hint("nowhere/Values.yml"),
        format!("did you mean {}", path("web/values.yml"))
    );
    assert_eq!(hint("other.yml"), "check the name");
    // from inside of a folder it is what somebody can type there
    let run = |folder: &str, file: &str| repository.log(folder, &[file, "a"]).2;
    assert!(run("", "compose.yml").contains("tip: did you mean docker/compose.yml or z/compose.yml or "));
    assert!(run("", "values.yml").contains("tip: did you mean confq log web/values.yml a\n"));
    assert!(run("web/app", "values.yml").contains("tip: did you mean confq log ../values.yml a\n"));
    assert!(run("docker", "web/values.yml").contains("tip: did you mean confq log ../web/values.yml a\n"));
}

#[test]
fn recent_changes_have_a_time_of_day() {
    let repository = Repository::new("time-of-day");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.commit("Bob", "written earlier", &[("a.yml", "a: 2\nb: 1\n")]);
    // like a rebase: a new time of the commit, the old one of the author
    repository.git(&[
        "-c",
        "user.name=x",
        "-c",
        "user.email=x",
        "commit",
        "--amend",
        "-q",
        "--no-edit",
    ]);
    let made = repository.git(&["show", "-s", "--date=format-local:%Y-%m-%d %H:%M", "--format=%cd"]);
    let now = repository
        .git(&["show", "-s", "--format=%ct"])
        .trim()
        .parse::<i64>()
        .unwrap();
    let report = ask(&repository, "a.yml", "a");
    let text = |now: Option<i64>| {
        let layout = Layout {
            now,
            ..layout(Some(80), false)
        };
        repository.hide_ids(&to_text(&report, &layout))
    };
    let (made, day) = (made.trim(), made.split_once(' ').unwrap().0);
    let recent = format!(
        "{made}  ID  Bob    changed  1 -> 2  written earlier\n2026-01-02        ID  Alice  added    1       first\n"
    );
    assert_eq!(text(Some(now + 60)), recent);
    let later =
        format!("{day}  ID  Bob    changed  1 -> 2  written earlier\n2026-01-02  ID  Alice  added    1       first\n");
    for now in [Some(now + 8 * 86_400), None] {
        assert_eq!(text(now), later);
    }
    let json = read_json(&to_json(&report));
    let change = &json.get("changes").list()[0];
    assert!(
        change.get("date").text().starts_with("2026-01-03T10:00:00"),
        "{change:?}"
    );
    let committed = repository.git(&["show", "-s", "--format=%cI"]);
    assert_eq!(change.get("committed").text(), committed.trim());
}

#[test]
fn the_list_says_that_values_were_removed() {
    let repository = Repository::new("removed-note");
    let text = "web:\n  memory: 64Mi\n  env:\n    MODE: live\n    LEVEL: info\nold: 1\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    repository.commit("Bob", "no old", &[("a.yml", &text.replace("old: 1\n", ""))]);
    repository.commit(
        "Cora",
        "less",
        &[(
            "a.yml",
            "web:\n  memory: 32Mi\n  env:\n    MODE: live\n    LEVEL: info\n",
        )],
    );
    repository.commit("Dora", "tidy up", &[("a.yml", "web:\n  memory: 32Mi\n")]);
    let removed = |since: Option<&str>, path: Option<&str>| {
        let asked = Request {
            since: since.map(str::to_string),
            ..request_for(&repository, "a.yml", path)
        };
        history(&asked).unwrap().removed
    };
    assert_eq!(removed(Some("2026-01-04"), None), 2);
    assert_eq!(removed(Some("2026-01-03"), None), 3);
    assert_eq!(removed(Some("2026-01-06"), None), 0);
    assert_eq!((removed(None, None), removed(Some("2026-01-04"), Some("web"))), (0, 0));
    // a path of Windows would be in quotes in the shown command
    let (_, _, note) = repository.log("", &["a.yml", "--since", "2026-01-04"]);
    let expected = "note: 2 values were removed in this time, confq log a.yml --since 2026-01-04 '' shows them\n";
    assert_eq!(note, expected);
    let (_, list, _) = repository.log("", &["a.yml", "--since", "2026-01-04", ""]);
    assert!(list.contains("web.env  a map with 2 values"), "{list}");
}

#[test]
fn a_shown_path_can_be_typed() {
    let repository = Repository::new("typed-again");
    let text = |one: &str| format!("\"my web\":\n  image: {one}\n  port: 80\n  image: nginx:2\n");
    repository.commit("Alice", "first", &[("a.yml", &text("nginx:1"))]);
    repository.commit("Bob", "second", &[("a.yml", &text("nginx:3"))]);
    let shown = list(&repository, "a.yml").changes;
    let path = r#""my web".image (key number 1)"#;
    assert_eq!(shown[0].place.path, path);
    let expected = [
        format!("Bob changed {path}: nginx:1 -> nginx:3"),
        format!("Alice added {path}: nginx:1"),
    ];
    assert_eq!(lines(&ask(&repository, "a.yml", path)), expected);
    let output = log_program().arg(repository.path("a.yml")).arg(path).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let wrong = history(&request(&repository, "a.yml", "\"my web\".port (key number 1)")).unwrap_err();
    assert_eq!(wrong.code, "no-such-key");
    assert!(wrong.message.contains("no other key with the number 1"), "{wrong}");
}

#[test]
fn a_typing_mistake_gets_the_similar_key_as_a_tip() {
    let repository = Repository::new("mistyped");
    let names = [
        "init",
        "api",
        "worker",
        "beat",
        "web",
        "cache",
        "proxy",
        "queue",
        "db_postgres",
    ];
    let services = names.map(|name| format!("  {name}:\n    image: {name}:1\n"));
    let text = format!(
        "services:\n{}steps:\n  - name: build\n    run: make\n",
        services.concat()
    );
    repository.commit("Alice", "first", &[("a.yml", &text)]);
    let hint = |path: &str| history(&request(&repository, "a.yml", path)).unwrap_err().hint;
    for (typed, meant) in [
        ("services.db_postgress.image", "services.db_postgres.image"),
        ("services.db_postgress", "services.db_postgres"),
        ("services.worker.imgae", "services.worker.image"),
        ("services.workr.ports", "services.worker"),
        ("steps[name=biuld].run", "steps[name=build].run"),
    ] {
        assert_eq!(hint(typed), format!("did you mean {meant}"), "{typed}");
    }
    assert!(
        hint("services.something").starts_with("there is services.init"),
        "{}",
        hint("services.something")
    );
    // the file is gone today, so the hint has to come from the history
    repository.delete("a.yml");
    repository.commit("Bob", "away", &[]);
    assert_eq!(
        hint("services.db_postgress.image"),
        "did you mean services.db_postgres.image"
    );
}

#[test]
fn the_list_has_the_line_and_the_spelling_of_today() {
    let repository = Repository::new("line-of-today");
    repository.commit("Alice", "first", &[("a.yml", "web:\n  image: nginx\n  empty: ~\n")]);
    repository.commit(
        "Bob",
        "above",
        &[("a.yml", "top: 1\nweb:\n  image: \"nginx\"\n  empty: null\n")],
    );
    let mut asked = Request {
        has_lines: true,
        ..request_for(&repository, "a.yml", None)
    };
    let list = history(&asked).unwrap().changes;
    let shown = |change: &Change| {
        let new = change.new.clone().unwrap();
        (change.place.path.clone(), new.raw, new.line, new.lines)
    };
    let found: Vec<_> = list.iter().map(shown).collect();
    let expected = [
        ("top", "1", 1, "top: 1"),
        ("web.image", "\"nginx\"", 3, "  image: nginx"),
        ("web.empty", "null", 4, "  empty: ~"),
    ];
    let expected =
        expected.map(|(path, raw, line, lines)| (path.to_string(), raw.to_string(), line, lines.to_string()));
    assert_eq!(found, expected, "the lines are those that the commit wrote");
    // the question for one value is about each commit
    asked.path = Some("web.image".into());
    let one = history(&asked).unwrap().changes;
    assert_eq!(shown(&one[0]).1, "nginx");
    assert_eq!(one[0].new.as_ref().unwrap().line, 2);
}

#[test]
fn log_names_the_keys_and_no_star() {
    let repository = Repository::new("log-star");
    repository.commit("Ann", "one", &[("a.yml", "s:\n  web: {i: 1}\n  db: {i: 2}\n")]);
    for path in ["s.*", "s.*.i", "s.**"] {
        let (code, _, messages) = repository.log("", &["a.yml", path]);
        assert!(
            code == Some(2) && messages.contains(": the keys are web, db"),
            "{messages}"
        );
        assert!(!messages.contains("[*"), "{messages}");
    }
}

#[test]
fn a_markdown_page_is_no_broken_version() {
    let repository = Repository::new("markdown");
    let page = "---\ntitle: a\n---\n\n# Hello\n\npassword: hunter2: x\n";
    repository.commit("Alice", "first", &[("a.md", page)]);
    let file = repository.path("a.md");
    for arguments in [vec![file.as_str()], vec![&file, "title"]] {
        let output = log_program().args(&arguments).output().unwrap();
        let messages = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(2), "{messages}");
        assert!(messages.contains("confq log cannot read only the YAML at the top of a Markdown file"));
        assert!(!messages.contains("hunter2"), "{messages}");
    }
}

#[test]
fn a_history_without_values_has_the_paths() {
    let repository = Repository::new("no-values");
    repository.commit("A", "one", &[("a.yml", "web: {pw: hunter2, l: [hunter2]}\n")]);
    repository.commit(
        "A",
        "two",
        &[("a.yml", "web: {pw: hunter3, l: [hunter2, hunter4]}\nx: |\n  hunter5\n")],
    );
    repository.commit(
        "A",
        "three",
        &[("a.yml", "web: {pw: hunter3, l: [hunter4]} # hunter6\n")],
    );
    for path in [None, Some(""), Some("web"), Some("web.pw"), Some("x")] {
        let asked = Request {
            hides_values: true,
            has_comments: true,
            ..request_for(&repository, "a.yml", path)
        };
        let Ok(report) = history(&asked) else { continue };
        for text in [table(&report), to_text(&report, &layout(None, false)), to_json(&report)] {
            assert!(!text.contains("hunter"), "{path:?}\n{text}");
            assert!(
                text.contains("web") || path == Some("web.pw") || path == Some("x"),
                "{path:?}\n{text}"
            );
        }
    }
    let program = std::process::Command::new(env!("CARGO_BIN_EXE_confq"))
        .args(["log", "a.yml", "x", "--patch", "--no-values"])
        .output()
        .unwrap();
    assert_eq!(program.status.code(), Some(2));
}
