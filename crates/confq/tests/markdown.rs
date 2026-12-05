//! The YAML at the top of Markdown files.

#[path = "../../confq-core/tests/held/random.rs"]
mod random;
#[cfg(test)]
mod workplace;

use workplace::Workplace;

const TOP: &str = "---\ntitle: Our first post # shown\ndate: 2026-12-01\ndraft: true\ntags: [news, \"team\"]\n";
/// No YAML, and a template action in it.
const PAGE: &str = "---\n\n# Hello\n\nSee {{< figure >}} and: password: hunter2\n- `x`: *y*\n\tend: [\n";

fn post() -> String {
    format!("{TOP}{PAGE}")
}

#[test]
fn get_paths_and_why_read_the_yaml_at_the_top() {
    let post = post();
    for (name, text) in [
        ("post.md", post.clone()),
        ("post.markdown", post.clone()),
        ("POST.MDX", post.clone()),
        ("breaks.md", post.replace('\n', "\r\n")),
        ("mark.md", format!("\u{FEFF}{post}")),
        ("dots.md", post.replace("\n---\n", "\n...\n")),
        ("blanks.md", post.replace("---\n", "--- \n")),
    ] {
        let place = Workplace::new(&[(name, &text)]);
        for (arguments, output) in [
            (vec!["get", name, "title"], "Our first post\n"),
            (vec!["get", name, "tags[1]"], "team\n"),
            (vec!["get", name, "tags[*]"], "news\nteam\n"),
            (vec!["get", name, "title", "--where", "draft=true"], "Our first post\n"),
            (vec!["get", name, "title", "--document", "1"], "Our first post\n"),
            (vec!["get", &format!("{name}:3")], "2026-12-01\n"),
            (vec!["get", "--path", &format!("{name}:4")], "draft\n"),
            (vec!["paths", name, "tags"], "tags[0]\tnews\ntags[1]\tteam\n"),
            (vec!["paths", name, "tags[*]"], "tags[0]\tnews\ntags[1]\tteam\n"),
            (
                vec!["paths", name],
                "title\tOur first post\ndate\t2026-12-01\ndraft\ttrue\ntags[0]\tnews\ntags[1]\tteam\n",
            ),
            (
                vec!["why", name, "draft"],
                "draft: true\n  line 4, column 8\n  every program: true\n",
            ),
        ] {
            place.run(&arguments).expect(0, output, &[]);
        }
    }
    let place = Workplace::new(&[("post.yml", &post)]);
    place
        .run(&["get", "post.yml", "title"])
        .says(2, &["error: post.yml:10"]);
    let input = place.run_with(&post, &["get", "-", "title"]);
    input.says(2, &["error: standard input:10"]);
}

/// Every call that worked with 1.0 has to give the same answer.
#[test]
fn a_file_that_is_yaml_as_a_whole_is_read_as_a_whole_first() {
    let list = "---\ntitle: a\nlist: [1]\n---\n- one\n- two\n";
    let twice = "---\ntitle: a\n---\ntitle: b\n";
    let lines = "---\ntitle: a\n---\n- |\n  one\n  two\n";
    let action = "---\ntitle: a\n---\n{{< figure >}}\n";
    let place = Workplace::new(&[
        ("list.md", list),
        ("twice.md", twice),
        ("lines.md", lines),
        ("action.md", action),
        ("words.md", "Some words\n"),
    ]);
    for (arguments, output) in [
        (
            vec!["paths", "list.md"],
            "title\ta\t1\nlist[0]\t1\t1\n[0]\tone\t2\n[1]\ttwo\t2\n",
        ),
        (vec!["paths", "words.md"], "\tSome words\n"),
        (vec!["get", "list.md", "[1]"], "two\n"),
        (vec!["get", "list.md:5"], "one\n"),
        (vec!["get", "twice.md", "title", "--document", "2"], "b\n"),
        (vec!["get", "twice.md", "[*]"], "a\nb\n"),
        // these end with an error if the page is read too
        (vec!["get", "twice.md", "title"], "a\n"),
        (vec!["get", "lines.md", "[*]"], "a\n"),
        (vec!["get", "action.md", "[*]"], "a\n"),
        (vec!["paths", "action.md", "[*]"], "title\ta\t1\n"),
    ] {
        let ran = place.run(&arguments);
        assert_eq!(
            (ran.code, ran.output.as_str()),
            (0, output),
            "{arguments:?}\n{}",
            ran.messages
        );
    }
}

#[test]
fn messages_say_what_is_missing_at_the_top() {
    let place = Workplace::new(&[
        ("post.md", &post()),
        ("README.md", "# Title\n\nA text: with a colon: twice\n"),
        ("open.md", "---\ntitle: a\n\nHello: a: page\n"),
        ("words.md", "# Title\n\nWords\n"),
        ("wrong.md", "---\ntitle: a: b\n---\n# Title\n\nsecret: hunter2: x\n"),
        // these can be read as a whole
        ("keys.md", "title: a\n"),
        ("begun.md", "---\ntitle: a\n"),
        ("blank.md", "\n---\ntitle: a\n---\n"),
    ]);
    for (arguments, messages) in [
        (
            vec!["get", "README.md", "title"],
            vec![
                "error: README.md: this Markdown file has no YAML at the top\n",
                "tip: it has to start with a line ---, and a second one ends the YAML",
            ],
        ),
        (
            vec!["paths", "README.md", "[*]"],
            vec!["error: README.md: this Markdown file has no YAML at the top\n"],
        ),
        (
            vec!["get", "open.md", "title"],
            vec!["error: open.md: the YAML at the top has no end, a second line with --- is missing\n"],
        ),
        (
            vec!["get", "pots.md", "title"],
            vec![
                "error: there is no file pots.md\n",
                "did you mean confq get post.md title",
            ],
        ),
        (
            vec!["get", "words.md", "title"],
            vec!["error: words.md: this Markdown file has no YAML at the top\n"],
        ),
        (
            vec!["get", "keys.md", "titel"],
            vec!["did you mean confq get keys.md title"],
        ),
        (
            vec!["get", "begun.md", "titel"],
            vec!["did you mean confq get begun.md title"],
        ),
        (
            vec!["why", "blank.md", "titel"],
            vec!["did you mean confq why blank.md title"],
        ),
        (
            vec!["paths", "keys.md", "title[*]"],
            vec!["title is a single value, so it has no entries"],
        ),
        (
            vec!["get", "post.md:9"],
            vec!["error: post.md: line 9 is below the YAML at the top, which ends on line 5\n"],
        ),
        (
            vec!["get", "post.md", "titel"],
            vec![
                "the keys are title, date, draft, tags",
                "tip: did you mean confq get post.md title",
            ],
        ),
        (
            vec!["get", "post.md", ".title"],
            vec!["tip: did you mean confq get post.md title"],
        ),
        (vec!["get", "wrong.md", "title"], vec!["error: wrong.md:2:"]),
        (vec!["why", "wrong.md", "title"], vec!["error: wrong.md:2:"]),
    ] {
        let ran = place.run(&arguments);
        ran.expect(2, "", &messages);
        assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
        assert_eq!(ran.messages.matches("error:").count(), 1, "{}", ran.messages);
    }
}

#[test]
fn the_tab_key_offers_the_keys_at_the_top() {
    let place = Workplace::new(&[("post.md", &post()), ("page.md", "---\ntitle: a\n---\ntext: b\n")]);
    for (name, word, expected) in [
        ("post.md", "t", "tags\ttitle"),
        ("post.md", "tags[", "tags.0\ttags.1"),
        ("page.md", "t", "title"),
    ] {
        let output = place.run(&["__complete", "get", name, word]).output;
        let words = output.lines().filter_map(|line| line.split('\t').next());
        let words: Vec<_> = words.filter(|word| *word != ":0").collect();
        assert_eq!(words.join("\t"), expected);
    }
}

#[test]
fn a_change_keeps_every_byte_below() {
    let change = |old: &str, new: &str| {
        assert!(TOP.contains(old));
        TOP.replacen(old, new, 1)
    };
    let steps: [(&[&str], String); 13] = [
        (&["set", "a.md", "draft", "false"], change("true", "false")),
        (&["set", "a.md:2", "x y"], change("Our first post", "x y")),
        (&["set", "a.md", "tags[+]", "x"], change("\"team\"]", "\"team\", x]")),
        (
            &["set", "a.md", "tags[*]", "x"],
            change("[news, \"team\"]", "[x, \"x\"]"),
        ),
        (
            &["set", "a.md", "draft", "no", "by.name", "Ada", "--create"],
            change("true", "no") + "by:\n  name: Ada\n",
        ),
        (
            &["delete", "a.md", "title", "date"],
            change("title: Our first post # shown\ndate: 2026-12-01\n", ""),
        ),
        (&["delete", "a.md", "[*]"], "---\n{}\n".into()),
        (
            &["patch", "a.md", "patch.json"],
            change("draft: true\n", "") + "n1: 1\n",
        ),
        (&["set", "a.md", "title", "Our first post"], TOP.into()),
        (&["rename", "a.md", "draft", "hidden"], change("draft", "hidden")),
        (&["move", "a.md", "title", "name"], change("title", "name")),
        (
            &["sort", "a.md", ""],
            change("title: Our first post # shown\n", "") + "title: Our first post # shown\n",
        ),
        (&["delete", "a.md:3"], change("date: 2026-12-01\n", "")),
    ];
    let below = [
        PAGE,
        "---",
        "---\n",
        "---\nno break at the end",
        "...\n\n{% raw %} a: b: c\n",
        "--- \n\n---\ntitle: x: y\n---\n",
    ];
    let patch = r#"[{"op": "remove", "path": "/draft"}, {"op": "add", "path": "/n1", "value": 1}]"#;
    for (arguments, after) in &steps {
        for page in below {
            for (mark, newline) in [("", "\n"), ("\u{FEFF}", "\n"), ("", "\r\n")] {
                let text = |yaml: &str| mark.to_string() + &format!("{yaml}{page}").replace('\n', newline);
                let place = Workplace::new(&[("a.md", &text(TOP)), ("patch.json", patch)]);
                let ran = place.run(arguments);
                ran.expect(0, "", &[]);
                assert_eq!(place.read("a.md"), text(after), "{arguments:?}\n{}", ran.messages);
                assert!(!ran.messages.contains("text of the page"), "{}", ran.messages);
                assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
            }
        }
        let place = Workplace::new(&[("a.md", &post()), ("patch.json", patch)]);
        let trial = place.run(&[arguments, &["-n"][..]].concat());
        trial.says(0, &[]);
        assert!(!(trial.output + &trial.messages).contains("hunter2"));
        assert_eq!(place.read("a.md"), post());
    }
}

/// The page below has lines that look like YAML or like its end.
#[test]
fn a_page_changes_like_its_yaml_alone() {
    const LINES: &[&str] = &[
        "# Title\n",
        "\n",
        "---\n",
        "...\n",
        "name: hunter2\n",
        "- `x`: *y*\n",
        "\tend: [\n",
        "{{< figure >}}\n",
        "Name\n---\n",
        " \n",
    ];
    let mut numbers = random::Numbers(random::start() + 17);
    let mut changed = 0;
    for _ in 0..200 {
        let yaml = random::Maker::new(&mut numbers).block(2);
        let mut page = numbers.pick(&["---\n", "---\n", "...\n", "--- \n"]).to_string();
        for _ in 0..numbers.below(6) {
            page += numbers.pick(LINES);
        }
        // the file as a whole is no YAML
        page += numbers.pick(&["{{< end >}}: [\n", "\ta: b: c"]);
        let newline = if numbers.is_one_in(5) { "\r\n" } else { "\n" };
        let mark = if numbers.is_one_in(5) { "\u{FEFF}" } else { "" };
        let above = mark.to_string() + &format!("---\n{yaml}").replace('\n', newline);
        let page = page.replace('\n', newline);
        let place = Workplace::new(&[("a.yml", &above), ("a.md", &(above.clone() + &page))]);
        let paths = place.run(&["paths", "a.yml"]).output;
        let paths: Vec<&str> = paths.lines().filter_map(|line| line.split('\t').next()).collect();
        let path = paths
            .get(numbers.below(paths.len().max(1)))
            .copied()
            .unwrap_or_default();
        let value = numbers.pick(random::NEW_VALUES);
        let kind = numbers.below(5);
        let around = path.rsplit_once(['.', '[']).map_or("", |(around, _)| around);
        let new = if around.is_empty() {
            "new".into()
        } else {
            format!("{around}.new")
        };
        let change = |name| match kind {
            0 => place.run(&["delete", "--", name, path]),
            1 => place.run(&["sort", name, ""]),
            2 => place.run(&["set", "--create", "--", name, &new, value]),
            _ => place.run(&["set", "--", name, path, value]),
        };
        let (alone, ran) = (change("a.yml"), change("a.md"));
        let what = format!(
            "kind {kind}, {path:?} {value:?} in\n{above}{page}\n{}\n{}",
            alone.messages, ran.messages
        );
        assert_eq!(alone.code, ran.code, "{what}");
        assert_eq!(place.read("a.md"), place.read("a.yml") + &page, "{what}");
        assert!(!ran.messages.contains("hunter2"), "{what}");
        changed += usize::from(place.read("a.yml") != above);
    }
    assert!(changed > 100, "{changed}");
}

/// The page below would be no YAML, and its keys are not the ones that are meant.
#[test]
fn json_has_only_what_is_at_the_top() {
    let place = Workplace::new(&[("a.md", &post()), ("README.md", "# Title\n\na: b: c\n")]);
    let title = r#"[
  {"file": "a.md", "document": null, "path": "title", "line": 2, "type": "str", "value": "Our first post", "comments": [{"line": 2, "text": null}], "data": "Our first post"}
]
"#;
    for arguments in [
        ["get", "a.md", "title"],
        ["get", "*.md", "title"],
        ["paths", "a.md", "title"],
    ] {
        let ran = place.run(&[&arguments[..], &["--format", "json"]].concat());
        ran.expect(0, title, &[]);
    }
    let changed = r#"{
  "written": true,
  "changes": [
    {"file": "a.md", "document": null, "path": "draft", "change": "changed", "old_line": 4, "new_line": 4}
  ],
  "skipped": SKIPPED
}
"#;
    let skipped = "[\n    {\"file\": \"README.md\", \"reason\": \"no-yaml\"}\n  ]";
    let patch = "[{op: replace, path: /draft, value: false}]";
    for (file, skipped) in [("a.md", "[]"), ("*.md", skipped)] {
        let ran = place.run(&["set", file, "draft", "maybe", "--format", "json"]);
        ran.expect(0, &changed.replace("SKIPPED", skipped), &[]);
        assert_eq!(place.read("a.md"), post().replace("draft: true", "draft: maybe"));
        place.write("a.md", &post());
    }
    let ran = place.run_with(patch, &["patch", "a.md", "-", "--format", "json"]);
    let without_lines = changed.replace(", \"old_line\": 4, \"new_line\": 4", "");
    ran.expect(0, &without_lines.replace("SKIPPED", "[]"), &[]);
    assert_eq!(place.read("a.md"), post().replace("draft: true", "draft: false"));
}

#[test]
fn a_second_run_changes_nothing() {
    let place = Workplace::new(&[("a.md", &post()), ("README.md", "# Title\n\na: b: c\n")]);
    for file in ["a.md", "*.md"] {
        let rename = ["rename", file, "draft", "hidden"];
        place.run(&rename).says(0, &[]);
        let renamed = place.read("a.md");
        let note = format!("note: {file}: hidden is there already and draft is not, so nothing changes\n");
        place.run(&rename).expect(0, "", &[&note]);
        assert_eq!(place.read("a.md"), renamed);
        place.write("a.md", &post());
    }
    let ran = place.run(&["delete", "a.md", "--document", "1", "--whole"]);
    ran.expect(
        2,
        "",
        &["error: a.md: this is the only document, so nothing would be left"],
    );
}

#[test]
fn lint_repairs_only_the_yaml_at_the_top() {
    let wrong = format!("---\ntags: [a, b\ntitle: x\n{PAGE}");
    let place = Workplace::new(&[
        ("a.md", &wrong),
        ("README.md", "# Title\n\nlist: [1\n"),
        ("open.md", "---\nlist: [1\n"),
        ("list.md", "---\ntitle: a\n---\n- one\n"),
    ]);
    let ran = place.run(&["lint", "a.md", "--repair"]);
    ran.expect(
        0,
        "",
        &["  + 2 | tags: [..., ...]\n", "changed a.md (1 line changed, 9 stay"],
    );
    assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
    assert_eq!(place.read("a.md"), wrong.replace("[a, b", "[a, b]"));
    let only_top = "only the YAML at the top of a Markdown file can be repaired, nothing was written\n";
    for (name, code, message) in [
        ("README.md", 0, only_top),
        ("open.md", 1, only_top),
        ("list.md", 0, "list.md can be read, so there is nothing to repair\n"),
    ] {
        let before = place.read(name);
        place.run(&["lint", name, "--repair"]).says(code, &[message]);
        assert_eq!(place.read(name), before);
    }
}

/// No tip offers to repair the page.
#[test]
fn a_command_that_needs_the_whole_file_says_so() {
    let place = Workplace::new(&[("a.md", &post())]);
    for command in ["split", "check"] {
        let ran = place.run(&[command, "a.md"]);
        let message = format!(
            "error: a.md: confq {command} cannot read only the YAML at the top of a Markdown file\n\n  tip: confq paths a.md"
        );
        ran.expect(2, "", &[&message]);
        assert!(!ran.messages.contains("repair"), "{}", ran.messages);
        assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
    }
}

#[test]
fn validate_compares_no_markdown_files() {
    let page = "---\napiVersion: v1\nkind: Service\nspce: hunter2\n---\n";
    let place = Workplace::new(&[("a.md", &format!("{page}{{{{ x }}}}: y: z\n")), ("whole.md", page)]);
    let message = "confq validate cannot read only the YAML at the top of a Markdown file\n\n  tip: confq paths ";
    for (word, start) in [
        ("a.md", "error: a.md: "),
        ("whole.md", "error: whole.md: "),
        ("*.md", "error: "),
    ] {
        let ran = place.run(&["validate", word]);
        ran.expect(2, "", &[&format!("{start}{message}")]);
        assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
    }
    let ran = place.run(&["validate", "."]);
    ran.expect(2, "", &["there are no .yml or .yaml files to look at"]);
}

/// A page can have `{{ name }}` in its text, and its words are no YAML with mistakes.
#[test]
fn lint_has_no_notes_about_the_text_of_a_page() {
    let place = Workplace::new(&[
        (
            "page.md",
            "---\nversion: 1.10\n---\n{% if a %}\nMore words\nyes: no\n{% endif %}\n",
        ),
        (
            "top.md",
            "---\n{% if a %}\ntitle: b\n{% endif %}\nversion: 1.10\n---\nyes: no\n",
        ),
    ]);
    let ran = place.run(&["lint", "page.md"]);
    ran.expect(0, "", &["note: page.md: template, not everything is checked (line 4 "]);
    assert_eq!(ran.messages.matches("note: ").count(), 1, "{}", ran.messages);
    let ran = place.run(&["lint", "t*.md"]);
    ran.expect(
        0,
        "",
        &["note: top.md: template, not everything", "note: top.md: line 5: "],
    );
    assert!(!ran.messages.contains("line 7"), "{}", ran.messages);
}

#[test]
fn a_pattern_leaves_out_installed_packages() {
    let top = "---\ntitle: a\n---\n";
    let place = Workplace::new(&[("a.md", top), ("node_modules/b/c.md", top)]);
    let note = "note: node_modules is left out, a pattern with its name finds the files in it\n";
    place.run(&["get", "**/*.md", "title"]).expect(0, "a\n", &[note]);
    place
        .run(&["get", "node_modules/**/*.md", "title"])
        .expect(0, "a\n", &[]);
}

#[test]
fn a_change_is_done_as_before_if_the_whole_file_is_yaml() {
    let below = "note: a.md: this changes the text of the page, not the YAML at the top\n";
    for (text, arguments, after, is_below) in [
        // these worked with 1.0
        (
            "---\na: 1\n---\nb: 1\n",
            vec!["set", "a.md", "b", "2"],
            "---\na: 1\n---\nb: 2\n",
            true,
        ),
        (
            "---\na: 1\n---\n- x\n",
            vec!["delete", "a.md:4"],
            "---\na: 1\n---\n[]\n",
            true,
        ),
        (
            "---\na: 1\n---\nb: 1\n",
            vec!["set", "a.md", "a", "2"],
            "---\na: 2\n---\nb: 1\n",
            false,
        ),
        ("# Title\n", vec!["set", "a.md", "a", "1"], "# Title\na: 1\n", true),
        ("a: 1\n", vec!["set", "a.md", "a", "1"], "a: 1\n", false),
        (
            "---\n---\n\n# Title\n",
            vec!["set", "a.md", "a", "1"],
            "---\n---\n\n# Title\na: 1\n",
            true,
        ),
        ("---\na: 1\n", vec!["set", "a.md", "a", "2"], "---\na: 2\n", false),
        // and these did not
        (
            "---\na: 1\n---\na: 1\n",
            vec!["set", "a.md", "a", "2"],
            "---\na: 2\n---\na: 1\n",
            false,
        ),
        (
            "---\na: 1\n---\nb: 1\n",
            vec!["set", "a.md", "c", "2"],
            "---\na: 1\nc: 2\n---\nb: 1\n",
            false,
        ),
        (
            "---\n---\n\nWords\n",
            vec!["set", "a.md", "a", "1"],
            "---\na: 1\n---\n\nWords\n",
            false,
        ),
        (
            "---\na: 1\n...\n{% raw %}\n",
            vec!["set", "a.md", "b", "2"],
            "---\na: 1\nb: 2\n...\n{% raw %}\n",
            false,
        ),
        (
            "---\na: 1\n---\n{% raw %}\n",
            vec!["set", "a.md", "b", "2"],
            "---\na: 1\nb: 2\n---\n{% raw %}\n",
            false,
        ),
    ] {
        let place = Workplace::new(&[("a.md", text)]);
        let ran = place.run(&arguments);
        ran.expect(0, "", &[]);
        assert_eq!(place.read("a.md"), after, "{text:?} {arguments:?}\n{}", ran.messages);
        assert_eq!(
            ran.messages.contains(below),
            is_below,
            "{text:?} {arguments:?}\n{}",
            ran.messages
        );
    }
    let place = Workplace::new(&[("a.md", "---\na: 1\n---\na: 1\n")]);
    let both = "note: a.md: this changes the YAML at the top and the text of the page\n";
    let ran = place.run(&["set", "a.md", "a", "2", "--all-documents"]);
    ran.expect(0, "", &[both]);
    assert_eq!(place.read("a.md"), "---\na: 2\n---\na: 2\n");
    let place = Workplace::new(&[("a.md", "# Title\n\nWords\n")]);
    place
        .run(&["set", "a.md", "a", "1"])
        .expect(2, "", &["error: a.md: this Markdown file has no YAML at the top"]);
}

#[test]
fn a_failed_test_of_a_patch_is_no_reason_to_try_only_the_top() {
    let text = "---\na: 1\n---\nb: 1\n";
    let test = "[{op: test, path: /b, value: 2}]";
    let place = Workplace::new(&[("a.md", text), ("post.md", &post()), ("wrong.yml", "[{op: nothing}]")]);
    let failed = "error: a.md: operation 1 of the patch: /b has another value than the test wants (line 4)";
    let ran = place.run_with(test, &["patch", "a.md", "-", "--document", "2"]);
    ran.expect(1, "", &[failed]);
    let ran = place.run_with("[{op: test, path: /draft, value: no}]", &["patch", "post.md", "-"]);
    ran.expect(
        1,
        "",
        &["error: post.md: operation 1 of the patch: /draft has another value"],
    );
    place
        .run(&["patch", "post.md", "wrong.yml"])
        .expect(2, "", &["error: wrong.yml:"]);
    assert_eq!((place.read("a.md"), place.read("post.md")), (text.into(), post()));
}

#[test]
fn lint_checks_only_the_yaml_at_the_top() {
    let traps = "---\ndraft: no\nversion: 1.10\n";
    let wrong = "---\ntitle: My page: one\n";
    let place = Workplace::new(&[
        ("post.md", &post()),
        ("traps.md", &format!("{traps}{PAGE}on: no\n")),
        ("wrong.md", &format!("{wrong}{PAGE}")),
        ("open.md", &format!("{wrong}\n# Title\n")),
        ("README.md", "# Title\n\n- `x`: *y*\n"),
    ]);
    let no_end = "note: open.md: the YAML at the top has no end, a second line with --- is missing\n";
    for (arguments, code, messages) in [
        (vec!["post.md"], 0, vec!["no findings in 1 file"]),
        (
            vec!["post.md", "README.md"],
            0,
            vec!["note: README.md has no YAML at the top and is left out\n"],
        ),
        (vec!["traps.md"], 1, vec!["2 findings in 1 file"]),
        (
            vec!["wrong.md"],
            1,
            vec![
                "possible repair: put quotes around the whole value\n",
                "1 finding in 1 file",
            ],
        ),
        (vec!["open.md"], 1, vec![no_end, "1 finding in 1 file"]),
    ] {
        let ran = place.run(&[vec!["lint"], arguments].concat());
        ran.says(code, &messages);
        assert!(!(ran.output + &ran.messages).contains("hunter2"));
    }
    let places = |name: &str| -> Vec<String> {
        let output = place.run(&["lint", name]).output;
        let place = |line: &str| line.split(": ").next().unwrap().to_string();
        output.lines().map(place).collect()
    };
    assert_eq!(places("traps.md"), ["traps.md:2:8", "traps.md:3:10"]);
    assert_eq!(places("wrong.md"), ["wrong.md:2:15"]);
}

/// A page about git can show one as an example.
#[test]
fn lint_finds_a_merge_conflict_only_at_the_top() {
    let conflict = "<<<<<<< HEAD\nhunter2: a: b\n=======\nWords\n>>>>>>> main\n";
    let template = "---\n{% if new %}\ntitle: a\n{% endif %}\n---\n";
    let place = Workplace::new(&[
        ("post.md", &format!("{TOP}---\n\n```\n{conflict}```\n")),
        ("README.md", &format!("# Title\n\n{conflict}")),
        ("template.md", &format!("{template}{conflict}")),
        (
            "top.md",
            &format!("---\n{}---\n**A**: b\n", conflict.replace("a: b", "a")),
        ),
    ]);
    for name in ["post.md", "README.md", "template.md"] {
        let ran = place.run(&["lint", name]);
        ran.expect(0, "", &[]);
        assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
    }
    for word in ["top.md", "*.md"] {
        let ran = place.run(&["lint", word]);
        ran.says(1, &["1 finding in 1 "]);
        let start = "top.md:2:1: This is not valid YAML: this line is a mark of a merge conflict";
        assert!(ran.output.starts_with(start), "{}", ran.output);
        assert_eq!(ran.output.lines().count(), 1, "{}", ran.output);
    }
}

/// A new finding would be a new stop for a script.
#[test]
fn lint_takes_a_file_that_is_yaml_as_a_whole_as_before() {
    let place = Workplace::new(&[
        ("template.md", "---\nversion: 1.10\n---\n{% raw %}\n"),
        ("page.md", "---\ntitle: a\n---\nversion: 1.10\n"),
        ("wrong.md", "---\ntitle: a\n---\nversion: 1.10\nwords: a: b\n"),
    ]);
    let left_out =
        "note: template.md: template, not everything is checked (line 4 only becomes YAML when the template runs)";
    place.run(&["lint", "template.md"]).expect(0, "", &[left_out]);
    let ran = place.run(&["lint", "page.md"]);
    ran.says(1, &["1 finding in 1 file"]);
    assert!(ran.output.starts_with("page.md:4:10: "), "{}", ran.output);
    let ran = place.run(&["lint", "--ignore", "syntax", "wrong.md"]);
    ran.says(1, &["1 finding in 1 file"]);
    assert!(ran.output.starts_with("wrong.md:4:10: "), "{}", ran.output);
}

#[test]
fn diff_compares_the_yaml_at_the_top() {
    let draft = post().replace("draft: true", "draft: \"no\" # not yet");
    let page = post().replace("Hello", "Good morning");
    let place = Workplace::new(&[
        ("post.md", &post()),
        ("draft.md", &draft),
        ("page.md", &page),
        ("top.yml", TOP),
        ("README.md", "# Title\n\n- `x`: *y*\n"),
        ("one.md", "---\na: 1\n---\nb: 1\n"),
        ("two.md", "---\na: 1\n---\nb: 2\n"),
    ]);
    let is_below = "note: only the YAML at the top is compared, the text below it is different too\n";
    let changed = "~ draft: true -> \"no\"\n";
    for (old, new, code, output, has_note) in [
        ("post.md", "draft.md", 1, changed, false),
        ("post.md", "page.md", 0, "", true),
        ("page.md", "draft.md", 1, changed, true),
        ("top.yml", "draft.md", 1, changed, true),
        // both can be read as a whole, as in 1.0
        ("one.md", "two.md", 1, "~ document 2, b: 1 -> 2\n", false),
    ] {
        let ran = place.run(&["diff", old, new]);
        ran.expect(code, output, &[]);
        assert_eq!(
            ran.messages.contains(is_below),
            has_note,
            "{old} {new}\n{}",
            ran.messages
        );
        assert!(!ran.messages.contains("hunter2"));
    }
    place
        .run_with(&post(), &["diff", "-", "draft.md"])
        .expect(1, changed, &[]);
    place
        .run_with(&draft, &["diff", "post.md", "-"])
        .expect(1, changed, &[]);
    let ran = place.run(&["diff", "post.md", "README.md"]);
    ran.expect(2, "", &["error: README.md: this Markdown file has no YAML at the top"]);
}

#[test]
fn a_pattern_finds_markdown_files() {
    let place = Workplace::new(&[
        ("docs/README.md", "# Title\n\nWords: of: a page\n"),
        ("docs/a.md", &post()),
        ("docs/b.yml", "title: YAML\n"),
        ("docs/deep/c.md", &post().replace('\n', "\r\n")),
        ("docs/x.md/d.md", "---\ntitle: D\n---\ntitle: not this\n"),
    ]);
    let left_out = "note: docs/README.md has no YAML at the top and is left out\n";
    let list = "docs/a.md:2       title  changed\ndocs/deep/c.md:2  title  changed\ndocs/x.md/d.md:2  title  changed\n";
    for (arguments, output, messages) in [
        (
            vec!["get", "docs/**/*.md", "title"],
            "Our first post\nOur first post\nD\n",
            vec![left_out],
        ),
        (
            vec!["get", "--path", "docs/**/*.md", "tags[1]"],
            "docs/a.md:5:14\ttags[1]\ndocs/deep/c.md:5:14\ttags[1]\n",
            vec![left_out],
        ),
        (
            vec!["paths", "docs/*.md", "title"],
            "docs/a.md:2\ttitle\tOur first post\n",
            vec![left_out],
        ),
        (vec!["get", "docs", "title"], "YAML\n", vec![]),
        (vec!["get", "docs/*", "title"], "YAML\n", vec![]),
        (vec!["get", "docs/R*.md", "title"], "", vec![left_out]),
        (
            vec!["lint", "docs/**/*.md"],
            "",
            vec![left_out, "no findings in 3 files\n"],
        ),
        (
            vec!["set", "docs/**/*.md", "title", "New"],
            "",
            vec![left_out, list, "3 values in 3 files changed\n"],
        ),
    ] {
        place.run(&arguments).expect(0, output, &messages);
    }
    let after = post().replace("Our first post", "New");
    assert_eq!(place.read("docs/a.md"), after);
    assert_eq!(place.read("docs/deep/c.md"), after.replace('\n', "\r\n"));
    assert_eq!(place.read("docs/x.md/d.md"), "---\ntitle: New\n---\ntitle: not this\n");
    assert_eq!(place.read("docs/b.yml"), "title: YAML\n");
    let ran = place.run(&["set", "docs/*.md", "titel", "x"]);
    ran.expect(2, "", &[left_out, "error: the only file in docs/*.md has no titel"]);
    let ran = place.run(&["get", "docs/*.md", "titel"]);
    ran.expect(2, "", &[left_out, "did you mean confq get 'docs/*.md' title"]);
    assert_eq!(ran.messages.matches(left_out).count(), 1, "{}", ran.messages);
    let ran = place.run(&["get", "docs/*.mdx", "title"]);
    ran.expect(2, "", &["error: no file matches the pattern docs/*.mdx"]);
}

#[test]
fn one_broken_file_stops_a_change_of_all() {
    let place = Workplace::new(&[
        ("a.md", &post()),
        ("b.md", "---\ntitle: a: b\n---\npassword: hunter2: x\n{% raw %}\n"),
        ("c.md", "---\ntitle: a\n"),
    ]);
    let ran = place.run(&["set", "*.md", "title", "x"]);
    let no_end = "error: c.md: the YAML at the top has no end, a second line with --- is missing\n";
    ran.expect(
        2,
        "",
        &["nothing was written, because of 2 files", "error: b.md:2:", no_end],
    );
    assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
    assert_eq!(place.read("a.md"), post());
}

#[test]
fn a_template_at_the_top_is_left_out_whatever_is_below() {
    let conflict = "a: 1\n<<<<<<< HEAD\none\n=======\ntwo\n>>>>>>> other\n";
    let note = "note: b.md is a template and is left out\n";
    for top in [
        "{% if new %}\ntitle: a\n{% endif %}\n",
        // this one is not even readable as a template
        "title: a/{{ if .x -}}\nb\n{{- else -}}\nc\n{{- end }}\n",
    ] {
        let template = format!("---\n{top}---\n{conflict}");
        let place = Workplace::new(&[("a.md", "---\ntitle: a\n---\n"), ("b.md", &template)]);
        let ran = place.run(&["set", "*.md", "title", "x"]);
        ran.expect(0, "", &[note, "1 value in 1 file changed"]);
        assert_eq!(place.read("b.md"), template);
    }
}

#[test]
fn lint_reads_only_the_top_of_what_a_pattern_finds() {
    let place = Workplace::new(&[("a.md", "---\nversion: 1.10\n---\n{% raw %}\non: no\n")]);
    place
        .run(&["lint", "a.md"])
        .expect(0, "", &["note: a.md: template, not everything is checked"]);
    for patterns in [["*.md"].as_slice(), &["*.md", "*.markdown", "a.*.mdx", "?.md"]] {
        place.write("b.markdown", "---\n---\n");
        place.write("a.b.mdx", "---\n---\n");
        let ran = place.run(&[&["lint"], patterns].concat());
        ran.says(1, &["1 finding in "]);
        assert!(ran.output.starts_with("a.md:2:10: "), "{}", ran.output);
    }
}

/// 1.0 found no Markdown files there, and a finding in one would stop a script.
#[test]
fn lint_leaves_out_what_a_pattern_finds_beside_other_files() {
    let place = Workplace::new(&[
        ("docs/a.md", "---\ndraft: no\n---\n"),
        ("docs/b.md", "---\ndraft: false\n---\n"),
        ("docs/[c].md", "---\ndraft: false\n---\n"),
        ("k8s/a.yml", "a: 1\n"),
    ]);
    let note = "note: 'docs/*.md' only finds Markdown files in a call without other files\n";
    for other in ["k8s/a.yml", "k8s", "k8s/*.yml", "docs/b.md", "docs/[c].md"] {
        for words in [["docs/*.md", other], [other, "docs/*.md"]] {
            let ran = place.run(&[&["lint"][..], &words].concat());
            ran.expect(0, "", &[note, "no findings in 1 file\n"]);
            assert_eq!(ran.messages.matches("note: ").count(), 1, "{}", ran.messages);
        }
    }
    let ran = place.run_with("a: 1\n", &["lint", "-", "docs/*.md"]);
    ran.expect(0, "", &[note, "no findings in 1 file\n"]);
    place
        .run(&["lint", "docs/*.md"])
        .says(1, &["1 finding in 1 of 3 files\n"]);
}

#[cfg(unix)]
#[test]
fn a_pattern_names_what_it_leaves_out() {
    // a folder means only its YAML files, whatever its name is
    let place = Workplace::new(&[("a.md", &post()), ("folder.md/b.yml", "title: B\n")]);
    std::os::unix::fs::symlink("../a.md", place.path("folder.md/c.md")).unwrap();
    std::os::unix::fs::symlink("b.yml", place.path("folder.md/d.yml")).unwrap();
    let made = std::process::Command::new("mkfifo").arg(place.path("e.md")).status();
    assert!(made.unwrap().success());
    let ran = place.run(&["get", "*.md", "title"]);
    let link = "note: folder.md/d.yml is a symbolic link and is left out, name it directly to add it\n";
    let pipe = "note: e.md is not a regular file and is left out\n";
    ran.expect(0, "Our first post\nB\n", &[link, pipe]);
    assert_eq!(ran.messages.matches("note: ").count(), 2, "{}", ran.messages);
}

#[cfg(target_os = "linux")]
#[test]
fn a_name_that_cannot_be_read_stops_a_pattern() {
    use std::os::unix::ffi::OsStrExt;
    let place = Workplace::new(&[("a.md", &post())]);
    let name = std::ffi::OsStr::from_bytes(b"b\xFF.md");
    std::fs::write(place.path("").join(name), post()).unwrap();
    let message = ".md cannot be read: its name is not UTF-8 text\n";
    for arguments in [
        ["set", "*.md", "title", "x"].as_slice(),
        &["get", "*.md", "title"],
        &["lint", "*.md"],
    ] {
        place.run(arguments).says(2, &[message]);
    }
    assert_eq!(place.read("a.md"), post());
    place.run(&["lint", "*"]).says(2, &["there are no .yml or .yaml files"]);
}

#[cfg(unix)]
mod editing {
    use super::*;

    /// The editor is a script that gets the file as `$1`.
    fn place(text: &str, script: &str) -> Workplace {
        let mut place = Workplace::new(&[("post.md", text)]);
        place.write("../editor.sh", script);
        let editor = place.path("../editor.sh");
        place.set("EDITOR", &format!("sh '{}'", editor.display()));
        place
    }

    #[test]
    fn a_part_of_the_yaml_at_the_top_is_edited() {
        let place = place(&post(), "sed -i.old s/news/shop/ \"$1\" && rm \"$1.old\"");
        place.run(&["edit", "post.md", "tags"]).expect(
            0,
            "",
            &["changed post.md (1 line changed, 11 stay exactly as they are)"],
        );
        assert_eq!(place.read("post.md"), post().replace("news", "shop"));
        place.run(&["edit", "post.md:3"]).expect(0, "", &["nothing was edited"]);
        place
            .run(&["edit", "post.md:9"])
            .expect(2, "", &["error: post.md: line 9 is below the YAML at the top"]);
        // the whole file is YAML, as in 1.0
        let text = "---\na: 1\n---\nb: news\n";
        place.write("post.md", text);
        let note = "note: post.md: this changes the text of the page, not the YAML at the top\n";
        place.run(&["edit", "post.md", "b"]).expect(0, "", &[note]);
        assert_eq!(place.read("post.md"), text.replace("news", "shop"));
    }

    #[test]
    fn a_text_that_ends_the_yaml_at_another_line_is_kept_and_not_written() {
        let place = place(&post(), "printf 'title: a\\n...\\n' > \"$1\"");
        place
            .run(&["edit", "post.md", ""])
            .expect(2, "", &["post.md stays as it is, your text is in post.md.edited"]);
        assert_eq!(
            (place.read("post.md"), place.read("post.md.edited")),
            (post(), "title: a\n...\n".into())
        );
        // written as in 1.0 if the whole file is YAML
        place.write("post.md", "---\ntitle: b\n---\n");
        let note = "note: post.md: after this change, the YAML at the top starts or ends at another line\n";
        place.run(&["edit", "post.md", ""]).expect(0, "", &[note]);
        assert_eq!(place.read("post.md"), "---\ntitle: a\n...\n---\n");
    }

    #[test]
    fn a_kept_text_can_be_put_into_a_page_that_has_changed() {
        let place = place(&post(), "echo more >> post.md; echo false > \"$1\"");
        let ran = place.run(&["edit", "post.md", "draft"]);
        let tip = "tip: VISUAL='cp post.md.edited' confq edit post.md draft puts it into the file";
        ran.expect(
            2,
            "",
            &["post.md was changed in the meantime and stays as it is now", tip],
        );
        assert_eq!(place.read("post.md"), post() + "more\n");
    }
}

#[test]
fn toml_at_the_top_is_named() {
    let page = "+++\r\ntitle = \"Hello\"\r\n+++\r\n\r\n# Hello\r\n";
    let place = Workplace::new(&[("page.md", page)]);
    let message =
        "error: page.md: this page has TOML at the top, between two lines of +++, and confq only reads YAML there";
    for command in [
        vec!["get", "page.md", "title"],
        vec!["set", "page.md", "title", "Hi"],
        vec!["delete", "page.md", "title"],
        vec!["rename", "page.md", "title", "name"],
    ] {
        place.run(&command).says(2, &[message]);
    }
    let note = "note: page.md has no YAML at the top and is left out";
    place.run(&["get", "*.md", "title"]).says(0, &[note]);
    assert_eq!(place.read("page.md"), page);
}
