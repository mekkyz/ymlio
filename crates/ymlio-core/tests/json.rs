//! JSON with comments: what is read, what stays, and where ymlio stops.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "a test may panic"
)]

mod jsonc;
#[path = "held/random.rs"]
mod random;

use jsonc::{Document, Value};
use random::Numbers;
use ymlio_core::lint::lint_as;
use ymlio_core::{Editor, Json, Path, ReadAs, Result, SetOptions, delete_order, parse_named};

const SETTINGS: &str = r#"{
  // the target
  "compilerOptions": {
    "target": "es5", // old browsers
    /* Modules */
    "module": "commonjs", /* or esnext */
    "lib": ["dom", /* two */ "es6", ],
    // last
    "strict": true,
  },
  "include": ["src/**/*"] // all
}
"#;

fn paths(typed: &[&str]) -> Vec<(usize, Path)> {
    typed.iter().map(|path| (0, path.parse().unwrap())).collect()
}

fn set(name: &str, text: &str, places: &[(usize, Path)], value: &str, read_as: ReadAs) -> Result<String> {
    let tree = parse_named(name, text).valid()?;
    let options = SetOptions {
        read_as,
        creates_path: true,
    };
    let mut editor = Editor::new(&tree)?;
    editor
        .set_in_documents(places, value, options)
        .map_err(|(_, problem)| problem)?;
    Ok(editor.finish()?.text)
}

fn delete(name: &str, text: &str, places: &[(usize, Path)]) -> Result<String> {
    let tree = parse_named(name, text).valid()?;
    let mut editor = Editor::new(&tree)?;
    editor.delete_in_documents(places).map_err(|(_, problem)| problem)?;
    Ok(editor.finish()?.text)
}

fn patch(name: &str, text: &str, operations: &str) -> Result<String> {
    let tree = parse_named(name, text).valid()?;
    let mut editor = Editor::new(&tree)?;
    editor.patch(0, operations)?;
    Ok(editor.finish()?.text)
}

#[test]
fn one_value_changes_and_every_comment_stays() {
    for (path, value, old, new) in [
        ("compilerOptions.target", "es2022", "\"es5\"", "\"es2022\""),
        ("compilerOptions.module", "a // b", "\"commonjs\"", "\"a // b\""),
        ("compilerOptions.lib[1]", "x", "\"es6\"", "\"x\""),
        ("compilerOptions.lib[+]", "x", "\"es6\",", "\"es6\", \"x\","),
        ("compilerOptions.strict", "false", "true", "false"),
        ("compilerOptions.new", "1", "true,\n", "true,\n    \"new\": 1,\n"),
        (
            "files",
            "[a, {b: no}]",
            "] // all\n",
            "], // all\n  \"files\": [\"a\", {\"b\": \"no\"}]\n",
        ),
        ("a.b", "0x1F", "] // all\n", "], // all\n  \"a\": {\"b\": 31}\n"),
    ] {
        let found = set("tsconfig.json", SETTINGS, &paths(&[path]), value, ReadAs::LikeBefore).unwrap();
        assert_eq!(found, SETTINGS.replace(old, new), "{path}");
    }
}

#[test]
fn comments_go_with_the_entry_they_are_about() {
    for (path, gone) in [
        ("compilerOptions.target", "    \"target\": \"es5\", // old browsers\n"),
        (
            "compilerOptions.module",
            "    /* Modules */\n    \"module\": \"commonjs\", /* or esnext */\n",
        ),
        ("compilerOptions.lib[0]", "\"dom\", "),
        ("compilerOptions.lib[1]", " /* two */ \"es6\","),
        ("compilerOptions.strict", "    // last\n    \"strict\": true,\n"),
    ] {
        let found = delete("tsconfig.json", SETTINGS, &paths(&[path])).unwrap();
        assert_eq!(found, SETTINGS.replace(gone, ""), "{path}");
    }
    let found = delete("tsconfig.json", SETTINGS, &paths(&["include"])).unwrap();
    assert!(found.ends_with("    \"strict\": true,\n  }\n}\n"), "{found}");
}

#[test]
fn the_comment_at_the_top_stays_as_in_yaml() {
    const NOTE: &str = "the comment at the top stays, because it can be about the whole file";
    let rest = "  \"b\": 2\n}\n";
    for (above, left) in [
        ("{\n  // see the page\n  // of the tool\n", None),
        ("{ // see the page\n", None),
        // only the comment that touches the entry can be about it
        ("{\n  // see the page\n\n  // on a\n", Some("{\n  // see the page\n\n")),
        // and only the first one of the file can be about all of it
        ("// see the page\n{\n  // on a\n", Some("// see the page\n{\n")),
        ("{\n  /* on a */ ", Some("{\n")),
    ] {
        let text = format!("{above}  \"a\": 1,\n{rest}");
        let tree = parse_named("launch.json", &text);
        let mut editor = Editor::new(&tree).unwrap();
        editor.delete(0, &"a".parse().unwrap()).unwrap();
        let done = editor.finish().unwrap();
        assert_eq!(done.text, format!("{}{rest}", left.unwrap_or(above)), "{text}");
        let has_note = done.notes.iter().any(|note| note.message == NOTE);
        assert_eq!(has_note, left.is_none() && above.lines().count() > 1, "{text}");
    }
}

#[test]
fn entries_without_their_brackets_are_not_read_as_yaml() {
    let edit = |edited: &str| {
        let tree = parse_named("a.json", "{\"m\": {\"a\": 1}}\n");
        let mut editor = Editor::new(&tree).unwrap();
        editor.replace(0, &"m".parse().unwrap(), edited)?;
        editor.finish().map(|done| done.text)
    };
    // as YAML, each of them has a text such as "1,"
    for edited in [
        "\"a\": 1,\n\"b\": 2\n",
        "\"a\": 1,\n",
        "\"a\": true ,\n",
        "\"n\": 2,{}\n",
        "1,\n2\n",
    ] {
        let problem = edit(edited).unwrap_err();
        assert!(!problem.hint.is_empty(), "{edited:?}: {problem}");
    }
    for (edited, expected) in [
        ("{\"a\": 1,\n\"b\": 2,}\n", "{\"m\": {\"a\": 1,\n\"b\": 2,}}\n"),
        (
            "a: 1\nb: Hello, you,\n",
            "{\"m\": {\"a\": 1, \"b\": \"Hello, you,\"}}\n",
        ),
        ("a: 1,5\n", "{\"m\": {\"a\": \"1,5\"}}\n"),
    ] {
        assert_eq!(edit(edited).unwrap(), expected);
    }
}

#[test]
fn the_last_entry_leaves_empty_brackets() {
    for (text, path, expected) in [
        ("{\n  \"a\": [\n    1\n  ]\n}\n", "a[0]", "{\n  \"a\": []\n}\n"),
        ("{\r\n  \"a\": 1,\r\n}", "a", "{}"),
        (
            "{\n  // on a\n  \"a\": [ // in a\n  ], // beside a\n}\n",
            "a",
            "{\n  // on a\n}\n",
        ),
        ("{\n  \"a\": [ // in a\n  ], // beside a\n}\n", "a", "{}\n"),
        ("[\n  // first\n\n  1\n]\n", "[0]", "[\n  // first\n\n]\n"),
        // the spaces on one line stay as they are
        ("{ \"a\": 1 }", "a", "{  }"),
    ] {
        let found = delete("x.json", text, &paths(&[path])).unwrap();
        assert_eq!(found, expected, "{text}");
    }
}

#[test]
fn small_texts_change_as_expected() {
    let two = "{\n  \"a\": 1 /* x */ // y\n}\n";
    for (text, path, expected) in [
        ("{}", "a", "{\"a\": 5}"),
        ("{ // c\n}", "a", "{ // c\n  \"a\": 5\n}"),
        (two, "b", "{\n  \"a\": 1, /* x */ // y\n  \"b\": 5\n}\n"),
        ("// top\n[1] // end", "[+]", "// top\n[1, 5] // end"),
        ("{\"a\": // c\r\n 1}", "a", "{\"a\": // c\r\n 5}"),
        ("\u{feff}{/* ä */ \"a\": 1}", "a", "\u{feff}{/* ä */ \"a\": 5}"),
        ("{\"a\": {\"x\": 1 /* in */} /* on */}", "a", "{\"a\": 5 /* on */}"),
    ] {
        assert_eq!(
            set("x.json", text, &paths(&[path]), "5", ReadAs::Yaml).unwrap(),
            expected,
            "{text}"
        );
    }
    // these have no name that says JSON, so a number stays as it was typed
    for name in ["x.yml", ".babelrc", "x.geojson"] {
        for value in ["0644", "0x1F", ".5", "+5", "[0o17, x]"] {
            let set = |old: &str| {
                set(
                    name,
                    &format!("{{\"a\": {old}}}\n"),
                    &paths(&["a"]),
                    value,
                    ReadAs::LikeBefore,
                )
            };
            assert_eq!(set("1").unwrap(), format!("{{\"a\": {value}}}\n"), "{name}");
            assert_eq!(set("\"1\"").unwrap(), format!("{{\"a\": \"{value}\"}}\n"), "{name}");
        }
    }
    let added = "[{op: add, path: /b, value: 0400}, {op: add, path: /c, value: {mode: 0644, 0x10: +1}}]";
    let found = patch("x.yml", "a: 1\n", added).unwrap();
    assert_eq!(found, "a: 1\nb: 0400\nc: {mode: 0644, 0x10: +1}\n");
    let moved = r#"[{"op": "move", "from": "/a", "path": "/b/c"}]"#;
    assert_eq!(
        patch(
            "x.json",
            "{\n  \"a\": /*1\n 2*/ {}, // on a\n  \"b\": {} // on b\n}\n",
            moved
        )
        .unwrap(),
        "{\n  \"b\": {\"c\": {}} // on b\n}\n"
    );
}

#[test]
fn a_comment_stays_beside_its_entry() {
    let add = |path: &str| format!("[{{op: add, path: {path}, value: 5}}]");
    let two = "{\n  /* one */ // two\n  /* 3 */ /* 4 */ \"a\": 1,\n  \"b\": 2\n}\n";
    for (text, change, expected) in [
        ("[1, /* two */ 2]", add("/1"), "[1, 5, /* two */ 2]"),
        ("[\n  // one\n  1\n]\n", add("/0"), "[\n  5,\n  // one\n  1\n]\n"),
        ("[0\n/* one */ , 1]", add("/1"), "[0\n/* one */ , 5, 1]"),
        ("[1 /* one */]", add("/-"), "[1 /* one */, 5]"),
        (
            "{ \"a\": 1, \"b\": 2 /* b */ }",
            add("/c"),
            "{ \"a\": 1, \"b\": 2 /* b */, \"c\": 5 }",
        ),
        ("  [1, 2 // two\n  ]", add("/-"), "  [1, 2, // two\n  5\n  ]"),
        ("  [1, 2, /* two */]", add("/-"), "  [1, 2, /* two */\n  5,]"),
        (
            "{\n  // \"a\": 1,\n  // \"b\": 2\n}\n",
            add("/c"),
            "{\n  // \"a\": 1,\n  // \"b\": 2\n\n  \"c\": 5\n}\n",
        ),
        (
            "{\n  // \"a\": 1,\n\n  \"c\": 5\n}\n",
            "[{op: remove, path: /c}]".into(),
            "{\n  // \"a\": 1,\n\n}\n",
        ),
        (two, "[{op: remove, path: /a}]".into(), "{\n  \"b\": 2\n}\n"),
        ("[0,\n/*x*/ /*y*/ 1,2]", "[{op: remove, path: /1}]".into(), "[0,\n2]"),
        ("[1\n/*x*/ ,2,3]", "[{op: remove, path: /1}]".into(), "[1\n,3]"),
    ] {
        assert_eq!(patch("x.jsonc", text, &change).unwrap(), expected, "{text}");
    }
    let text = "{\n  \"z\": {\n    // b\n    \"b\": 1\n  },\n  \"k\": {\n    \"x\": 1\n  }\n}\n";
    let expected = "{\n  \"k\": {\n    \"x\": 1,\n    \"a\": {\n      // b\n      \"b\": 1\n    }\n  }\n}\n";
    let moved = "[{op: move, from: /z, path: /k/a}]";
    assert_eq!(patch("x.jsonc", text, moved).unwrap(), expected);
    let [text, expected] = [text, expected].map(|text| text.replace("  ", "\t"));
    assert_eq!(patch("x.jsonc", &text, moved).unwrap(), expected);
}

fn edit(name: &str, text: &str, path: &str, edited: &str) -> Result<ymlio_core::Changed> {
    let tree = parse_named(name, text).valid()?;
    let mut editor = Editor::new(&tree)?;
    editor.replace(0, &path.parse().unwrap(), edited)?;
    editor.finish()
}

#[test]
fn an_edited_value_is_read_as_the_file() {
    for (name, text, path, edited, expected) in [
        (
            "x.json5",
            "{a: {b: 1}}",
            "a",
            "{b: 0x1F, c: 'x'}",
            "{a: {b: 0x1F, c: 'x'}}",
        ),
        ("x.json5", "{a: 1}", "a", "hello", "{a: \"hello\"}"),
        ("x.json5", "{a: 1}", "a", "0xg", "{a: \"0xg\"}"),
        (
            "x.json5",
            "{\n  a: 'https://a.b'\n}",
            "a",
            "'https://b.c' // why",
            "{\n  a: 'https://b.c' // why\n}",
        ),
        ("x.json", "", "", "// c\n", "// c\n"),
        ("x.json", "// c\n", "", "a: 1\n", "{\"a\": 1}\n"),
        // no JSON5 is in the file yet
        ("x.json5", "{\n  \"a\": 1\n}", "", "{\n  a: 1\n}", "{\n  a: 1\n}"),
        (
            "x.json",
            "{\"a\": {\n\"x\": 1}}",
            "a",
            "k: v\nl: [1]\n",
            "{\"a\": {\"k\": \"v\", \"l\": [1]}}",
        ),
        (
            "x.json",
            "{\n  \"a\": 1\n}",
            "a",
            "{\n  // c\n  \"b\": 1\n}",
            "{\n  \"a\": {\n    // c\n    \"b\": 1\n  }\n}",
        ),
    ] {
        assert_eq!(edit(name, text, path, edited).unwrap().text, expected, "{edited}");
    }
    for (name, edited, message) in [
        ("x.json5", "{b:2}", "a space is needed behind the colon"),
        ("x.json5", "{b: NaN}", "this number cannot be read here"),
        ("x.json5", "-0xF", "this number cannot be read here"),
        ("x.json5", "0XFF", "this number cannot be read here"),
        ("x.json", "// only this", "there is no value in the text"),
        ("x.json", "\"abc", "this quote is not closed on its line"),
        ("x.json", "{\n\"b\": 1,\n\"c\": x\n}", "a text needs double quotes"),
        ("x.jsonc", "{\n\"b\": 1,\nc: 2\n}", "only JSON5 allows"),
    ] {
        let problem = edit(name, "{\n  \"z\": 0,\n  \"a\": {\n    \"b\": 1\n  }\n}", "a", edited).unwrap_err();
        assert!(problem.message.contains(message), "{edited}: {problem}");
        // the line is one of the edited text
        let line = problem.place.map_or(1, |place| place.line);
        assert_eq!(line, edited.lines().count().max(2) - 1, "{edited}: {problem}");
    }
}

#[test]
fn a_note_tells_what_is_new_in_the_file() {
    let notes = |changed: ymlio_core::Changed| -> String { changed.notes.iter().map(ToString::to_string).collect() };
    let new = "{\"a\": 1 /* c */}";
    for (name, text, has_note) in [
        ("x.json", "{\"a\": 1}", true),
        ("package.json", "{\"a\": 1}", true),
        ("x.json", "{\"a\": 1} // c", false),
        ("tsconfig.json", "{\"a\": 1}", false),
        ("x.jsonc", "{\"a\": 1}", false),
    ] {
        let found = notes(edit(name, text, "", new).unwrap());
        assert_eq!(
            found.contains("the first comment in the file"),
            has_note,
            "{name}: {found}"
        );
    }
    let set = |path: &str, value: &str| {
        let tree = parse_named("x.json", "{\"a\": 1}");
        let mut editor = Editor::new(&tree).unwrap();
        let options = SetOptions {
            read_as: ReadAs::LikeBefore,
            creates_path: true,
        };
        editor.set(0, &path.parse().unwrap(), value, options).unwrap();
        editor.finish().unwrap()
    };
    let two = "0644 is written as the number 644, because JSON has no 0644, and 1 more in the same way";
    let has_note = |changed: ymlio_core::Changed| notes(changed).ends_with(two);
    assert!(has_note(set("a", "[0644, 1, {b: .5}]")));
    assert!(has_note(edit("x.json", "{\"a\": 1}", "a", "[0644, 0x1]").unwrap()));
    let tree = parse_named("x.json", "{\"a\": 1}");
    let mut editor = Editor::new(&tree).unwrap();
    editor
        .patch(0, "[{op: replace, path: /a, value: [0644, 0x1]}]")
        .unwrap();
    assert!(has_note(editor.finish().unwrap()));
    let merge = notes(set("<<", "2"));
    assert!(merge.ends_with("because JSON has no merge keys"), "{merge}");
    for (value, written) in [
        ("01234", "1234"),
        ("0x1F", "31"),
        ("+1.50", "1.50"),
        (".12345678901234567890", "0.12345678901234567890"),
    ] {
        let done = set("a", value);
        assert_eq!(done.text, format!("{{\"a\": {written}}}"));
        assert!(
            notes(done).contains(&format!("{value} is written as the number {written}")),
            "{value}"
        );
    }
}

/// The text of a value from such a file is JSON with comments too.
#[test]
fn an_edited_part_keeps_its_comments() {
    let tree = parse_named("a.jsonc", SETTINGS);
    let path: Path = "compilerOptions".parse().unwrap();
    let part = tree.edit_text(0, &path).unwrap();
    assert!(
        part.starts_with("{\n  \"target\": \"es5\", // old browsers\n"),
        "{part}"
    );
    let mut editor = Editor::new(&tree).unwrap();
    editor
        .replace(0, &path, &part.replace("es5\", // old", "es6\", // new"))
        .unwrap();
    let expected = SETTINGS.replace("es5\", // old", "es6\", // new");
    assert_eq!(editor.finish().unwrap().text, expected);
}

#[test]
fn the_name_and_the_text_decide_what_is_json() {
    let words = "[\"a\", //cdn/x\n]";
    for (name, text, is_json) in [
        ("x.json", "{\"a\": 1}", true),
        ("X.JSON", "{\"a\": 1 // c\n}", true),
        ("x.json", "// c\n42\n", true),
        ("x.json", "// c\n", true),
        ("x.json", "", true),
        ("x.json", "12\n", true),
        ("x.jsonc", "\"x\"", true),
        ("x.json5", "'x'", true),
        ("x.json", "'x'", false),
        ("x.json", "hello", false),
        ("x", "null", false),
        ("a/tsconfig.json", "// c\n{\"a\": 1,}", true),
        ("x.code-workspace", words, true),
        (".babelrc", "{ // c\n \"a\": 1}", true),
        ("standard input", "/* c */ {a: 1}", true),
        // these can be meant as YAML
        ("x", words, false),
        ("x", "{ignore: [/**/]}", false),
        ("x", "{ignore: [/*/, /*/]}", false),
        ("x", "{\"a\": 1}", false),
        ("x.json", "{url: http://a.b/c, all: /*}", false),
        ("x.json", "{url: //a.b/c, d: 1}", false),
        ("x.json", "{url: http://a.b/c } # x", false),
        ("x.json", "{a: see http://a.b}", false),
        ("x.json", "{\"a\": 1} # c", false),
        ("x.json", "a: 1 // c\n", false),
        ("x.json", "{'a': 1}", false),
        ("x.json", "{\"a\": {{ x }}, \"b\": 1 }", false),
        (
            "x",
            "{{/* note */}}\n{{- range $i, $e := .l }}\n{\n  \"a\": 1\n}\n{{- end }}\n",
            false,
        ),
        ("x.yml", "[\"a\", // b\n\"c\"]", false),
        ("x.yaml.j2", "[\"a\", // b\n\"c\"]", false),
    ] {
        let tree = parse_named(name, text);
        assert_eq!((tree.is_json(), tree.problems()), (is_json, &[][..]), "{name}: {text}");
    }
    // only the name says that this is broken JSON and not a list with one long text
    let missing_comma = "[1 // c\n 2]";
    assert!(!parse_named("x.json", missing_comma).problems().is_empty());
    assert!(parse_named("x.yml", missing_comma).problems().is_empty());
}

#[test]
fn simple_json5_is_read_and_the_rest_stops() {
    let text = "{ // c\n  name: 'x', $b: [0xFF, +1, .5, 5.,],\n}";
    let found = set("x.json5", text, &paths(&["name"]), "it's", ReadAs::LikeBefore).unwrap();
    assert_eq!(found, text.replace("'x'", "\"it's\""));
    let found = set("x.json5", text, &paths(&["c"]), "d", ReadAs::LikeBefore).unwrap();
    assert_eq!(found, text.replace(".,],", ".,], \"c\": \"d\","));
    for text in [
        "{a: 'it\\'s'}",
        "{a: 'one\\\ntwo'}",
        "{a: Infinity}",
        "{a: -0xF}",
        "{a: 010}",
        "{a: hello}",
        "{a: \"\\x41\"}",
        "{a: &x 1}",
        "{port: 8080/*c*/, host:'x'}",
        "{null: 1}",
        "{a: 1, // c\u{2028} b: 2,\n z: 3}",
        "[a: 1]",
        "{a}",
        "{a: }",
    ] {
        let problem = parse_named("x.json5", text).valid().unwrap_err();
        assert!(problem.place.is_some() && !problem.hint.is_empty(), "{text}: {problem}");
        assert!(!problem.message.contains("hello"), "{problem}");
    }
}

/// A comma can stand below the comment of the next entry, or behind the bracket that follows.
#[test]
fn commas_and_brackets_in_odd_places_stay_right() {
    let text = "{\n  \"a\": 1\n  // about b\n  , \"b\": 2\n}\n";
    let found = delete("x.jsonc", text, &paths(&["a"])).unwrap();
    assert_eq!(found, "{\n  // about b\n  \"b\": 2\n}\n");
    let text = "{\n  \"a\": 1\n  ,\n  // on b\n  \"b\": 2\n}\n";
    let found = delete("x.jsonc", text, &paths(&["b"])).unwrap();
    assert_eq!(found, "{\n  \"a\": 1\n}\n");
    let found = delete("x.jsonc", "[{\"n\": 1\n//\n,}]", &paths(&["[0].n"])).unwrap();
    assert_eq!(found, "[{\n//\n}]");
    let text = "{\n  \"a\": [1]} // c";
    let found = set("x.jsonc", text, &paths(&["b"]), "1", ReadAs::Yaml).unwrap();
    assert_eq!(found, "{\n  \"a\": [1],\n  \"b\": 1} // c");
}

/// The value is typed by a person and is YAML, so it has no comments with slashes.
#[test]
fn slashes_in_a_new_value_are_text() {
    for (value, expected) in [
        ("[/*/, /*/]", "[\"/*/\", \"/*/\"]"),
        ("[/**/]", "[\"/**/\"]"),
        ("dist/* // all", "\"dist/* // all\""),
        ("see http://x.y // old", "\"see http://x.y // old\""),
    ] {
        let found = set("x.json", "{\"a\": 1}", &paths(&["b"]), value, ReadAs::LikeBefore).unwrap();
        assert_eq!(found, format!("{{\"a\": 1, \"b\": {expected}}}"));
    }
    // YAML would take these comments for a part of a key
    for value in ["/* c */ {\"a\": 1}", "[a, // c\n b]", "{x: y, /* c */ z: 1}"] {
        let problem = set("x.json", "{\"a\": 1}", &paths(&["a"]), value, ReadAs::LikeBefore).unwrap_err();
        assert_eq!(problem.message, "the new value has comments", "{value}");
    }
    for value in ["{b:2}", "{b: NaN}", "[-0x10]", "{b: 'a\\nb'}"] {
        let problem = set("x.json5", "{a: 1}", &paths(&["a"]), value, ReadAs::LikeBefore).unwrap_err();
        assert_eq!(problem.code, "unclear-json5", "{value}");
    }
    let found = set("x.json5", "{a: 1}", &paths(&["a"]), "[b, 0x1F]", ReadAs::LikeBefore).unwrap();
    assert_eq!(found, "{a: [\"b\", 31]}");
    for value in ["{\"x\": 1, /* c */ \"y\": 2}", "[1, // one\n 2]"] {
        let problem = set("x.jsonc", SETTINGS, &paths(&["include"]), value, ReadAs::Yaml).unwrap_err();
        assert_eq!(problem.message, "the new value has comments", "{value}");
        let operation = format!("[{{\"op\": \"add\", \"path\": \"/a\", \"value\": {value}}}]");
        let found = patch("x.json", "{}", &operation).unwrap();
        assert!(!found.contains("//") && !found.contains("/*"), "{found}");
    }
    for (value, expected) in [("'2.0'", "2.0"), ("\"\\x41\"", "A")] {
        let found = set("x.json", "{\"a\": \"1\"}", &paths(&["a"]), value, ReadAs::LikeBefore).unwrap();
        assert_eq!(found, format!("{{\"a\": \"{expected}\"}}"));
    }
    let problem = set("x.json", "{\"a\": 1}", &paths(&["a"]), "**/*.js", ReadAs::LikeBefore).unwrap_err();
    assert_eq!(problem.code, "unknown-alias");
}

/// It was read again for each comment.
#[test]
fn an_entry_below_many_comments_is_deleted_fast() {
    let comments = "  # some words about the entry that follows here, long enough\n".repeat(20_000);
    let text = format!("k: {{\n  a: 1,\n{comments}  z: 1,\n  b: 2\n  }}\n");
    let start = std::time::Instant::now();
    let found = delete("x.yml", &text, &paths(&["k.z"])).unwrap();
    assert_eq!(found, "k: {\n  a: 1,\n  b: 2\n  }\n");
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

#[test]
fn many_comments_on_one_line_are_read_fast() {
    let entry = |number: usize| format!("\"k{number}\": 0, /*c*/ ");
    let text = format!("{{{}}}", (0..20_000).map(entry).collect::<String>());
    let start = std::time::Instant::now();
    let with_exception = format!("// ymlio: ignore syntax\n{text}");
    assert!(lint_as(with_exception.as_bytes(), Json::WithComments, &[]).is_ok());
    let found = set("x.jsonc", &text, &paths(&["k5"]), "1", ReadAs::Yaml).unwrap();
    assert_eq!(found, text.replace("\"k5\": 0", "\"k5\": 1"));
    assert!(start.elapsed().as_secs() < 15, "{:?}", start.elapsed());
}

#[test]
fn plain_json_stays_plain_json() {
    for value in ["&x 1", "!!str 1", ".inf", ".nan", "*x"] {
        let problem = set("x.json", "{\"a\": 1}", &paths(&["b"]), value, ReadAs::Yaml);
        assert!(problem.is_err(), "{value}: {problem:?}");
    }
    let found = set(
        "x.json",
        "{\"a\": 1}",
        &paths(&["b"]),
        "[0x1F, 010, .5, 1e5, ~]",
        ReadAs::Yaml,
    )
    .unwrap();
    assert_eq!(found, "{\"a\": 1, \"b\": [31, 10, 0.5, 1e5, null]}");
}

#[test]
fn a_mistake_has_its_line_and_the_way_on() {
    for (text, place, message, repaired) in [
        (
            "{\n\"a\": 1 // c\n\"b\": 2}",
            (3, 1),
            "a comma is missing before this",
            "{\n\"a\": 1, // c\n\"b\": 2}",
        ),
        (
            "[\"a\"\n\"b\"]",
            (2, 1),
            "a comma is missing before this",
            "[\"a\",\n\"b\"]",
        ),
        (
            "{\"a\": 1,, \"b\": 2}",
            (1, 9),
            "there is nothing before this comma",
            "{\"a\": 1, \"b\": 2}",
        ),
        (
            "{\n\"a\": \"x,\n\"b\": 2}",
            (2, 6),
            "this quote is not closed on its line",
            "{\n\"a\": \"x\",\n\"b\": 2}",
        ),
        (
            "{\n\"a: 1,\n\"b\": 2}",
            (2, 1),
            "this quote is not closed on its line",
            "{\n\"a\": 1,\n\"b\": 2}",
        ),
        (
            "{\"a\": [1, \"x]}",
            (1, 11),
            "this quote is not closed on its line",
            "{\"a\": [1, \"x\"]}",
        ),
        (
            "{ // c\na\": \"x\",\n\"b\": 2}",
            (2, 7),
            "this quote is not closed on its line",
            "{ // c\n\"a\": \"x\",\n\"b\": 2}",
        ),
        ("{ // ä\n/* x\n\"a\": 1}", (2, 1), "the /* is never closed", ""),
        (
            "{/* ä */ \"a\" 1}",
            (1, 14),
            "a colon is missing before this",
            "{/* ä */ \"a\": 1}",
        ),
        (
            "{\"id\": 1}\n{\"password\":\n2}",
            (2, 1),
            "there is more text behind the last bracket",
            "",
        ),
        (
            "{\"a\": [1}",
            (1, 9),
            "} closes nothing, the open bracket is [",
            "{\"a\": [1]}",
        ),
        ("{\"a\": 1", (1, 1), "the { is never closed", "{\"a\": 1}"),
        (
            "{\n\"a\": 1 // c\n",
            (1, 1),
            "the { is never closed",
            "{\n\"a\": 1\n} // c\n",
        ),
        (
            "  \"a\": 1,\n  \"b\": 2\n}",
            (1, 1),
            "the { at the start is missing",
            "{\n  \"a\": 1,\n  \"b\": 2\n}",
        ),
        (
            "[1\n2, 3 // c\n]",
            (2, 1),
            "a comma is missing before this",
            "[1,\n2, 3 // c\n]",
        ),
        (
            "[ // c\n  *\"\n]",
            (2, 4),
            "this quote is not closed on its line",
            "[ // c\n  \"*\"\n]",
        ),
        (
            "{ // c\n\"a\": \"x, // c\n\"b\": 2}",
            (2, 6),
            "this quote is not closed on its line",
            "{ // c\n\"a\": \"x\", // c\n\"b\": 2}",
        ),
        (
            "{\"a:\"x\",\"url\":\"https://b.c\"}",
            (1, 6),
            "a colon is missing before this",
            "{\"a\":\"x\",\"url\":\"https://b.c\"}",
        ),
        (
            "[\n\"http://a.b\"\"\n]",
            (2, 13),
            "this quote is not closed on its line",
            "[\n\"http://a.b\"\n]",
        ),
        (
            "{\"a\": \"x // y\n}",
            (1, 7),
            "this quote is not closed on its line",
            "{\"a\": \"x // y\"\n}",
        ),
        (
            "{\"z\": \"4\", \"a: \"https://b.c\", \"x\": 1}",
            (1, 17),
            "a colon is missing before this",
            "{\"z\": \"4\", \"a\": \"https://b.c\", \"x\": 1}",
        ),
        (
            "\u{feff}\"a\": 1,\n\"b\": 2\n}",
            (1, 1),
            "the { at the start is missing",
            "\u{feff}{\"a\": 1,\n\"b\": 2\n}",
        ),
        ("{\"a\": 01} // c", (1, 7), "JSON writes this number in another way", ""),
        (
            "{\"a\": \"x\u{1}y\"}",
            (1, 9),
            "the character U+0001 is not allowed in JSON",
            "{\"a\": \"xy\"}",
        ),
        (
            "{\"a\": \"\\ud83d\"}",
            (1, 8),
            "this escape is wrong or only one half of a character",
            "",
        ),
        (
            "{\"a\": {{ x }}, // c\n\"b\": 1}",
            (1, 7),
            "{{ }} has no meaning in JSON",
            "",
        ),
    ] {
        let tree = parse_named("x.json", text);
        let problem = tree
            .problems()
            .first()
            .unwrap_or_else(|| panic!("nothing is wrong with {text}"));
        let found = problem.place.unwrap();
        assert_eq!(
            ((found.line, found.column), problem.message.as_str()),
            (place, message),
            "{text}"
        );
        // the others are only consequences
        assert_eq!(tree.problems().len(), 1, "{text}");
        let repairs = tree.repairs();
        assert_eq!(repairs.first().map_or("", |repair| &repair.text), repaired, "{text}");
    }
}

#[test]
fn lint_knows_json() {
    let rules = |name: &str, text: &str| -> Vec<String> {
        let report = lint_as(text.as_bytes(), Json::of_name(name), &[]).unwrap();
        let show = |finding: &ymlio_core::lint::Finding| {
            format!("{}:{} {}", finding.place.line, finding.place.column, finding.rule)
        };
        report.findings.iter().map(show).collect()
    };
    let none: [&str; 0] = [];
    assert_eq!(rules("tsconfig.json", SETTINGS), none);
    assert_eq!(
        rules("package.json", "{\"a\": [1, 2,], }"),
        ["1:12 extra-comma", "1:14 extra-comma"]
    );
    for name in ["tsconfig.build.json", ".vscode/settings.json", "x.jsonc", "x.json5"] {
        assert_eq!(rules(name, "{\"a\": [1, 2,], }"), none, "{name}");
    }
    assert_eq!(rules("x.json", "{ // c\n\"a\": 1,\n\"a\": 2}"), ["3:1 duplicate-key"]);
    let commented = "{ // c\n\"a\": 1, /* d */\n}";
    for name in ["package.json", "web/package-lock.json", "composer.json"] {
        let found = rules(name, commented);
        assert_eq!(
            found,
            ["1:3 comment-in-json", "2:7 extra-comma", "2:9 comment-in-json"],
            "{name}"
        );
    }
    assert_eq!(rules("openapi.json", commented), none);
    let allowed = "{ // c\n\"a\": 1,\n\"a\": 2 // ymlio: ignore duplicate-key\n}";
    assert_eq!(rules("x.json", allowed), none);
    assert_eq!(
        rules("x.json", "{\"id\": 9007199254740993, \"b\": 9007199254740992}"),
        ["1:8 rounded-number"]
    );
    // only programs with YAML 1.1 have a problem with these
    assert_eq!(rules("x.json", "[1e5, \"no\"]"), none);
    // for programs with JSON too, this one is infinite or a mistake
    assert_eq!(rules("x.json", "[1e5, 1e999]"), ["1:7 number-or-text"]);
    for text in [
        "{'a': 1}",
        "{\"a\": tru}",
        "{\"a\" }",
        "[1 2]",
        "{\"a\": 1} # c",
        "{\"a\": 0x1F}",
        "a: 1\n",
    ] {
        assert!(
            rules("x.json", text).iter().any(|rule| rule.ends_with(" syntax")),
            "{text}"
        );
    }
    assert_eq!(rules("x.yml", "{\"a\": 1 // c\n}"), none);
    let twice = |comment: &str| format!("{{\n  \"a\": 1,\n  {comment} \"a\": 2\n}}\n");
    for comment in [
        "/* ymlio: ignore duplicate-key */",
        "// ymlio: ignore duplicate-key # old\n",
        "/* ymlio: ignore duplicate-key\n     for the old reader */\n",
        "/*\n   * ymlio: ignore duplicate-key\n   */\n",
    ] {
        assert_eq!(rules("x.jsonc", &twice(comment)), none, "{comment}");
    }
    let behind = "{\n  \"a\": 1,\n  \"a\": 2 /* ymlio: ignore duplicate-key\n     why */\n}\n";
    assert_eq!(rules("x.jsonc", behind), none);
    let above = twice("/* ymlio: ignore duplicate-key */ \"b\": 2,\n ");
    assert_eq!(rules("x.jsonc", &above), ["4:3 duplicate-key"]);
    for text in ["", "// c\n"] {
        assert_eq!(rules("x.json", text), none);
    }
    for text in [
        "{\n  \"u\": http://{{ x }}\n}\n",
        "{\n  {{/* c */}}\n  \"b\": 1\n}\n",
        "{\n  \"b\": {{ b }} // c\n}\n",
    ] {
        let report = lint_as(text.as_bytes(), Json::Expected, &[]).unwrap();
        assert!(report.template.is_some() && report.findings.is_empty(), "{text}");
    }
    let problem = parse_named("x.log", "{ // c\n\"a\": 1\n\"b\": 2}").valid().unwrap_err();
    assert_eq!(problem.message, "a comma is missing before this");
    assert_eq!(rules("x.jsonl", "{\"a\": 1}\n\n[2]\n"), none);
    assert_eq!(rules("x.jsonl", "[1]\n[2,]\n"), ["2:3 extra-comma"]);
    for (name, text) in [
        ("x.jsonl", "{\n\"a\": 1\n}\n"),
        ("x.jsonl", "a: 1\n"),
        ("x.json5", "a: 1\n"),
        ("x.json", "[1]\n[2]\n"),
    ] {
        let found = rules(name, text);
        assert!(found.iter().any(|rule| rule.ends_with(" syntax")), "{name}: {text}");
    }
}

const EVENTS: &str =
    "{\"level\": \"info\", \"msg\": \"start\"}\n{\"level\":\"error\",\"code\":[1,2]}\n\n[3]\n\"x # y\"\n";

#[test]
fn each_line_of_a_jsonl_file_is_a_document() {
    for name in ["x.jsonl", "a/x.NDJSON"] {
        let tree = parse_named(name, EVENTS).valid().unwrap();
        assert!(tree.is_json() && tree.is_json_lines());
        let raw = |root| tree.raw(tree.node(root).span);
        let roots: Vec<&str> = tree
            .documents()
            .iter()
            .map(|document| raw(document.root.unwrap()))
            .collect();
        let lines: Vec<&str> = EVENTS.lines().filter(|line| !line.is_empty()).collect();
        assert_eq!(roots, lines);
    }
    for (document, path, value, old, new) in [
        (0, "level", "it's", "\"info\"", "\"it's\""),
        (1, "code[+]", "0x1F", "[1,2]", "[1,2, 31]"),
        (1, "new", "a: [x, 1]", "[1,2]", "[1,2], \"new\": {\"a\": [\"x\", 1]}"),
        (0, "msg", "{\n  \"a\": 1\n}", "\"start\"", "{\"a\": 1}"),
        (2, "[0]", "4", "[3]", "[4]"),
        (3, "", "\"z\"", "\"x # y\"", "\"z\""),
    ] {
        let place = (document, path.parse().unwrap());
        let found = set("x.jsonl", EVENTS, &[place], value, ReadAs::Yaml).unwrap();
        assert_eq!(found, EVENTS.replace(old, new), "{path}");
    }
    let places = [(1, "code".parse().unwrap()), (0, "level".parse().unwrap())];
    assert_eq!(
        delete("x.jsonl", EVENTS, &places).unwrap(),
        "{\"msg\": \"start\"}\n{\"level\":\"error\"}\n\n[3]\n\"x # y\"\n"
    );
    let windows = EVENTS.replace('\n', "\r\n");
    let place = (1, "level".parse().unwrap());
    let found = set("x.jsonl", &windows, &[place], "a", ReadAs::LikeBefore).unwrap();
    assert_eq!(found, windows.replace("error", "a"));
}

#[test]
fn an_edited_value_goes_back_on_its_line() {
    let tree = parse_named("x.jsonl", EVENTS).valid().unwrap();
    let edit = |edited: &str| {
        let mut editor = Editor::new(&tree)?;
        editor.replace(0, &Path::default(), edited)?;
        editor.finish()
    };
    let done = edit("{\n  \"level\": \"info\",\n  \"list\": [\n    1\n  ]\n}\n").unwrap();
    let first = EVENTS.lines().next().unwrap();
    let new = "{\"level\": \"info\", \"list\": [1]}";
    assert_eq!(done.text, EVENTS.replace(first, new));
    let has_agreed = *done.proof.second_opinion() == ymlio_core::second_opinion::SecondOpinion::Agrees;
    assert_eq!(has_agreed, cfg!(feature = "second-opinion"));
    let problem = edit("{\n  \"a\": 1 // c\n}").unwrap_err();
    assert!(problem.message.contains("has no comments"), "{problem}");
    for edited in ["{\"a\": /* c */ 1}", "{\"a\": 1} // c", "{\"a\": 1}\n{\"b\": 2}"] {
        assert!(edit(edited).is_err(), "{edited}");
    }
}

#[test]
fn a_mistake_in_a_jsonl_file_has_its_line() {
    for (text, line, message) in [
        (
            "{\"a\": 1}\n{\"b\": 2\n{\"c\": 3}\n",
            2,
            "the { is not closed on its line",
        ),
        (
            "{\"a\": 1}\n{\"b\": 2} {\"c\": 3}\n",
            2,
            "more text behind the last bracket",
        ),
        ("{\"a\": 1}\n// c\n{\"b\": 2}\n", 2, "has no comments"),
        ("{\"a\": 1}\n{\"b\": 2} /* c */\n", 2, "has no comments"),
        ("[1]\n{'b': 2}\n", 2, "only JSON5 allows"),
        ("[1]\n[\"b]\n[\"c\"]\n", 2, "this quote is not closed"),
        ("[1]\n[1 2]\n", 2, "a text needs double quotes"),
        ("[1]\n[&a 1]\n", 2, "anchors and aliases"),
        ("[1]\n%A\n", 2, "no meaning in JSON"),
        ("[1]\n\u{feff}[2]\n", 2, "U+FEFF"),
        (
            "{\n  \"a\": 1\n}\n{\n  \"a\": 2\n}\n",
            1,
            "the { is not closed on its line",
        ),
    ] {
        let problem = parse_named("x.jsonl", text).valid().unwrap_err();
        assert!(problem.message.contains(message), "{text}: {problem}");
        assert_eq!(problem.place.unwrap().line, line, "{text}: {problem}");
    }
    let many = "[1\n".repeat(50);
    let tree = parse_named("x.jsonl", &many);
    assert_eq!((tree.problems().len(), tree.is_covered()), (20, true));
    let tree = parse_named("x.jsonl", "{\"a\": 1}\n{\"b\": 1 \"c\": [2]}\n{\"d\": \"e}\n");
    let repair = &tree.repairs()[0];
    assert_eq!(repair.text, "{\"a\": 1}\n{\"b\": 1, \"c\": [2]}\n{\"d\": \"e\"}\n");
}

/// These could be read before there were lines, or by no version.
#[test]
fn other_texts_are_read_as_before() {
    for text in [
        "{\n  \"a\": 1\n}\n",
        "{a: 1}\n",
        "# c\na: 1\n",
        "{\"a\": 1}\n---\n{\"a\": 2}\n",
    ] {
        let tree = parse_named("x.jsonl", text).valid().unwrap();
        assert!(!tree.is_json_lines(), "{text}");
        let found = set("x.jsonl", text, &[(0, "a".parse().unwrap())], "3", ReadAs::LikeBefore).unwrap();
        assert_eq!(found, text.replacen('1', "3", 1));
    }
    for name in ["", "x.log", "x.json", "x.jsonl.txt"] {
        let tree = parse_named(name, "\n{\"a\": 1}\n{\"a\": 2}\n").valid().unwrap();
        assert_eq!((tree.is_json_lines(), tree.documents().len()), (true, 2), "{name}");
    }
    for (name, text) in [
        ("x.yml", "{\"a\": 1}\n{\"a\": 2}\n"),
        ("x.log", "{\"a\": 1}\n{\"a\": 2\n"),
        ("x.json", "{\"a\": 1}\n{\"a\": 2} // c\n"),
        ("x.jsonc", "{\"a\": 1}\n{\"a\": 2}\n"),
        ("package.json", "{\"a\": 1}\n{\"a\": 2}\n"),
        ("x.json", "{\"a\": tru // see #1\n}"),
    ] {
        assert!(!parse_named(name, text).problems().is_empty(), "{name}: {text}");
    }
    let yaml = "{\"src\": /lib/*, \"b\": 2} # c\n";
    let found = set("x.json", yaml, &[(0, "b".parse().unwrap())], "3", ReadAs::LikeBefore).unwrap();
    assert_eq!(found, yaml.replace('2', "3"));
}

#[test]
fn many_lines_change_fast() {
    let line = |number: usize| format!("{{\"n\": {number}, \"level\": \"info\", \"more\": {{\"a\": [1, 2]}}}}\r\n");
    let text: String = (0..2000).map(line).collect();
    let start = std::time::Instant::now();
    for (path, new) in [("level", "\"x\""), ("more.a[1]", "2]")] {
        let places: Vec<(usize, Path)> = (0..2000).map(|line| (line, path.parse().unwrap())).collect();
        let found = set("x.jsonl", &text, &places, "x", ReadAs::Text).unwrap();
        let old = if path == "level" { "\"info\"" } else { "2]" };
        assert_eq!(found, text.replace(old, &new.replace('2', "\"x\"")));
    }
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}

#[test]
fn a_merge_conflict_gets_both_versions() {
    let marked =
        |one: &str, two: &str| format!("<<<<<<< HEAD\n{one}||||||| base\n{one}{two}=======\n{two}>>>>>>> other\n");
    for (name, before, one, two, behind) in [
        (
            "x.json",
            "{ // c\n",
            "  \"a\": 1,\n",
            "  \"a\": 2,\n",
            "  \"b\": 3\n}\n",
        ),
        (
            "x.jsonl",
            "{\"a\": 1}\n",
            "{\"a\": 2}\n",
            "{\"a\": 3}\n{\"a\": 4}\n",
            "{\"a\": 5}\n",
        ),
    ] {
        let text = format!("{before}{}{behind}", marked(one, two));
        let tree = parse_named(name, &text);
        let problem = &tree.problems()[0];
        assert_eq!(
            (problem.code, problem.place.unwrap().line),
            ("merge-conflict", 2),
            "{name}"
        );
        let repairs: Vec<String> = tree.repairs().into_iter().map(|repair| repair.text).collect();
        assert_eq!(
            repairs,
            [one, two].map(|version| format!("{before}{version}{behind}")),
            "{name}"
        );
    }
    // no version is JSON
    let text = format!("{{\n{}}}\n", marked("  1\n", "  \"a\"\n"));
    assert!(parse_named("x.json", &text).repairs().is_empty());
}

struct Maker {
    numbers: Numbers,
    newline: &'static str,
    has_comments: bool,
    is_on_one_line: bool,
    /// Each comment has its own number.
    count: usize,
}

impl Maker {
    fn comment(&mut self, chance: usize, ends_line: bool) -> String {
        if !self.has_comments || !self.numbers.is_one_in(chance) {
            return String::new();
        }
        self.count += 1;
        let words = self
            .numbers
            .pick(&["ä", "\"q\" {", "a, b: [", "it's", "# x", "\\", "// y"]);
        let number = self.count;
        match self.numbers.below(5) {
            0 | 1 if ends_line => format!("// {words} {number}"),
            2 => format!("/* {words}{}   more {number} */", self.newline),
            _ => format!("/* {words} {number} */"),
        }
    }

    fn value(&mut self, depth: usize, margin: &str) -> String {
        if depth == 0 || self.numbers.is_one_in(3) {
            let words = [
                "1",
                "-0.5",
                "1e5",
                "true",
                "null",
                "\"x\"",
                "\"a // b\"",
                "\"/*c*/\"",
                "\"\"",
                "\"\\\"q\\\\\"",
                "\"1.50\"",
            ];
            return self.numbers.pick(&words).into();
        }
        let is_map = self.numbers.below(3) > 0;
        let is_long = !self.is_on_one_line && self.numbers.below(3) > 0;
        let (open, close) = if is_map { ('{', '}') } else { ('[', ']') };
        let inner = if is_long {
            format!("{margin}  ")
        } else {
            margin.to_string()
        };
        let mut text = String::from(open);
        let count = self.numbers.below(5);
        for number in 0..count {
            if is_long {
                text += self.newline;
                let above = self.comment(4, true);
                if !above.is_empty() {
                    text += &format!("{inner}{above}{}", self.newline);
                }
                text += &inner;
            }
            text += &self.comment(8, false);
            if is_map {
                let key = self.numbers.pick(&["k", "a b", "x.y", "ü"]);
                text += &format!(
                    "\"{key}{number}\"{}:{}",
                    self.comment(12, false),
                    self.comment(12, false)
                );
            }
            text += &self.value(depth - 1, &inner);
            text += &self.comment(8, false);
            if number + 1 < count || self.has_comments && self.numbers.is_one_in(3) {
                text += ",";
            }
            if is_long {
                text += " ";
                text += &self.comment(4, true);
            }
        }
        if is_long {
            text += self.newline;
            text += margin;
        }
        text.push(close);
        text
    }
}

/// The way to every value, as keys and numbers.
fn ways(value: &Value) -> Vec<Vec<usize>> {
    let below: Vec<&Value> = match value {
        Value::List(items) => items.iter().collect(),
        Value::Map(entries) => entries.iter().map(|(_, value)| value).collect(),
        _ => Vec::new(),
    };
    let mut found = Vec::new();
    for (number, value) in below.into_iter().enumerate() {
        found.push(vec![number]);
        found.extend(ways(value).into_iter().map(|way| [vec![number], way].concat()));
    }
    found
}

fn child(value: &mut Value, number: usize) -> &mut Value {
    match value {
        Value::List(items) => &mut items[number],
        Value::Map(entries) => &mut entries[number].1,
        _ => panic!("no way leads into a word"),
    }
}

fn path_of(value: &Value, way: &[usize]) -> Path {
    let mut pointer = String::new();
    let mut here = value.clone();
    for number in way {
        match &here {
            Value::Map(entries) => pointer += &format!("/{}", entries[*number].0),
            _ => pointer += &format!("/{number}"),
        }
        here = child(&mut here, *number).clone();
    }
    pointer.parse().unwrap()
}

/// Every comment that is left is an old one, and at most those of the changed entries are gone.
fn check(before: &Document, text: &str, expected: &Value, what: &str) -> Document {
    let after = jsonc::read(text).unwrap_or_else(|| panic!("this is not JSON any more: {what}\n{text}"));
    assert_eq!(after.value, *expected, "{what}\n{text}");
    assert!(
        after.is_plain || !before.is_plain,
        "plain JSON stays plain: {what}\n{text}"
    );
    let is_old = |comment: &String| before.comments.contains(comment);
    assert!(after.comments.iter().all(is_old), "{what}\n{text}");
    after
}

fn value_at(value: &Value, way: &[usize]) -> Value {
    let mut value = value.clone();
    way.iter().fold(&mut value, |here, number| child(here, *number)).clone()
}

/// Every byte outside of the changed values is the same.
fn only_values_change(text: &str, after: &str, new: &str, old: &[Value], what: &str) {
    let pieces: Vec<&str> = after.split(new).collect();
    assert_eq!(pieces.len(), old.len() + 1, "{what}\n{after}");
    let mut rest = text.strip_prefix(pieces[0]);
    for (number, old) in old.iter().enumerate() {
        let piece = pieces[number + 1];
        let is_last = number + 2 == pieces.len();
        rest = rest.and_then(|rest| {
            let cuts = (0..=rest.len()).filter_map(|end| rest.split_at_checked(end));
            let cuts = cuts.filter_map(|(value, left)| Some((value, left.strip_prefix(piece)?)));
            let mut cuts = cuts.filter(|(_, left)| !is_last || left.is_empty());
            let found = cuts.find(|(value, _)| jsonc::read(value).is_some_and(|found| found.value == *old));
            found.map(|(_, left)| left)
        });
    }
    assert_eq!(rest, Some(""), "something beside the values changed: {what}\n{after}");
}

#[test]
fn another_reader_agrees_on_random_texts() {
    let mut changes = 0;
    let start = random::start();
    for seed in 0..6000 {
        let mut maker = Maker {
            numbers: Numbers(start + seed * 7919),
            newline: if seed % 5 == 0 { "\r\n" } else { "\n" },
            has_comments: seed % 4 > 0,
            is_on_one_line: false,
            count: 0,
        };
        let text = format!("{}{}", maker.value(3, ""), maker.newline);
        if !text.starts_with(['{', '[']) {
            continue;
        }
        let before = jsonc::read(&text).unwrap();
        assert_eq!(before.comments.len(), maker.count, "{text}");
        let all = ways(&before.value);
        let mut chosen: Vec<Vec<usize>> = Vec::new();
        for way in &all {
            // no place inside of another one
            let is_apart = !chosen.iter().any(|other| way.starts_with(other));
            if is_apart && maker.numbers.is_one_in(if seed % 3 == 0 { 2 } else { all.len() }) {
                chosen.push(way.clone());
            }
        }
        if chosen.is_empty() {
            continue;
        }
        changes += 1;
        let places: Vec<(usize, Path)> = chosen.iter().map(|way| (0, path_of(&before.value, way))).collect();
        let what = format!(
            "{:?} in\n{text}",
            places.iter().map(|(_, path)| path.to_string()).collect::<Vec<_>>()
        );
        let mut expected = before.value.clone();
        for way in &chosen {
            *way.iter().fold(&mut expected, |here, number| child(here, *number)) = Value::Text("a \"b\" // c".into());
        }
        let found = set("x.json", &text, &places, "a \"b\" // c", ReadAs::Text)
            .unwrap_or_else(|problem| panic!("{problem}: {what}"));
        check(&before, &found, &expected, &what);
        let old: Vec<Value> = chosen.iter().map(|way| value_at(&before.value, way)).collect();
        only_values_change(&text, &found, r#""a \"b\" // c""#, &old, &what);

        let mut expected = before.value.clone();
        for way in chosen.iter().rev() {
            let (last, around) = way.split_last().unwrap();
            match around.iter().fold(&mut expected, |here, number| child(here, *number)) {
                Value::List(items) => drop(items.remove(*last)),
                Value::Map(entries) => drop(entries.remove(*last)),
                _ => panic!("no way leads into a word"),
            }
        }
        let order: Vec<Path> = places.iter().map(|(_, path)| path.clone()).collect();
        let order: Vec<_> = delete_order(&order).into_iter().map(|path| (0, path)).collect();
        let found = delete("x.json", &text, &order).unwrap_or_else(|problem| panic!("{problem}: {what}"));
        check(&before, &found, &expected, &what);
        let mut letters = text.chars();
        let is_only_shorter = found.chars().all(|letter| letters.any(|old| old == letter));
        assert!(is_only_shorter, "something new is there: {what}\n{found}");
    }
    assert!(changes > 2000, "{changes}");
}

/// What another reader finds on each line. Blank lines have nothing.
fn lines_of(text: &str) -> Vec<Option<Value>> {
    let read = |line: &str| {
        let document = jsonc::read(line).filter(|document| document.is_plain);
        document.unwrap_or_else(|| panic!("this is not JSON: {line}")).value
    };
    let lines = text.lines().map(|line| (!line.trim().is_empty()).then(|| read(line)));
    lines.collect()
}

#[test]
fn another_reader_agrees_on_random_lines() {
    let mut changes = 0;
    let start = random::start();
    for seed in 0..1000 {
        let mut maker = Maker {
            numbers: Numbers(start + seed * 7919 + 13),
            newline: if seed % 5 == 0 { "\r\n" } else { "\n" },
            has_comments: false,
            is_on_one_line: true,
            count: 0,
        };
        let count = 2 + maker.numbers.below(12);
        let mut text = String::new();
        for _ in 0..count {
            text += &if maker.numbers.is_one_in(6) {
                maker.numbers.pick(&["", " ", "\t"]).to_string()
            } else {
                format!("{}{}", maker.numbers.pick(&["", "", " "]), maker.value(3, ""))
            };
            text += maker.newline;
        }
        let before = lines_of(&text);
        let mut places = Vec::new();
        let (mut with_new_text, mut without) = (before.clone(), before.clone());
        let lines = before
            .iter()
            .enumerate()
            .filter_map(|(line, value)| Some((line, value.as_ref()?)));
        for (document, (line, value)) in lines.enumerate() {
            let all = ways(value);
            if all.is_empty() || maker.numbers.is_one_in(4) {
                continue;
            }
            let way = &all[maker.numbers.below(all.len())];
            places.push((document, path_of(value, way)));
            let new = with_new_text[line].as_mut().unwrap();
            *way.iter().fold(new, |here, number| child(here, *number)) = Value::Text("a \"b\"\n".into());
            let (last, around) = way.split_last().unwrap();
            let gone = without[line].as_mut().unwrap();
            match around.iter().fold(gone, |here, number| child(here, *number)) {
                Value::List(items) => drop(items.remove(*last)),
                Value::Map(entries) => drop(entries.remove(*last)),
                _ => panic!("no way leads into a word"),
            }
        }
        if places.is_empty() {
            continue;
        }
        changes += 1;
        let found = set("x.jsonl", &text, &places, "a \"b\"\n", ReadAs::Text)
            .unwrap_or_else(|problem| panic!("{problem}: {places:?} in\n{text}"));
        assert_eq!(lines_of(&found), with_new_text, "{places:?} in\n{text}");
        let found =
            delete("x.jsonl", &text, &places).unwrap_or_else(|problem| panic!("{problem}: {places:?} in\n{text}"));
        assert_eq!(lines_of(&found), without, "{places:?} in\n{text}");
    }
    assert!(changes > 700, "{changes}");
}
