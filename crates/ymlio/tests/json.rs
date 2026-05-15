//! JSON files: the name decides how they are read, and every command knows their comments.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const SETTINGS: &str = "{\n  // the target\n  \"compilerOptions\": {\n    \"target\": \"es5\", // old browsers\n    \
                        \"strict\": true,\n  },\n}\n";

#[test]
fn comments_in_json_are_no_keys() {
    let place = Workplace::new(&[("tsconfig.json", SETTINGS)]);
    place
        .run(&["lint", "tsconfig.json"])
        .says(0, &["no findings in 1 file"]);
    place.run(&["paths", "tsconfig.json"]).expect(
        0,
        "compilerOptions.target\tes5\ncompilerOptions.strict\ttrue\n",
        &[],
    );
    place.run(&["get", "tsconfig.json", "compilerOptions"]).expect(
        0,
        "{\n  \"target\": \"es5\", // old browsers\n  \"strict\": true,\n}\n",
        &[],
    );
    place
        .run(&["set", "tsconfig.json", "compilerOptions.target", "es2022"])
        .expect(
            0,
            "",
            &["changed tsconfig.json (1 line changed, 6 stay exactly as they are)"],
        );
    assert_eq!(place.read("tsconfig.json"), SETTINGS.replace("es5", "es2022"));
    place.run(&["set", "tsconfig.json", "compilerOptions.lib[+]", "dom", "--create"]);
    place.run(&["delete", "tsconfig.json", "compilerOptions.target"]);
    assert_eq!(
        place.read("tsconfig.json"),
        "{\n  // the target\n  \"compilerOptions\": {\n    \"strict\": true,\n    \"lib\": [\"dom\"],\n  },\n}\n"
    );
}

#[test]
fn the_tip_about_a_conflict_is_only_for_files_that_git_merges_with_ymlio() {
    let marks = "{\n<<<<<<< HEAD\n  \"a\": 1\n=======\n  \"a\": 2\n>>>>>>> other\n}\n";
    let place = Workplace::new(&[("a.yml", marks), ("package-lock.json", marks)]);
    let tip = "ymlio merge a.yml";
    place.run(&["get", "a.yml", "a"]).expect(2, "", &[tip]);
    let ran = place.run(&["get", "package-lock.json", "a"]);
    assert!(
        ran.code == 2 && !ran.messages.contains("ymlio merge"),
        "{}",
        ran.messages
    );
}

#[test]
fn a_file_with_a_single_value_stays_json() {
    for (text, path, value, expected) in [
        ("null\n", "a", "1", "{\"a\": 1}\n"),
        ("12\n", "", "web", "\"web\"\n"),
        ("null\n", "", "[a, 0x1F]", "[\"a\", 31]\n"),
    ] {
        let place = Workplace::new(&[("x.json", text), ("data.json", "{}\n")]);
        place.run(&["set", "x.json", path, value, "--create"]).says(0, &[]);
        assert_eq!(place.read("x.json"), expected);
    }
    // a key can have the name of a file
    let place = Workplace::new(&[("x.json", "{\"data\": {\"json\": 1}}\n"), ("data.json", "{}\n")]);
    place.run(&["set", "x.json", "data.json", "2"]).says(0, &[]);
    assert_eq!(place.read("x.json"), "{\"data\": {\"json\": 2}}\n");
}

#[test]
fn an_editor_gets_a_part_with_its_comments() {
    let mut place = Workplace::new(&[("a.jsonc", SETTINGS)]);
    place.set("VISUAL", "sed -i.bak -e 's/old/new/' -e 's/es5/es6/'");
    if cfg!(unix) {
        place
            .run(&["edit", "a.jsonc", "compilerOptions"])
            .says(0, &["1 line changed"]);
        assert_eq!(
            place.read("a.jsonc"),
            SETTINGS.replace("old", "new").replace("es5", "es6")
        );
    }
}

#[test]
fn standard_input_and_other_names_are_json_if_nothing_else_makes_sense() {
    let place = Workplace::new(&[
        (".babelrc", "{ // c\n \"a\": 1\n}\n"),
        ("a.yml", "[\"a\", // b\n\"c\"]\n"),
    ]);
    place.run(&["get", ".babelrc", "a"]).expect(0, "1\n", &[]);
    place.run(&["get", "a.yml", "[1]"]).expect(0, "// b \"c\"\n", &[]);
    let text = "/* c */ {\"a\": 1}\n";
    place
        .run_with(text, &["set", "-", "a", "2"])
        .expect(0, "/* c */ {\"a\": 2}\n", &[]);
}

#[test]
fn json5_stops_before_something_is_written() {
    let text = "{name: 'it\\'s', a: 1}\n";
    let place = Workplace::new(&[("a.json5", text), ("b.json5", "{ // c\n  name: 'x', }\n")]);
    place.run(&["set", "a.json5", "a", "2"]).expect(
        2,
        "",
        &["a.json5:1: this JSON5 cannot be read: a text in single quotes with a backslash cannot be read here"],
    );
    assert_eq!(place.read("a.json5"), text);
    place
        .run(&["set", "b.json5", "name", "y"])
        .says(0, &["changed b.json5"]);
    assert_eq!(place.read("b.json5"), "{ // c\n  name: \"y\", }\n");
}

#[test]
fn the_first_key_of_an_empty_file_is_json() {
    let place = Workplace::new(&[("a.json", "{}\n"), ("a.yml", "{}\n")]);
    place.run(&["set", "a.json", "a", "b"]).says(0, &[]);
    place.run(&["set", "a.yml", "a", "b"]).says(0, &[]);
    assert_eq!(
        (place.read("a.json"), place.read("a.yml")),
        ("{\"a\": \"b\"}\n".into(), "a: b\n".into())
    );
}

#[test]
fn json_with_comments_is_not_taken_apart() {
    let place = Workplace::new(&[("tsconfig.json", SETTINGS), ("a.json", "{\"a\": {\"b\": 1}}\n")]);
    for command in ["split", "check"] {
        place
            .run(&[command, "tsconfig.json"])
            .expect(2, "", &["this is JSON with comments"]);
    }
    assert_eq!(place.names(), ["a.json", "tsconfig.json"]);
    place.run(&["split", "a.json", "-o", "parts"]).says(0, &[]);
    assert_eq!(place.read("parts/a.yml"), "{\"b\": 1}\n");
}

#[test]
fn a_mistake_in_json_is_explained() {
    let place = Workplace::new(&[("a.json", "{\n  \"a\": 1 // one\n  \"password\": \"secret\"\n}\n")]);
    let ran = place.run(&["get", "a.json", "a"]);
    ran.expect(
        2,
        "",
        &["a.json:3: a comma is missing before this", "+ 2 |   \"a\": ..., // ..."],
    );
    assert!(!ran.messages.contains("secret"), "{}", ran.messages);
    place.write("b.json", "{\n  \"a\": 1\n  \"b\": \"{{ x }}\"\n}\n");
    place
        .run(&["lint", "b.json"])
        .says(1, &["+ 2 |   \"a\": ...,", "1 finding in 1 file"]);
    place.write("c.json", "{\n  \"a: 1,\n  \"b\": 2\n}\n");
    place.run(&["lint", "c.json"]).says(1, &["+ 2 |   \"a\": ...,"]);
}

/// Before, this took minutes.
#[test]
fn many_places_in_a_long_json_file_change_fast() {
    let entry =
        |number: usize| format!("\"p{number}\": {{\"version\": \"1.0\", \"files\": [{number}, 2, 3, 4, 5, 6]}}");
    let entries: Vec<String> = (0..3000).map(entry).collect();
    let on_one_line = format!("{{{}}}", entries.join(", "));
    let on_many_lines = format!("{{\n{}\n}}\n", entries.join(",\n"));
    let place = Workplace::new(&[("one.json", &on_one_line), ("many.json", &on_many_lines)]);
    let start = std::time::Instant::now();
    let ran = place.run(&["paths", "one.json"]);
    assert_eq!((ran.code, ran.output.lines().count()), (0, 21_000));
    place
        .run(&["set", "many.json", "[*].version", "2.0"])
        .says(0, &["3000 lines changed"]);
    assert_eq!(place.read("many.json"), on_many_lines.replace("1.0", "2.0"));
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}

#[test]
fn a_pattern_with_the_ending_finds_json_files() {
    let text = "{\n  // c\n  \"version\": \"1.0\"\n}\n";
    let place = Workplace::new(&[
        ("a/package.json", "{\"version\": \"1.0\"}\n"),
        ("a/deep/x.jsonc", text),
        ("a/node_modules/x/package.json", "{\"version\": \"7.0\"}\n"),
        ("a/x.yml", "version: 5\n"),
    ]);
    place
        .run(&["set", "a/**/*.json*", "version", "2.0"])
        .says(2, &["there are no .yml or .yaml files", "'**/*.json'"]);
    place
        .run(&["get", "a/**/*.json", "version"])
        .expect(0, "1.0\n", &["node_modules is left out"]);
    place
        .run(&["paths", "a/deep/*.jsonc"])
        .expect(0, "a/deep/x.jsonc:3\tversion\t1.0\n", &[]);
    place
        .run(&["set", "a/**/*.jsonc", "version", "2.0"])
        .says(0, &["a/deep/x.jsonc:3  version  changed", "1 value in 1 file changed"]);
    assert_eq!(place.read("a/deep/x.jsonc"), text.replace("1.0", "2.0"));
    let ran = place.run(&["lint", "a/**/node_modules/**/*.json"]);
    ran.says(0, &["no findings in 1 file"]);
    assert!(!ran.messages.contains("left out"), "{}", ran.messages);
    // combine takes every file, as before
    let ran = place.run(&["combine", "a/**/*.json", "--stdout"]);
    assert!(ran.code == 0 && ran.output.contains("7.0"), "{}", ran.messages);
    // a folder means its YAML files, as before
    place.run(&["paths", "a"]).expect(0, "a/x.yml:1\tversion\t5\n", &[]);
    place
        .run(&["paths", "a/**/*"])
        .expect(0, "a/x.yml:1\tversion\t5\n", &[]);
    place
        .run(&["get", "a/package.jsn", "version"])
        .expect(2, "", &["ymlio get a/package.json version"]);
}

const EVENTS: &str = "{\"level\": \"info\", \"text\": \"start\"}\n{\"level\": \"error\", \"code\": [1, 2]}\n\n{\"level\": \"info\", \"text\": \"end\"}\n";

#[test]
fn each_line_of_a_jsonl_file_is_a_document() {
    let place = Workplace::new(&[("a/events.jsonl", EVENTS), ("old.jsonl", EVENTS)]);
    let name = "a/events.jsonl";
    place.run(&["lint", name]).says(0, &["no findings in 1 file"]);
    place.run(&["get", name, "[**].text"]).expect(0, "start\nend\n", &[]);
    place
        .run(&["get", name, "level", "--document", "3"])
        .expect(0, "info\n", &[]);
    place
        .run(&["get", name, "level"])
        .expect(2, "", &["3 documents have this path", "3   line 4"]);
    place
        .run_with(EVENTS, &["get", "-", "code[1]", "--where", "level=error"])
        .expect(0, "2\n", &[]);
    place.run(&["paths", "a/**/*.jsonl", "--where", "level=error"]).expect(
        0,
        "a/events.jsonl:2\tlevel\terror\na/events.jsonl:2\tcode[0]\t1\na/events.jsonl:2\tcode[1]\t2\n",
        &[],
    );
    place
        .run(&["set", name, "level", "debug", "--where", "level=info"])
        .says(
            0,
            &[
                "a/events.jsonl:4  level  changed",
                "2 lines changed, 2 stay exactly as they are",
            ],
        );
    assert_eq!(place.read(name), EVENTS.replace("info", "debug"));
    place.run(&["diff", "old.jsonl", name]).expect(
        1,
        "~ document 1, level: info -> debug\n~ document 3, level: info -> debug\n",
        &[],
    );
    place
        .run(&["delete", "a/*.jsonl", "[**].text"])
        .says(0, &["2 values in 1 file"]);
    place
        .run(&["set", name, "code", "{\n\"a\": 0x1F\n}", "--document", "2"])
        .says(0, &[]);
    assert_eq!(
        place.read(name),
        "{\"level\": \"debug\"}\n{\"level\": \"error\", \"code\": {\"a\": 31}}\n\n{\"level\": \"debug\"}\n"
    );
}

#[test]
fn a_jsonl_file_with_one_line_can_be_taken_apart_as_before() {
    let place = Workplace::new(&[("a.jsonl", EVENTS), ("b.jsonl", "{\"a\": {\"b\": 1}}\n")]);
    for command in ["split", "check"] {
        place
            .run(&[command, "a.jsonl"])
            .expect(2, "", &["a.jsonl: this file has a JSON value on each line"]);
    }
    place.run(&["split", "b.jsonl", "-o", "parts"]).says(0, &[]);
    assert_eq!(place.read("parts/a.yml"), "{\"b\": 1}\n");
}

#[test]
fn a_mistake_in_an_edited_part_has_its_own_line() {
    let mut place = Workplace::new(&[("a.json", "{\n  \"z\": 1,\n  \"a\": {\n    \"b\": 1\n  }\n}\n")]);
    place.set("VISUAL", "sed -i.bak s/1/hello/");
    if cfg!(unix) {
        place
            .run(&["edit", "a.json", "a"])
            .says(2, &["this is not valid JSON: line 2: a text needs double quotes"]);
    }
}

#[test]
fn lint_knows_the_folder_from_inside() {
    let place = Workplace::new(&[(".vscode/settings.json", "{\"a\": 1,}\n"), ("a.json", "{\"a\": 1,}\n")]);
    place.run(&["lint", "a.json"]).says(1, &["1 finding in 1 file"]);
    let mut command = place.command(&["lint", "settings.json"]);
    let ran = command.current_dir(place.path(".vscode")).output().unwrap();
    assert_eq!(ran.status.code(), Some(0), "{ran:?}");
}

#[test]
fn a_part_with_comments_is_refused() {
    let file = "app:\n  image: x\n";
    let place = Workplace::new(&[("x.yml", file), ("p/app.json", "{\"image\": \"z\", // w\n \"b\": 1}\n")]);
    for command in [
        &["check", "x.yml", "p", "--name", "{key}.json"][..],
        &["combine", "p", "--into", "x.yml", "--name", "{key}.json"],
    ] {
        place
            .run(command)
            .expect(2, "", &["p/app.json: this part is JSON with comments"]);
    }
    assert_eq!(place.read("x.yml"), file);
}

#[test]
fn diff_and_why_read_the_comments() {
    let place = Workplace::new(&[
        ("a.jsonc", SETTINGS),
        (
            "b.jsonc",
            &SETTINGS.replace("es5", "es6").replace("the target", "a target"),
        ),
    ]);
    place.run(&["diff", "a.jsonc", "b.jsonc"]).says(1, &[]);
    let ran = place.run(&["diff", "a.jsonc", "b.jsonc"]);
    assert!(
        ran.output.starts_with("~ compilerOptions.target: es5 -> es6\n"),
        "{}",
        ran.output
    );
    let ran = place.run(&["why", "a.jsonc", "compilerOptions.strict"]);
    assert!(
        ran.code == 0 && ran.output.contains("line 5, column 15"),
        "{}",
        ran.output
    );
}

#[test]
fn an_empty_json_file_gets_json() {
    for (name, expected) in [("a.json", "{\"a\": 1}"), ("a.jsonl", "{\"a\": 1}"), ("a.yml", "a: 1")] {
        let place = Workplace::new(&[(name, "")]);
        place.run(&["set", name, "a", "1", "--create"]).says(0, &[]);
        assert_eq!(place.read(name).trim_end(), expected);
    }
}

#[test]
fn a_json_file_stays_json_when_its_parts_come_back() {
    let text = "{\n  \"a\": {\n    \"x\": 1\n  }\n}\n";
    let place = Workplace::new(&[("x.json", text), ("parts/a.yml", "x: hello\n")]);
    let command = ["combine", "parts", "--into", "x.json"];
    place
        .run(&command)
        .expect(2, "", &["x.json: this file would not be JSON any more", "--json"]);
    assert_eq!(place.read("x.json"), text);
    place.write("parts/a.yml", "\"x\": \"hello\"\n");
    place.run(&command).says(0, &["changed x.json"]);
    assert_eq!(place.read("x.json"), "{\n  \"a\": {\"x\": \"hello\"}\n}\n");
}

const OPTIONS: &str = r#"{
  // the compiler
  "options": {
    "target": "es5", // old

    /* no mistakes */
    "strict": true
  },
  "include": ["src"], // files
  "empty": {}, "full": {
    // later
  }
}
"#;

#[test]
fn entries_of_json_are_renamed_moved_and_sorted_with_their_comments() {
    let changed = |call: &[&str]| {
        let place = Workplace::new(&[("a.jsonc", OPTIONS)]);
        place.run(call).says(0, &["changed a.jsonc ("]);
        place.read("a.jsonc")
    };
    assert_eq!(
        changed(&["rename", "a.jsonc", "options.strict", "all \"strict\""]),
        OPTIONS.replace("\"strict\"", r#""all \"strict\"""#)
    );
    assert_eq!(
        changed(&["sort", "a.jsonc", "options"]),
        OPTIONS.replace(
            "    \"target\": \"es5\", // old\n\n    /* no mistakes */\n    \"strict\": true\n",
            "    /* no mistakes */\n    \"strict\": true,\n\n    \"target\": \"es5\" // old\n"
        )
    );
    let without_include = OPTIONS.replace("  \"include\": [\"src\"], // files\n", "");
    assert_eq!(
        changed(&["move", "a.jsonc", "include", "options.files"]),
        without_include.replace(
            "\"strict\": true\n",
            "\"strict\": true,\n    \"files\": [\"src\"] // files\n"
        )
    );
    assert_eq!(
        changed(&["move", "a.jsonc", "include", "empty.include"]),
        without_include.replace(
            "\"empty\": {}",
            "\"empty\": {\n    \"include\": [\"src\"] // files\n  }"
        )
    );
}

#[test]
fn sort_and_move_stop_if_a_comment_in_json_would_be_lost_or_change_its_entry() {
    let place = Workplace::new(&[("a.jsonc", OPTIONS)]);
    place.run(&["sort", "a.jsonc", ""]).says(
        2,
        &[
            "it is not clear which entry a comment in brackets belongs to",
            "put each entry with its comments on lines of its own first",
        ],
    );
    place.run(&["move", "a.jsonc", "include", "full.include"]).says(
        2,
        &["include cannot be moved to full.include: the brackets there have a comment in them"],
    );
    assert_eq!(place.read("a.jsonc"), OPTIONS);
    let text = "{\n  \"c\": 1, // one\n  \"b\": {},\n  \"a\": {}\n}\n";
    place.write("a.yml", text);
    for call in [&["sort", "a.yml", ""][..], &["move", "a.yml", "c", "a.c"]] {
        place
            .run(call)
            .says(2, &["this is JSON with comments, but it is read as YAML"]);
    }
    assert_eq!(place.read("a.yml"), text);
}

#[test]
fn a_template_of_json_gets_json_and_no_change_hits_a_comment() {
    let text = "{\n  \"a\": 1, // one\n  \"b\": {{ b }},\n  \"c\": \"x\"\n}\n";
    let place = Workplace::new(&[("a.json.j2", text), ("b.json.j2", &text.replace(" // one", ""))]);
    for call in [&["a", "[1, z]"][..], &["b", "2"], &["d", "2"]] {
        let ran = place.run(&[&["set", "a.json.j2"], call].concat());
        ran.says(
            2,
            &[
                "this is JSON with comments, but it is read as YAML",
                "tip: take the comments out",
            ],
        );
    }
    assert_eq!(place.read("a.json.j2"), text);
    place
        .run(&["set", "a.json.j2", "a", "2"])
        .says(0, &["changed a.json.j2"]);
    assert_eq!(place.read("a.json.j2"), text.replace('1', "2"));
    place
        .run(&["set", "b.json.j2", "d", "y", "a", "[z]"])
        .says(0, &["changed b.json.j2"]);
    assert_eq!(
        place.read("b.json.j2"),
        "{\n  \"a\": [\"z\"],\n  \"b\": {{ b }},\n  \"c\": \"x\",\n  \"d\": \"y\"\n}\n"
    );
}

#[test]
fn a_moved_entry_has_the_indentation_of_the_file() {
    let place = Workplace::new(&[(
        "a.json",
        "{\n    \"a\": {\n        \"b\": 1 // b\n    },\n    \"c\": {}\n}\n",
    )]);
    place
        .run(&["move", "a.json", "a.b", "c.b"])
        .says(0, &["changed a.json"]);
    let moved = "{\n    \"a\": {},\n    \"c\": {\n        \"b\": 1 // b\n    }\n}\n";
    assert_eq!(place.read("a.json"), moved);
}

#[test]
fn a_heading_in_json_stays_and_a_note_names_it() {
    let launch = "{\n    // Use IntelliSense to learn about possible attributes.\n    \"version\": \"0.2.0\",\n    \
                  \"configurations\": [\n        {\"name\": \"Run\"}\n    ],\n    \"inputs\": {}\n}\n";
    let options = "{\n  \"o\": {\n    /* Visit the page */\n\n    /* Basic Options */\n    \"target\": \"es5\", /* one */\n    \
                   \"module\": \"commonjs\",\n    // \"lib\": [],\n    \"declaration\": true,\n\n    /* Strict Options */\n    \
                   \"strict\": true,\n    \"alwaysStrict\": true\n    // \"x\": 1\n  }\n}\n";
    let place = Workplace::new(&[("launch.json", launch), ("tsconfig.json", options)]);
    place
        .run(&["sort", "launch.json", ""])
        .says(0, &["the comment at the top stays"]);
    let sorted = "{\n    // Use IntelliSense to learn about possible attributes.\n    \"configurations\": [\n        \
                  {\"name\": \"Run\"}\n    ],\n    \"inputs\": {},\n    \"version\": \"0.2.0\"\n}\n";
    assert_eq!(place.read("launch.json"), sorted);
    // four spaces, as in the rest of the file
    place.write("launch.json", launch);
    place
        .run(&["move", "launch.json", "version", "inputs.version"])
        .says(0, &["the comment at the top stays"]);
    let moved = "{\n    // Use IntelliSense to learn about possible attributes.\n    \"configurations\": [\n        \
                 {\"name\": \"Run\"}\n    ],\n    \"inputs\": {\n        \"version\": \"0.2.0\"\n    }\n}\n";
    assert_eq!(place.read("launch.json"), moved);

    let unclear = place.run(&["sort", "tsconfig.json", "o"]);
    unclear.says(
        2,
        &[
            "the comment above \"declaration\" would touch the heading above it",
            "add a blank line below line 5 first",
        ],
    );
    let options = options.replace("    // \"lib\": [],\n", "");
    place.write("tsconfig.json", &options);
    place.run(&["sort", "tsconfig.json", "o"]).says(
        0,
        &[
            "\"/* Basic Options */\" stays as a heading, it was above \"target\" and is now above \"declaration\"",
            "\"/* Strict Options */\" stays as a heading, it was above \"strict\" and is now above \"alwaysStrict\"",
            "\"// \"x\": ...\" stays at the end, it was below \"alwaysStrict\" and is now below \"strict\"",
        ],
    );
    let sorted = "{\n  \"o\": {\n    /* Visit the page */\n\n    /* Basic Options */\n    \"declaration\": true,\n    \
                  \"module\": \"commonjs\",\n    \"target\": \"es5\", /* one */\n\n    /* Strict Options */\n    \
                  \"alwaysStrict\": true,\n    \"strict\": true\n    // \"x\": 1\n  }\n}\n";
    assert_eq!(place.read("tsconfig.json"), sorted);
}

#[test]
fn a_note_counts_the_json_files_that_a_folder_leaves_out() {
    let json = "{\"a\": 2}\n";
    let mut files = vec![
        ("k/a.yml", "a: 1\n"),
        ("k/package.json", json),
        ("k/deep/package-lock.json", json),
        ("k/.settings/x.json", json),
        ("k/node_modules/x/x.json", json),
    ];
    let quiet = Workplace::new(&files);
    files.extend([("k/tsconfig.json", json), ("only/x.json", json)]);
    let one = Workplace::new(&files);
    files.push(("k/deep/x.json", json));
    let two = Workplace::new(&files);
    for arguments in [["paths", "k", ""], ["get", "k", "a"]] {
        let arguments: Vec<&str> = arguments.into_iter().filter(|word| !word.is_empty()).collect();
        let ran = quiet.run(&arguments);
        assert_eq!((ran.code, ran.messages.as_str()), (0, ""), "{arguments:?}");
        let expected = ran.output;
        let note = "note: k/tsconfig.json is left out, 'k/**/*.json' finds JSON files\n";
        one.run(&arguments).expect(0, &expected, &[note]);
        let note = "note: 2 JSON files are left out, 'k/**/*.json' finds them\n";
        two.run(&arguments).expect(0, &expected, &[note]);
    }
    // on a build server, this line would come each time
    let lint = two.run(&["lint", "k"]);
    assert_eq!(
        (lint.code, lint.messages.contains("JSON")),
        (0, false),
        "{}",
        lint.messages
    );
    let tip = "tip: only/x.json is left out, 'only/**/*.json' finds JSON files";
    two.run(&["paths", "only"]).expect(2, "", &[tip]);
    two.run(&["set", "only", "a", "1"]).expect(2, "", &[tip]);
}

#[test]
fn a_pattern_without_a_file_says_where_to_look() {
    let place = Workplace::new(&[("k/deep/a.yaml", "a: 1\n")]);
    for (pattern, tip) in [
        ("*.yaml", "tip: '**/*.yaml' also looks into the folders below"),
        ("k/*.yaml", "tip: 'k/**/*.yaml' also looks into the folders below"),
        ("k/**/*.yml", "tip: check the pattern and the folder you are in"),
        ("none/*.yml", "tip: check the pattern and the folder you are in"),
    ] {
        let ran = place.run(&["paths", pattern]);
        ran.expect(
            2,
            "",
            &[&format!("error: no file matches the pattern {pattern}\n"), tip],
        );
    }
}

#[test]
fn a_broken_value_for_json_is_not_called_broken_yaml() {
    let place = Workplace::new(&[("a.json", "{\"a\": 1}\n"), ("a.yml", "a: 1\n")]);
    let ran = place.run(&["set", "a.json", "a", "@x/y"]);
    ran.says(2, &["the new value: line 1, column 1: a value cannot start with @"]);
    let ran = place.run(&["set", "a.yml", "a", "@x/y"]);
    ran.says(2, &["the new value: this is not valid YAML: line 1, column 1"]);
}
