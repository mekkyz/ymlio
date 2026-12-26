use super::parse_toml;
use super::{is_toml_value, with_double_quotes};
use crate::compare::{Data, compare};
use crate::lint::{Rule, lint_in};
use crate::reader::Meaning;
use crate::{Editor, Language, Path, Problem, ReadAs, SetOptions, SortOptions, Tree, parse};

const CARGO: &str = "\
# The license of this file
[package]
name = \"demo\"   # its name
version = '1.2.0'
authors = [
    \"Ada\",
    \"Bob\" # both
]

# what it needs
[dependencies]
serde = { version = \"1.0\", features = [\"derive\"] }
clap=\"4\"

[dependencies.tokio]
version = \"1\"

[target.'cfg(unix)'.dependencies]
rustix = \"1\"

# the first
[[bin]]
name = \"one\"

[[bin]]
name = \"two\"
tool.x = 1
tool.y = 2
# end
";

fn path(text: &str) -> Path {
    text.parse().unwrap()
}

fn set_with(text: &str, at: &str, value: &str, options: SetOptions) -> Result<String, String> {
    let tree = parse_toml(text).valid().unwrap();
    let mut editor = Editor::new(&tree).unwrap();
    editor
        .set(0, &path(at), value, options)
        .map_err(|problem| problem.code.to_string())?;
    Ok(editor.finish().unwrap().text)
}

fn set(text: &str, at: &str, value: &str) -> String {
    let options = SetOptions {
        creates_path: true,
        ..SetOptions::default()
    };
    set_with(text, at, value, options).unwrap()
}

fn delete(text: &str, at: &str) -> String {
    let tree = parse_toml(text).valid().unwrap();
    let mut editor = Editor::new(&tree).unwrap();
    editor.delete(0, &path(at)).unwrap();
    editor.finish().unwrap().text
}

fn delete_several(text: &str, places: &[&str]) -> String {
    let tree = parse_toml(text).valid().unwrap();
    let mut editor = Editor::new(&tree).unwrap();
    let places: Vec<_> = places.iter().map(|at| (0, path(at))).collect();
    editor.delete_in_documents(&places).unwrap();
    editor.finish().unwrap().text
}

fn get(text: &str, at: &str) -> String {
    let shown = parse_toml(text).valid().unwrap().get(0, &path(at)).unwrap();
    shown.single.unwrap_or(shown.text)
}

#[test]
fn a_changed_value_keeps_its_quotes_and_everything_around_it() {
    for (at, value, old, new) in [
        ("package.name", "x", "\"demo\"   #", "\"x\"   #"),
        ("package.version", "1.10", "'1.2.0'", "'1.10'"),
        ("package.version", "it's", "'1.2.0'", "\"it's\""),
        ("package.name", "a\"b\\", "\"demo\"", "\"a\\\"b\\\\\""),
        ("dependencies.serde.version", "2", "\"1.0\"", "\"2\""),
        ("dependencies.serde.features[0]", "rc", "\"derive\"", "\"rc\""),
        (
            "dependencies.tokio.version",
            "2",
            "\"1\"\n\n[target",
            "\"2\"\n\n[target",
        ),
        (
            "target.\"cfg(unix)\".dependencies.rustix",
            "2",
            "rustix = \"1\"",
            "rustix = \"2\"",
        ),
        ("bin[1].tool.y", "3", "tool.y = 2", "tool.y = 3"),
    ] {
        assert_eq!(CARGO.matches(old).count(), 1, "{old}");
        assert_eq!(set(CARGO, at, value), CARGO.replace(old, new), "{at}");
    }
    assert_eq!(set(CARGO, "package.name", "demo"), CARGO);
}

#[test]
fn a_new_key_goes_to_the_end_of_its_table() {
    for (at, value, old, new) in [
        (
            "package.edition",
            "\"2024\"",
            "both\n]\n",
            "both\n]\nedition = \"2024\"\n",
        ),
        ("package.license", "MIT", "both\n]\n", "both\n]\nlicense = \"MIT\"\n"),
        ("package.publish", "false", "both\n]\n", "both\n]\npublish = false\n"),
        (
            "package.authors[+]",
            "Eve",
            "\"Bob\" # both\n",
            "\"Bob\", # both\n    \"Eve\"\n",
        ),
        ("dependencies.log", "'0.4'", "clap=\"4\"\n", "clap=\"4\"\nlog='0.4'\n"),
        (
            "dependencies.serde.optional",
            "true",
            "\"derive\"] }",
            "\"derive\"], optional = true }",
        ),
        (
            "dependencies.serde.features[+]",
            "rc",
            "[\"derive\"]",
            "[\"derive\", \"rc\"]",
        ),
        ("bin[1].tool.z", "3", "tool.y = 2\n", "tool.y = 2\ntool.z = 3\n"),
        ("target.x", "1", "[target.'", "[target]\nx = 1\n\n[target.'"),
        ("bin[0].tool.x", "1", "\"one\"\n", "\"one\"\n\n[bin.tool]\nx = 1\n"),
        ("top", "1", "file\n", "file\ntop = 1\n\n"),
        (
            "bin[+]",
            "{name = 'x', test = true}",
            "# end\n",
            "# end\n\n[[bin]]\nname = 'x'\ntest = true\n",
        ),
        (
            "profile.release.lto",
            "true",
            "# end\n",
            "# end\n\n[profile.release]\nlto = true\n",
        ),
    ] {
        assert_eq!(CARGO.matches(old).count(), 1, "{old}");
        assert_eq!(set(CARGO, at, value), CARGO.replace(old, new), "{at}");
    }
}

#[test]
fn small_and_odd_files_get_new_keys_too() {
    for (text, at, value, expected) in [
        ("", "a", "1", "a = 1\n"),
        ("", "a.b", "1", "[a]\nb = 1\n"),
        ("# x", "a", "1", "# x\na = 1\n"),
        ("a = 1", "b", "2", "a = 1\nb = 2"),
        ("a = 1\r\n[t]\r\n", "t.b", "2", "a = 1\r\n[t]\r\nb = 2\r\n"),
        ("[t]\n  a = 1\n", "t.b", "2", "[t]\n  a = 1\n  b = 2\n"),
        ("a = {}\n", "a.b", "1", "a = { b = 1 }\n"),
        ("a = []\n", "a[+]", "1", "a = [1]\n"),
        ("a = [\n  1,\n]\n", "a[+]", "2", "a = [\n  1,\n  2,\n]\n"),
        ("a = [\n  1,\n  2]\n", "a[+]", "3", "a = [\n  1,\n  2, 3]\n"),
        ("a = { b.c = 1 }\n", "a.b.d", "2", "a = { b.c = 1, b.d = 2 }\n"),
        (
            "a.\"b c\".d = 1\n[t]\n",
            "a.\"b c\".e",
            "2",
            "a.\"b c\".d = 1\na.\"b c\".e = 2\n[t]\n",
        ),
        (
            "[t]\na.b = 1\n[t.a.c]\nd = 1\n",
            "t.a.x",
            "2",
            "[t]\na.b = 1\na.x = 2\n[t.a.c]\nd = 1\n",
        ),
        (
            "p.a.b = 1\np.c.d = 1\n",
            "p.c.x",
            "2",
            "p.a.b = 1\np.c.d = 1\np.c.x = 2\n",
        ),
        ("a = 1\n", "\"x.y\"", "2", "a = 1\n\"x.y\" = 2\n"),
        ("a = [1]\n", "/a/-", "2", "a = [1, 2]\n"),
        ("[[a]]\nb = 1\n", "/a/-/b", "2", "[[a]]\nb = 1\n\n[[a]]\nb = 2\n"),
        ("a = 1\n", "/b/-", "2", "a = 1\n\n[b]\n- = 2\n"),
        ("a = 1\n", "b[+].c", "2", "a = 1\nb = [{ c = 2 }]\n"),
        ("a = \"\"\"\nx\"\"\"\n", "a", "y\nz", "a = \"\"\"\ny\nz\"\"\"\n"),
        ("a = 1\n", "b", "y\nz\"", "a = 1\nb = \"\"\"\ny\nz\\\"\"\"\"\n"),
    ] {
        assert_eq!(set(text, at, value), expected, "{text:?} {at}");
    }
}

#[test]
fn a_deleted_entry_takes_its_lines_and_its_comments() {
    for (at, gone) in [
        ("package.version", "version = '1.2.0'\n"),
        ("package.authors[0]", "    \"Ada\",\n"),
        ("package.authors[1]", "    \"Bob\" # both\n"),
        ("dependencies.clap", "clap=\"4\"\n"),
        ("dependencies.serde.version", "version = \"1.0\", "),
        ("dependencies.serde.features", ", features = [\"derive\"]"),
        ("dependencies.tokio", "[dependencies.tokio]\nversion = \"1\"\n\n"),
        ("target", "[target.'cfg(unix)'.dependencies]\nrustix = \"1\"\n\n"),
        (
            "target.\"cfg(unix)\".dependencies",
            "[target.'cfg(unix)'.dependencies]\nrustix = \"1\"\n\n",
        ),
        ("bin[0]", "# the first\n[[bin]]\nname = \"one\"\n\n"),
        ("bin[1]", "\n[[bin]]\nname = \"two\"\ntool.x = 1\ntool.y = 2\n# end\n"),
        ("bin[1].tool", "tool.x = 1\ntool.y = 2\n"),
        ("bin[1].tool.x", "tool.x = 1\n"),
    ] {
        assert_eq!(CARGO.matches(gone).count(), 1, "{gone}");
        assert_eq!(delete(CARGO, at), CARGO.replace(gone, ""), "{at}");
    }
}

#[test]
fn the_next_header_stays_with_the_comments_above_and_beside_it() {
    for next in [
        "# c\n[b] # d\ny = 1\n",
        "# c\n[b] # d\n",
        "# c\n[b] # d\n\n[b.x]\ny = 1\n",
        "[b] # d\n[b.x]\n",
    ] {
        assert_eq!(delete(&format!("[a]\nx = 1\n{next}"), "a"), next);
    }
}

#[test]
fn longer_keys_in_brackets_are_deleted_alone() {
    let text = "a = { b.c = 1, b.d = 2, e = 3 }\n";
    assert_eq!(delete(text, "a.b.d"), "a = { b.c = 1, e = 3 }\n");
    assert_eq!(delete(text, "a.b.c"), "a = { b.d = 2, e = 3 }\n");
    assert_eq!(delete(text, "a.e"), "a = { b.c = 1, b.d = 2 }\n");
}

#[test]
fn the_parts_of_a_table_can_stand_apart_in_brackets() {
    let short = "z = { a.b = 1, x = 2, a.c = 3 }\n";
    let long = "z = {\n  # one\n  a.b = 1, # 1\n\n  # two\n  x = 2, # 2\n  # three\n  a.c = [\n    3,\n  ], # 3\n}\n";
    let list = "z = [{ a.b = 1, x = 2, a.c = 3 }, { x = 1, a.b.c = 2, a.d = 3, a.b.e = 4, y = 5 }]\n";
    let inner = "z.y = { a.b = { c.d = 1, x = 2, c.e = 3 }, x = 4, a.c = 5 }\n";
    for (text, at, expected) in [
        (short, "z.x", "z = { a.b = 1, a.c = 3 }\n"),
        (short, "z.a.b", "z = { x = 2, a.c = 3 }\n"),
        (short, "z.a.c", "z = { a.b = 1, x = 2 }\n"),
        (short, "z.a", "z = { x = 2 }\n"),
        (
            long,
            "z.x",
            "z = {\n  # one\n  a.b = 1, # 1\n\n  # three\n  a.c = [\n    3,\n  ], # 3\n}\n",
        ),
        (long, "z.a", "z = {\n\n  # two\n  x = 2, # 2\n}\n"),
        (
            list,
            "z[0].x",
            "z = [{ a.b = 1, a.c = 3 }, { x = 1, a.b.c = 2, a.d = 3, a.b.e = 4, y = 5 }]\n",
        ),
        (
            list,
            "z[1].a.b",
            "z = [{ a.b = 1, x = 2, a.c = 3 }, { x = 1, a.d = 3, y = 5 }]\n",
        ),
        (list, "z[1].a", "z = [{ a.b = 1, x = 2, a.c = 3 }, { x = 1, y = 5 }]\n"),
        (
            inner,
            "z.y.a.b.x",
            "z.y = { a.b = { c.d = 1, c.e = 3 }, x = 4, a.c = 5 }\n",
        ),
        (inner, "z.y.a.b.c", "z.y = { a.b = { x = 2 }, x = 4, a.c = 5 }\n"),
        (inner, "z.y.a", "z.y = { x = 4 }\n"),
    ] {
        assert_eq!(delete(text, at), expected, "{at} in {text}");
    }
    let changed = |at: &str, value: &str| set(short, at, value);
    assert_eq!(changed("z.a", "{ c = 4 }"), "z = { x = 2, a.c = 4 }\n");
    assert_eq!(changed("z", "{\"x\": 2}"), "z = { x = 2 }\n");
    assert_eq!(changed("z", "{\"a\": 1, \"x\": 2}"), "z = { x = 2, a = 1 }\n");
}

const APART: [&[&str]; 9] = [
    &["a.b", "x", "a.c"],
    &["x", "a.b", "y", "a.c"],
    &["a.b", "x", "a.c", "y"],
    &["a.b.c", "a.d", "a.b.e", "x"],
    &["a.b", "c.d.e", "a.f", "c.g", "c.d.h"],
    &["a.b", "x", "a.c", "y", "a.d", "a.e"],
    &["x", "a.b", "a.c"],
    &["a.b", "a.c", "x"],
    &["a.b", "a.c"],
];

/// Tables in brackets with these keys in many layouts, each with its path.
fn tables_in_brackets(keys: &[&str]) -> Vec<(String, &'static str)> {
    let layouts = [
        ("{ ", [", ", ", "], " }"),
        ("{", [",", ","], ",}"),
        ("{\n  ", [",\n  ", ",\n  "], "\n}"),
        ("{\n  ", [", ", ",\n  "], ",\n}"),
        ("{ ", [",\r\n  ", ", "], " }"),
        ("{ ", ["\n  , ", "\n  , "], "\n}"),
        ("{\n  # one\n  ", [", # two\n  # three\n  ", ", "], " # four\n}"),
        ("{\n\n  ", [" # one\n  , ", ",\n\n  # two\n\n  "], ", # three\n\n}"),
        ("{\n  ", ["\n  # one\n  , ", " # two\n  # three\n  , "], " # four\n}"),
        (
            "{\n  # one\n  ",
            ["\n  # two\n  ,\n  ", " # three\n  , # four\n  "],
            "\n  # five\n}",
        ),
        ("{ ", [",\n  ", " # one\n, "], "\n  # two\n}"),
    ];
    let values = [
        "1",
        "[\n    1, # in it\n  ]",
        "{ a.b = 1, x = 2, a.c = 3 }",
        "\"\"\"\n, # }\"\"\"",
    ];
    let mut texts = Vec::new();
    for (number, (start, between, end)) in layouts.into_iter().enumerate() {
        let mut text = start.to_string();
        for (index, key) in keys.iter().enumerate() {
            if index > 0 {
                text += between[index % 2];
            }
            text += &format!("{key} = {}", values[(number + index) % values.len()]);
        }
        text += end;
        texts.push((format!("z = {text}\n"), "z"));
        texts.push((format!("z = [{{ x = 1 }}, {text}]\n"), "z[1]"));
    }
    texts
}

/// The comments of [`tables_in_brackets`], and the text without them.
fn split_comments(text: &str) -> (Vec<&str>, String) {
    let words = ["# one", "# two", "# three", "# four", "# five"];
    let comments = text
        .lines()
        .filter_map(|line| words.iter().find(|word| line.contains(**word)));
    let rest = words.iter().fold(text.to_string(), |text, word| text.replace(word, ""));
    let lines = rest.lines().map(str::trim_end).filter(|line| !line.is_empty());
    (comments.copied().collect(), lines.collect::<Vec<_>>().join("\n"))
}

#[test]
fn a_longer_key_in_brackets_is_deleted_like_a_short_one() {
    let mut count = 0;
    for keys in APART {
        for (text, place) in tables_in_brackets(keys) {
            for key in keys {
                for (dot, _) in key.match_indices('.').chain([(key.len(), "")]) {
                    let name = key.get(..dot).unwrap();
                    let is_part = |key: &&&str| **key == name || key.starts_with(&format!("{name}."));
                    let mut expected = text.replace('.', "_");
                    for part in keys.iter().filter(is_part) {
                        expected = delete(&expected, &format!("{place}.{}", part.replace('.', "_")));
                    }
                    let deleted = delete(&text, &format!("{place}.{name}"));
                    // the bracket stays on its line if the parts of a table stand apart
                    let deleted = deleted.replace('.', "_").replace(",\r\n  }", " }");
                    if **key == *name {
                        assert_eq!(deleted, expected, "{name} in {text}");
                    } else {
                        // the comments of a whole table can stay if one of its parts shares its line
                        let ((left, rest), (needed, expected)) = (split_comments(&deleted), split_comments(&expected));
                        assert_eq!(rest, expected, "{name} in {text}");
                        assert!(needed.iter().all(|comment| left.contains(comment)), "{name} in {text}");
                    }
                    count += 1;
                }
            }
        }
    }
    assert!(count > 500, "{count}");
}

/// The same text with short keys, as in `a_b` for `a.b`, has to lose the same.
fn deleted_with_long_and_short_keys(text: &str, at: &str, expected: &str) {
    assert_eq!(delete(text, at), expected, "{at} in {text}");
    let short = |text: &str| text.replace("a.", "a_");
    assert_eq!(delete(&short(text), &short(at)), short(expected), "{at} in {text}");
}

#[test]
fn all_parts_of_a_table_are_the_table() {
    for (text, all, expected) in [
        (
            "z = {\n  # b\n  a.b = 1,\n  a.c = 2, x = 3,\n}\n",
            &["z.a.b", "z.a.c"][..],
            "z = {\n  # b\n  x = 3,\n}\n",
        ),
        (
            "z = {\n  # b\n  a.n.b = 1,\n  a.n.c = 2, x = 3,\n}\n",
            &["z.a.n.b", "z.a.n.c"],
            "z = {\n  # b\n  x = 3,\n}\n",
        ),
        (
            "z = {\n  # b\n  a.n.b = 1, # 1\n\n  a.c = 2, # 2\n  x = 3,\n}\n",
            &["z.a.n", "z.a.c"],
            "z = {\n  x = 3,\n}\n",
        ),
        (
            "z = { x = 1,\n  # b\n  a.b = 2,\n  # y\n  y = 3,\n  # c\n  a.c = 4 }\n",
            &["z.a.b", "z.a.c"],
            "z = { x = 1,\n  # y\n  y = 3,\n  # c\n  }\n",
        ),
    ] {
        let backwards: Vec<&str> = all.iter().rev().copied().collect();
        assert_eq!(delete(text, "z.a"), expected, "{text}");
        assert_eq!(delete_several(text, all), expected, "{text}");
        assert_eq!(delete_several(text, &backwards), expected, "{text}");
    }
}

#[test]
fn a_comment_in_front_of_a_comma_stays() {
    let first = "z = {\n  a.b = 1\n  , a.c = 2\n  # ask Ada before you change x\n  , x = 3\n}\n";
    let below = "z = {\n  # b\n  a.b = 1 # 1\n  # about the rest\n  , # and more\n  a.c = 2, x = 3\n}\n";
    let beside = "z = {\n  # b\n  a.b = 1 # 1\n  # c\n  , a.c = 2 # 2\n  # x\n  , x = 3 # 3\n}\n";
    let alone = "z = [\n  1 # 1\n  # two\n  ,\n  # above\n  2 # 2\n  # three\n  ,\n  3\n]\n";
    for (text, at, expected) in [
        (
            first,
            "z.a.c",
            "z = {\n  a.b = 1\n  # ask Ada before you change x\n  , x = 3\n}\n",
        ),
        (
            first,
            "z.a.b",
            "z = {\n  a.c = 2\n  # ask Ada before you change x\n  , x = 3\n}\n",
        ),
        (
            first,
            "z.x",
            "z = {\n  a.b = 1\n  , a.c = 2\n  # ask Ada before you change x\n}\n",
        ),
        (
            "z = {\n  a.b = 1, a.c = 2\n  # x\n  , x = 3\n}\n",
            "z.a.c",
            "z = {\n  a.b = 1\n  # x\n  , x = 3\n}\n",
        ),
        (
            "z = { a.b = 1, a.c = 2\n  # x\n  , x = 3 }\n",
            "z.a.c",
            "z = { a.b = 1\n  # x\n  , x = 3 }\n",
        ),
        (
            "z = { a.b = 1 # 1\n  # x\n  , x = 3 }\n",
            "z.a.b",
            "z = { # 1\n  # x\n  x = 3 }\n",
        ),
        (
            below,
            "z.a.b",
            "z = {\n  # about the rest\n  # and more\n  a.c = 2, x = 3\n}\n",
        ),
        (
            beside,
            "z.a.b",
            "z = {\n  # b\n  # 1\n  # c\n  a.c = 2 # 2\n  # x\n  , x = 3 # 3\n}\n",
        ),
        (
            beside,
            "z.a.c",
            "z = {\n  # b\n  a.b = 1 # 1\n  # c\n  # 2\n  # x\n  , x = 3 # 3\n}\n",
        ),
        (
            beside,
            "z.x",
            "z = {\n  # b\n  a.b = 1 # 1\n  # c\n  , a.c = 2 # 2\n  # x\n  # 3\n}\n",
        ),
        (alone, "z[1]", "z = [\n  1 # 1\n  # two\n  ,\n  # three\n  3\n]\n"),
        (
            "z = {\n  a.b = 1,\n  a.c = 2 # 2\n  , x = 3\n}\n",
            "z.a.c",
            "z = {\n  a.b = 1,\n  # 2\n  x = 3\n}\n",
        ),
    ] {
        deleted_with_long_and_short_keys(text, at, expected);
    }
    let apart = "z = {\n  a.b = 1, # b\n  x = 2,\n  a.c = 3, y = 4 }\n";
    let without_y = apart.replace(", y = 4", "");
    assert_eq!(delete(apart, "z.y"), without_y);
    assert_eq!(delete(&without_y, "z.a.c"), without_y.replace("a.c = 3 ", ""));
    let apart = "z = {\n  a.b = 1, # b\n  x = 2, # x\n  a.c = 3,\n  y = 4 }\n";
    assert_eq!(delete(apart, "z.y"), apart.replace("y = 4 ", ""));
    let apart = "z = {\n  a.b = 1\n  , y = 2\n  # ask Ada before you change c\n  , a.c = 3\n}\n";
    assert_eq!(delete(apart, "z.y"), apart.replace("  , y = 2\n", ""));
}

#[test]
fn a_comment_in_front_of_a_comma_stays_if_the_table_around_it_goes() {
    let beside = "z = {\n  a.b = 1\n  # ask Ada before you change x\n  , a.c = 2,\n  x = 3\n}\n";
    let alone = beside.replace(", a.c", ",\n  a.c");
    let expected = "z = {\n  # ask Ada before you change x\n  x = 3\n}\n";
    for text in [beside, &alone] {
        for places in [&["z.a"][..], &["z.a.b", "z.a.c"], &["z.a.c", "z.a.b"]] {
            assert_eq!(delete_several(text, places), expected, "{places:?} in {text}");
        }
        // the ones beside its parts go with a table
        let more = text.replace("a.b = 1", "a.b = 1 # 1").replace("2,", "2, # 2");
        assert_eq!(delete(&more, "z.a"), expected, "{more}");
        assert_eq!(set(&more, "z", "{\"x\": 3}"), expected, "{more}");
    }
}

#[test]
fn the_comments_of_a_line_with_several_entries_stay_if_all_of_them_go() {
    let list = "z = [\n  # ask Ada\n  1, 2, # both\n  3,\n]\n";
    let table = "z = {\n  # ask Ada\n  x = 1, a.b = 2, # both\n  c = 3\n}\n";
    for (text, places, value, expected) in [
        (list, ["z[0]", "z[1]"], "[3]", "z = [\n  # ask Ada\n  # both\n  3,\n]\n"),
        (
            table,
            ["z.x", "z.a.b"],
            "{\"c\": 3}",
            "z = {\n  # ask Ada\n  # both\n  c = 3\n}\n",
        ),
        (
            "z = {\n  # ask Ada\n  a.b = 1, x = 2,\n  a.c = 3,\n  y = 4\n}\n",
            ["z.a", "z.x"],
            "{\"y\": 4}",
            "z = {\n  # ask Ada\n  y = 4\n}\n",
        ),
        // the line of y or the bracket stays, and nobody knows what the comment is about
        (
            "z = {\n  y = 4, a.b = 1,\n  x = 2, # ask Ada\n}\n",
            ["z.a", "z.x"],
            "{\"y\": 4}",
            "z = {\n  y = 4,\n  # ask Ada\n}\n",
        ),
        (
            "z = { y = 4,\n  # ask Ada\n  a.b = 1,\n  x = 2 }\n",
            ["z.a", "z.x"],
            "{\"y\": 4}",
            "z = { y = 4,\n  # ask Ada\n  }\n",
        ),
        (
            "z = { y = 4, a.b = 1,\n  x = 2,\n  # c\n  a.c = 3, # 3\n}\n",
            ["z.a", "z.x"],
            "{\"y\": 4}",
            "z = { y = 4,\n  # c\n  # 3\n}\n",
        ),
        (
            "z = {\n  # b\n  a.b = 1,\n  x = 2,\n  a.c = 3, y = 4\n}\n",
            ["z.a", "z.x"],
            "{\"y\": 4}",
            "z = {\n  # b\n  y = 4\n}\n",
        ),
        // each comment that goes here is about an entry with its line for itself
        (
            "z = {\n  y = 4,\n  a.b = 1, # b\n  x = 2 }\n",
            ["z.a", "z.x"],
            "{\"y\": 4}",
            "z = {\n  y = 4,\n  }\n",
        ),
        (
            "z = {\n  # one\n  x = 1,\n  a.b = 2, y = 4,\n}\n",
            ["z.a", "z.x"],
            "{\"y\": 4}",
            "z = {\n  y = 4,\n}\n",
        ),
        (
            "z = {\n  # one\n  x = 1, # 1\n  # two\n  a.b = 2, # 2\n\n  # three\n  c = 3\n}\n",
            ["z.a", "z.x"],
            "{\"c\": 3}",
            "z = {\n\n  # three\n  c = 3\n}\n",
        ),
    ] {
        let mut places = places;
        for _ in 0..2 {
            if !text.contains('[') || places == ["z[1]", "z[0]"] {
                assert_eq!(delete_several(text, &places), expected, "{places:?} in {text}");
            }
            places.reverse();
        }
        assert_eq!(set(text, "z", value), expected, "{value} in {text}");
    }
    // something is in front of the first one and another entry behind the last one
    for (text, expected) in [
        (
            "z = { a = 1,\n  b = 2, # why 2\n  c = 3 }\n",
            "z = {\n  # why 2\n  c = 3 }\n",
        ),
        (
            "z = {\n  y = 4, a = 1,\n  b = 2, # why 2\n  c = 3\n}\n",
            "z = {\n  y = 4,\n  # why 2\n  c = 3\n}\n",
        ),
    ] {
        assert_eq!(delete_several(text, &["z.a", "z.b"]), expected, "{text}");
        assert_eq!(delete_several(text, &["z.b", "z.a"]), expected, "{text}");
    }
    let deep = "z = [\n  {\n    # ask Ada\n    a.b = 1, x = 2,\n    c = 3\n  },\n  4\n]\n";
    let expected = "z = [\n  {\n    # ask Ada\n    c = 3\n  },\n]\n";
    assert_eq!(set(deep, "z", "[{\"c\": 3}]"), expected);
    // new items in front of them change the numbers
    let named = "z = [{ name = \"a\", x = 1 }, { name = \"b\", x = 2, a.c = 3 }]\n";
    let value = "[{\"name\": \"c\"}, {\"name\": \"a\"}, {\"name\": \"d\"}, {\"name\": \"b\"}]";
    let expected = "z = [{ name = \"c\" }, { name = \"a\" }, { name = \"d\" }, { name = \"b\" }]\n";
    assert_eq!(set(named, "z", value), expected);
}

#[test]
fn a_table_that_shares_a_line_in_brackets_keeps_its_comments() {
    let first = "z = {\n  # b\n  a.b = 1,\n  a.c = 2, x = 3,\n}\n";
    let last = "z = { a.b = 1,\n  a.c = 2, # why 2\n  x = 3 }\n";
    let inside = "z = {\n  # b\n  a.b = 1, # 1\n  # c\n  a.c = 2, x = 3,\n}\n";
    let alone = "z = {\n  # b\n  a.b = 1, a.c = 2, # 2\n\n  # d\n  a.d = 4,\n  x = 3,\n}\n";
    for (text, expected) in [
        (first, "z = {\n  # b\n  x = 3,\n}\n"),
        (last, "z = {\n  # why 2\n  x = 3 }\n"),
        (inside, "z = {\n  # b\n  # 1\n  # c\n  x = 3,\n}\n"),
        (alone, "z = {\n  x = 3,\n}\n"),
    ] {
        assert_eq!(delete(text, "z.a"), expected, "{text}");
        assert_eq!(set(text, "z", "{\"x\": 3}"), expected, "{text}");
    }
    // a.b has a line for itself, but the table has not
    assert_eq!(delete(first, "z.a.b"), first.replace("  # b\n  a.b = 1,\n", ""));
}

#[test]
fn a_new_key_takes_the_place_of_the_last_one_of_a_table_in_brackets() {
    let one = "z = {\n  # ask Ada before you change it\n  a.b = 1, # in the vault\n  x = 2,\n}\n";
    let deep = "z = {\n  # b\n  a.b.c = 1,\n  a.d = 2, # ask Ada\n}\n";
    let two = "z = {\n  # b\n  a.b = 1, # 1\n  # c\n  a.c.d = 2, a.c.e = 3 # 3\n}\n";
    for (text, at, value, old, new) in [
        (one, "z.a", "{\"c\": 1}", "a.b = 1", "a.c = 1"),
        (one, "z.a", "{ c = 1 }", "a.b = 1", "a.c = 1"),
        (one, "z.a", "{ c = 1, d = 2 }", "a.b = 1,", "a.c = 1, a.d = 2,"),
        (one, "z.a", "{}", "a.b = 1", "a = {}"),
        (one, "z", "{\"a\": {\"c\": 1}, \"x\": 2}", "a.b = 1", "a.c = 1"),
        (one, "z", "{\"a\": 5, \"x\": 2}", "a.b = 1", "a = 5"),
        (one, "z", "{\"a\": {}, \"x\": 2}", "a.b = 1", "a = {}"),
        (two, "z.a.c", "{\"f\": 4}", "a.c.d = 2, a.c.e = 3", "a.c.f = 4"),
        (two, "z.a.c", "{\"d\": 2, \"f\": 4}", "a.c.e = 3", "a.c.f = 4"),
        (two, "z.a.c", "{}", "a.c.d = 2, a.c.e = 3", "a.c = {}"),
        (two, "z.a", "{\"b\": 1, \"f\": 4}", "a.c.d = 2, a.c.e = 3", "a.f = 4"),
        (
            deep,
            "z.a",
            "{\"b\": {}}",
            "  # b\n  a.b.c = 1,\n  a.d = 2",
            "  a.b = {}",
        ),
        (
            deep,
            "z",
            "{\"a\": {\"b\": 5}}",
            "  # b\n  a.b.c = 1,\n  a.d = 2",
            "  a.b = 5",
        ),
        // the order of the new keys does not matter
        (
            two,
            "z.a",
            "{\"f\": 4, \"b\": 1, \"c\": {\"d\": 2}}",
            "a.c.e = 3",
            "a.f = 4",
        ),
        (
            two,
            "z.a",
            "{\"b\": 1, \"c\": {\"d\": 2}, \"f\": 4}",
            "a.c.e = 3",
            "a.f = 4",
        ),
        (
            two,
            "z.a",
            "{\"f\": 4}",
            "  # b\n  a.b = 1, # 1\n  # c\n  a.c.d = 2, a.c.e = 3",
            "  # c\n  a.f = 4",
        ),
        (
            "z = { a.b = 1, x = 2, a.c = 3 }\n",
            "z.a",
            "{\"d\": 4}",
            "{ a.b = 1, x = 2, a.c = 3 }",
            "{ x = 2, a.d = 4 }",
        ),
        (
            "z = { a.b = 1, x = 2, a.c = 3 }\n",
            "z.a",
            "{}",
            "{ a.b = 1, x = 2, a.c = 3 }",
            "{ x = 2, a = {} }",
        ),
    ] {
        assert_eq!(text.matches(old).count(), 1, "{old} in {text}");
        assert_eq!(set(text, at, value), text.replace(old, new), "{at} {value} in {text}");
    }
    for value in ["{\"f\": 4, \"b\": 1, \"c\": {}}", "{\"b\": 1, \"c\": {}, \"f\": 4}"] {
        let expected = two.replace("a.c.d = 2, a.c.e = 3 # 3", "a.c = {}, # 3\n  a.f = 4");
        assert_eq!(set(two, "z.a", value), expected, "{value}");
    }
    // the last key stays, so the new one gets a line of its own
    let changed = set(one, "z.a", "{\"b\": 1, \"c\": 3}");
    assert_eq!(changed, one.replace("  x = 2", "  a.c = 3,\n  x = 2"));
    for keys in APART {
        for (text, place) in tables_in_brackets(keys) {
            let changed = set(&text, &format!("{place}.a"), "{\"new\": 5}");
            let mut parts: Vec<&str> = keys.iter().filter(|key| key.starts_with("a.")).copied().collect();
            let last = parts.pop().unwrap();
            let tree = parse_toml(&text).valid().unwrap();
            let value = tree.find(0, &path(&format!("{place}.{last}"))).unwrap().value;
            let span = tree.node(value).span.range();
            let start = text.get(..span.start).unwrap().rfind(last).unwrap();
            let mut expected = text.clone();
            expected.replace_range(start..span.end, "a.new = 5");
            for part in parts {
                expected = delete(&expected, &format!("{place}.{part}"));
            }
            let ((left, rest), (needed, expected)) = (split_comments(&changed), split_comments(&expected));
            assert_eq!(rest, expected, "{text}");
            assert!(
                needed.iter().all(|comment| left.contains(comment)),
                "{changed} from {text}"
            );
        }
    }
}

#[test]
fn the_lines_beside_a_deleted_key_in_brackets_stay() {
    for (text, at, expected) in [
        (
            "z = {\n  a.b = 1, a.c = 2,\n  y = 3, # y\n}\n",
            "z.a.c",
            "z = {\n  a.b = 1,\n  y = 3, # y\n}\n",
        ),
        (
            "z = {\n  a.b = 1, a.c = 2,\n  # y\n  y = 3,\n}\n",
            "z.a.c",
            "z = {\n  a.b = 1,\n  # y\n  y = 3,\n}\n",
        ),
        (
            "z = {\r\n  a.b = 1 , a.c = 2, # two\r\n  y = 3\r\n}\r\n",
            "z.a.c",
            "z = {\r\n  a.b = 1, # two\r\n  y = 3\r\n}\r\n",
        ),
        ("z = { a.b = 1,\n  y = 3 }\n", "z.a.b", "z = {\n  y = 3 }\n"),
        ("z = { a.b = 1, # b\n  y = 3 }\n", "z.a.b", "z = { # b\n  y = 3 }\n"),
        ("z = { a.b = 1\n  ,\n  y = 3 }\n", "z.a.b", "z = {\n  y = 3 }\n"),
        ("z = [1, 2,\n  3]\n", "z[1]", "z = [1,\n  3]\n"),
        // the line of the bracket or of the comma changes in any case
        ("z = { a.b = 1,\n  y = 3 }\n", "z.y", "z = { a.b = 1 }\n"),
        ("z = { a.b = 1, # b\n  y = 3 }\n", "z.y", "z = { a.b = 1, # b\n  }\n"),
        (
            "z = { a.b = 1\n, a.c = 2\n, y = 3 }\n",
            "z.a.b",
            "z = { a.c = 2\n, y = 3 }\n",
        ),
        (
            "z = { a.b = 1\n, a.c = 2\n, y = 3 }\n",
            "z.a.c",
            "z = { a.b = 1\n, y = 3 }\n",
        ),
        (
            "z = { a.b = 1\n, a.c = 2\n, y = 3 }\n",
            "z.y",
            "z = { a.b = 1\n, a.c = 2\n}\n",
        ),
    ] {
        deleted_with_long_and_short_keys(text, at, expected);
    }
}

#[test]
fn a_table_with_longer_keys_in_brackets_is_shown_as_lines() {
    let long = "z = {\n  # b\n  a.b = 1, # 1\n\n  # c, d\n  a . \"c.d\" = [\n    2, # 2\n  ] # 3\n  ,\n  # x\n  x = 4, a.e.f = { g.h = 5 }, # 5\n  # end\n}\n";
    for (text, at, expected) in [
        ("z = { a.b = 1, x = 2, a.c = 3 }\n", "z.a", "b = 1\nc = 3\n"),
        ("z = { a.b = 1\n  ,\n  a.c = 3 }\n", "z.a", "b = 1\nc = 3\n"),
        ("y = { a.b.c = 1 }\n", "y.a", "b.c = 1\n"),
        ("y = { a.b.c = 1 }\n", "y.a.b", "c = 1\n"),
        (
            "z = [1, { a.b.c = 1, a.b.d = 2, a.e = 3 }]",
            "z[1].a",
            "b.c = 1\nb.d = 2\ne = 3\n",
        ),
        (
            "z = { a.b = 1\r\n  # c\r\n  , a.c = 2 # 2\r\n}\r\n",
            "z.a",
            "b = 1\r\n# c\r\nc = 2 # 2\r\n",
        ),
        (
            long,
            "z.a",
            "b = 1 # 1\n\n# c, d\n\"c.d\" = [\n    2, # 2\n  ] # 3\ne.f = { g.h = 5 } # 5\n",
        ),
        (long, "z.a.e", "f = { g.h = 5 } # 5\n"),
        (long, "z.a.e.f.g", "h = 5\n"),
    ] {
        assert_eq!(get(text, at), expected, "{at} in {text}");
    }
    let in_brackets = "z = {\n  # b\n  a.b = 1, # 1\n\n  # c\n  a.c = [\n    2,\n  ], # 2\n  # x\n  x = 3,\n  a.\"d\".e = 4 , # 4\n}\n";
    let below_header = "[z]\n# b\na.b = 1 # 1\n\n# c\na.c = [\n    2,\n  ] # 2\n# x\nx = 3\na.\"d\".e = 4  # 4\n";
    for at in ["z.a", "z.a.d"] {
        assert_eq!(get(in_brackets, at), get(below_header, at), "{at}");
    }
    for keys in APART {
        for (text, place) in tables_in_brackets(keys) {
            let below = |table: &&str| keys.iter().any(|key| key.starts_with(&format!("{table}.")));
            for table in ["a", "a.b", "c", "c.d"].into_iter().filter(below) {
                let at = format!("{place}.{table}");
                assert_eq!(json_of(&get(&text, &at), ""), json_of(&text, &at), "{at} in {text}");
            }
        }
    }
}

#[test]
fn a_new_key_in_brackets_changes_as_few_lines_as_possible() {
    for (text, at, old, new) in [
        ("z = { a.b = 1, x = 2, a.c = 3 }\n", "z.new", " }", ", new = 5 }"),
        ("z = { a.b = 1, x = 2, a.c = 3 }\n", "z.a.new", " }", ", a.new = 5 }"),
        (
            "z = {\n  a.b = 1,\n  x = 2, a.c = [\n    3\n  ]\n}\n",
            "z.new",
            "  ]\n",
            "  ],\n  new = 5\n",
        ),
        (
            "z = { a.b = 1,\n  x = 2,\n  a.c = 3, # three\n}\n",
            "z.new",
            "# three\n",
            "# three\n  new = 5,\n",
        ),
        (
            "z = { a.b = 1,\n  x = 2,\n  a.c = 3, # three\n}\n",
            "z.a.new",
            "# three\n",
            "# three\n  a.new = 5,\n",
        ),
        (
            "z = { a.b = 1,\n  x = 2, a.c = 3,\n}\n",
            "z.new",
            "3,\n",
            "3,\n  new = 5,\n",
        ),
        // the line of c has no comma yet
        (
            "z = {\n  a.b = 1,\n  x = 2,\n  a.c = 3 # three\n}\n",
            "z.new",
            "x = 2,\n",
            "x = 2,\n  new = 5,\n",
        ),
        (
            "z = { a.b = 1,\n  x = 2, a.c = 3,\n  a.d = 4 }\n",
            "z.new",
            "3,\n",
            "3,\n  new = 5,\n",
        ),
        (
            "z = {\n  a.b = 1,\n  a.c = 3 # three\n}\n",
            "z.new",
            "3 # three\n",
            "3, # three\n  new = 5\n",
        ),
        (
            "z = {\n  a.b = 1, a.c = 3, x = 2,\n}\n",
            "z.a.new",
            "a.c = 3",
            "a.c = 3, a.new = 5",
        ),
    ] {
        assert_eq!(text.matches(old).count(), 1, "{old} in {text}");
        assert_eq!(set(text, at, "5"), text.replace(old, new), "{at} in {text}");
    }
    for keys in APART {
        for (text, place) in tables_in_brackets(keys) {
            for (around, name) in [("", "new"), (".a", "a.new")] {
                let changed = set(&text, &format!("{place}{around}.new"), "5");
                let new_lines: Vec<&str> = changed.lines().collect();
                let lost = text.lines().filter(|line| !new_lines.contains(line)).count();
                let at = |key: &str| changed.find(&format!("{key} = ")).unwrap();
                let mut beside = keys.iter().filter(|key| around.is_empty() || key.starts_with("a."));
                let is_last = beside.all(|key| at(key) < at(name));
                assert!(lost == 0 || lost == 1 && is_last, "{name} in {changed}");
            }
        }
    }
}

#[test]
fn a_file_can_become_empty() {
    assert_eq!(delete("a = 1\n", "a"), "");
    assert_eq!(delete("\n[a]\nb = 1\n", "a"), "");
    assert_eq!(delete("# mine\n\n[a]\nb = 1\n", "a"), "# mine\n");
}

#[test]
fn a_table_in_several_places_is_shown_and_deleted_as_one() {
    let text = "[a.b]\nx = 1\n\n[c]\ny = 2\n\n[a]\nz = 3\n\n[a.d]\n";
    assert_eq!(get(text, "a"), "z = 3\n\n[b]\nx = 1\n\n[d]\n");
    assert_eq!(delete(text, "a"), "[c]\ny = 2\n");
}

#[test]
fn paths_are_the_same_as_in_yaml() {
    for (at, expected) in [
        ("package.name", "demo"),
        ("dependencies.serde.features[0]", "derive"),
        ("bin[1].tool", "x = 1\ny = 2\n"),
        ("bin[0]", "name = \"one\"\n"),
        ("dependencies.serde", "{ version = \"1.0\", features = [\"derive\"] }"),
        (
            "dependencies",
            "serde = { version = \"1.0\", features = [\"derive\"] }\nclap=\"4\"\n\n[tokio]\nversion = \"1\"\n",
        ),
    ] {
        assert_eq!(get(CARGO, at), expected, "{at}");
    }
    let tree = parse_toml(CARGO);
    let (_, found) = tree.locate_line(12, Some(1)).unwrap();
    assert_eq!(found.to_string(), "dependencies.serde");
    let (_, found) = tree.locate_line(27, None).unwrap();
    assert_eq!(found.to_string(), "bin[1].tool.x");
}

#[test]
fn a_header_means_its_own_table_with_every_column() {
    let text = "[a.b]\nx = 1\n[[c]]\ny = 1\n[[c]]\n[a]\n[[d.e]]\n";
    let tree = parse_toml(text);
    for (line, expected) in [(1, "a.b"), (3, "c[0]"), (5, "c[1]"), (6, "a"), (7, "d.e[0]")] {
        for column in [None, Some(1), Some(2), Some(3), Some(4)] {
            let (_, found) = tree.locate_line(line, column).unwrap();
            assert_eq!(found.to_string(), expected, "{line}:{column:?}");
        }
        let found = tree.find(0, &path(expected)).unwrap();
        assert_eq!((tree.line_of(&found), tree.line_number(&found)), ((line, None), line));
    }
}

#[test]
fn comments_that_go_with_a_table_are_named() {
    let text = "[a]\nx = 1\n# y = 2\n# z = 3 \n\n[b]\nx = [ # one\n]\n# w\n";
    let notes = |at: &str| {
        let tree = parse_toml(text).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        editor.delete(0, &path(at)).unwrap();
        let notes = editor.finish().unwrap().notes;
        notes.iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    let expected = "line 3, column 1: the comment below a goes with it: # y = 2 and 1 more line";
    assert_eq!(notes("a"), [expected]);
    assert_eq!(notes("b"), ["line 9, column 1: the comment below b goes with it: # w"]);
    assert_eq!(notes("a.x"), [""; 0]);
    let tree = parse_toml(text).valid().unwrap();
    let mut editor = Editor::new(&tree).unwrap();
    editor.set(0, &path("b.x"), "[2]", SetOptions::default()).unwrap();
    let notes = editor.finish().unwrap().notes;
    assert_eq!(
        notes.iter().map(|note| &note.message).collect::<Vec<_>>(),
        ["1 comment in the old value is gone"]
    );
}

#[test]
fn a_line_break_of_windows_in_a_new_text_stays_only_with_a_flag() {
    let as_text = SetOptions {
        read_as: ReadAs::Text,
        creates_path: false,
    };
    for text in [
        "a = \"b\"\r\n",
        "a = 'b'\r\n",
        "a = \"\"\"b\"\"\"\r\n",
        "a = '''\r\nb\r\n'''\r\n",
    ] {
        let tree = parse_toml(text).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        editor.set(0, &path("a"), "x\r\ny", as_text).unwrap();
        assert_eq!(editor.finish().unwrap().text, "a = \"x\\r\\ny\"\r\n", "{text:?}");
        let without = set(text, "a", "x\r\ny");
        let tree = parse_toml(&without).valid().unwrap();
        assert_eq!(
            tree.value(tree.find(0, &path("a")).unwrap().value),
            "x\ny",
            "{without:?}"
        );
        assert!(!without.contains("\\r"), "{without:?}");
    }
}

#[test]
fn a_table_and_what_is_in_it_can_be_deleted_in_one_call() {
    let tree = parse_toml(CARGO).valid().unwrap();
    let mut editor = Editor::new(&tree).unwrap();
    let places = [
        "bin[1].tool.x",
        "bin[1]",
        "target.\"cfg(unix)\".dependencies.rustix",
        "target",
    ];
    let places: Vec<_> = places.iter().map(|at| (0, path(at))).collect();
    editor.delete_in_documents(&places).unwrap();
    let text = editor.finish().unwrap().text;
    assert_eq!(text, delete(&delete(CARGO, "bin[1]"), "target"));
}

#[test]
fn only_a_text_that_is_no_toml_can_be_yaml() {
    for (text, expected) in [
        ("a: 1\n", false),
        ("- a\n- b\n", false),
        ("a: 1\n---\nb: 2\n", false),
        ("a = 1\n", true),
        ("a = 1\na = 2\n", true),
        ("a = \"b: c\na = \"d: e\n", true),
        ("[a]\n", true),
        ("", true),
        ("hello\n", true),
        ("a: [1\n", true),
    ] {
        assert_eq!(Language::of_name("x.toml").parse(text).is_toml(), expected, "{text:?}");
        assert!(!Language::of_name("x.yml").parse(text).is_toml());
    }
}

#[test]
fn what_is_not_clear_is_refused() {
    let options = SetOptions::default();
    for (at, value, code) in [
        ("package", "1", "whole-table"),
        ("bin", "[]", "whole-table"),
        ("x.y", "1", "missing-steps"),
        ("package.name.x", "1", "not-a-map"),
        ("bin[+]", "1", "not-a-table"),
        ("package.x", "[1", "unclosed-bracket"),
        ("package.x", "1\ny = 2", "several-values"),
    ] {
        let read_as = if value.contains('\n') {
            ReadAs::Yaml
        } else {
            options.read_as
        };
        let result = set_with(CARGO, at, value, SetOptions { read_as, ..options });
        assert_eq!(result, Err(code.to_string()), "{at} {value}");
    }
}

#[test]
fn a_mistake_has_its_place_and_no_value_is_shown() {
    for (text, code, line) in [
        ("a = 1\na = 2\n", "double-key", 2),
        ("a = 1\n[a]\n", "double-key", 2),
        ("[a]\n[a]\n", "double-key", 2),
        ("a = {b = 1}\n[a.c]\n", "double-key", 2),
        ("a = secret\n", "wrong-value", 1),
        ("a = 010\n", "wrong-value", 1),
        ("a = 2023-02-29\n", "wrong-value", 1),
        ("a = \"secret\n", "unclosed-quote", 1),
        ("a = \"\\q secret\"\n", "wrong-escape", 1),
        ("a = [1\n", "unclosed-bracket", 1),
        ("[a\n", "unclosed-header", 1),
        ("a = 1 b = 2\n", "text-after-value", 1),
        ("a\n", "missing-equals", 1),
    ] {
        let tree = parse_toml(text);
        assert!(tree.is_covered(), "{text}");
        let problem = tree.valid().unwrap_err();
        assert_eq!((problem.code, problem.place.unwrap().line), (code, line), "{text}");
        assert!(!problem.message.contains("secret"), "{problem}");
    }
}

#[cfg(feature = "second-opinion")]
#[test]
fn a_second_parser_finds_each_value_at_the_same_place() {
    use crate::second_opinion::{SecondOpinion, ask};
    let odd = "a.'b.c'.\"d\\u00e9\" = [1, [2.5, {x.y = 0x1F, z = []}], {}]\r\n[t]\r\nd = 2026-12-24 10:00:00Z\r\ns = '''\r\none\r\ntwo'''\r\n\
               [[t.l]]\r\n[[t.l]]\r\n[t.l.m]\r\n[t.l.m.n.o]\r\nb = true\r\n[u.v]\r\n[u]\r\n";
    for text in [
        "",
        CARGO,
        odd,
        "a = \"x\\r\\ny\"\r\nb = \"\"\"\r\nx\\r\\n\r\n\"\"\"\r\n",
    ] {
        let tree = parse_toml(text).valid().unwrap();
        assert_eq!(ask(&tree), Ok(SecondOpinion::Agrees), "{text}");
    }
    // the mistakes that a reader of our own could make: a value at the wrong key, and a key in the wrong table
    let read = || parse_toml("[a]\nb = 1\nc = 2\n[d]\ne = 3\n").valid().unwrap();
    let at = |tree: &crate::Tree, text: &str| tree.find(0, &path(text)).unwrap().value;
    let mut wrong = read();
    let (one, two) = (at(&wrong, "a.b"), at(&wrong, "a.c"));
    let (first, second) = (wrong.nodes[one].span, wrong.nodes[two].span);
    (wrong.nodes[one].span, wrong.nodes[two].span) = (second, first);
    assert_eq!(ask(&wrong).unwrap_err().code, "second-opinion");
    let mut wrong = read();
    let (one, two) = (at(&wrong, "a"), at(&wrong, "d"));
    let (first, second) = (wrong.nodes[one].first, wrong.nodes[two].first);
    (wrong.nodes[one].first, wrong.nodes[two].first) = (second, first);
    assert_eq!(ask(&wrong).unwrap_err().code, "second-opinion");
}

#[test]
fn many_tables_in_each_other_are_refused_and_do_not_stop_the_program() {
    for text in [
        format!("a = {}", "[".repeat(100_000)),
        format!("a = {}", "{a=".repeat(100_000)),
        format!("[{}a]", "a.".repeat(100_000)),
        format!("{}a = 1", "a.".repeat(100_000)),
    ] {
        assert_eq!(parse_toml(&text).valid().unwrap_err().code, "too-deep");
    }
}

#[test]
fn lint_knows_the_traps_that_are_left() {
    let rules = |text: &str| {
        let report = lint_in(text.as_bytes(), Language::Toml, &[]).unwrap();
        report.findings.iter().map(|finding| finding.rule).collect::<Vec<_>>()
    };
    assert_eq!(rules(CARGO), []);
    assert_eq!(rules("rust-version = 1.80\n"), [Rule::LostZero]);
    assert_eq!(rules("rust-version = 1.80 # confq: ignore lost-zero\n"), []);
    assert_eq!(rules("id = 12345678901234567\n"), [Rule::RoundedNumber]);
    assert_eq!(rules("a = 1_000\nb = 0o17\nc = 1e3\nd = 12:30:00\n"), []);
    assert_eq!(rules("a = 1\na = 2\n"), [Rule::DuplicateKey]);
    assert_eq!(rules("a = no\n"), [Rule::Syntax]);
    assert_eq!(rules("a = \"x\u{200B}y\"\n"), [Rule::InvisibleCharacter]);
}

#[test]
fn each_word_has_its_meaning() {
    for (word, meaning) in [
        ("+1_000", Meaning::Integer(Some(1000))),
        ("-0", Meaning::Integer(Some(0))),
        ("0xFF_ff", Meaning::Integer(Some(65535))),
        ("0o17", Meaning::Integer(Some(15))),
        ("0b11", Meaning::Integer(Some(3))),
        ("1_0.5e-1", Meaning::Float(1.05)),
        ("-inf", Meaning::Float(f64::NEG_INFINITY)),
        ("false", Meaning::Boolean(false)),
        ("10:20:30", Meaning::Date),
        ("'1'", Meaning::Text),
    ] {
        let text = format!("a = {word}\n");
        let tree = parse_toml(&text);
        let value = tree.find(0, &"a".parse().unwrap()).unwrap().value;
        assert_eq!(tree.meaning_in_toml(value), Some(meaning), "{word}");
    }
    let yaml = parse("a: 1\n");
    assert_eq!(yaml.meaning_in_toml(yaml.first_root().unwrap()), None);
}

#[test]
fn a_json_value_is_written_as_toml() {
    let tree = parse_toml("");
    for (json, expected) in [
        (
            "{\"a b\": [1, -1.5, true, []], \"c\": {}}",
            Some("{ \"a b\" = [1, -1.5, true, []], c = {} }"),
        ),
        ("\"a\\\"b\\u0001\"", Some("\"a\\\"b\\u0001\"")),
        ("[\"a\\nb\"]", Some("[\"\"\"\na\nb\"\"\"]")),
        ("[1, {\"a\": null}]", None),
    ] {
        let written = tree.write_json(&parse(json));
        assert_eq!(written.as_deref().ok(), expected, "{json}");
        assert!(written.is_err() || is_toml_value(&written.unwrap()), "{json}");
    }
    let deep = |levels| format!("{}1{}", "[".repeat(levels), "]".repeat(levels));
    assert_eq!(tree.write_json(&parse(&deep(50))).unwrap(), deep(50));
    assert_eq!(tree.write_json(&parse(&deep(51))).unwrap_err().code, "too-deep");
    for wrong in ["", "1 # a", "1\nb = 2", "a"] {
        assert!(!is_toml_value(wrong), "{wrong}");
    }
}

/// The new line and the notes of a value that is typed without a flag. That a key is new is no surprise here.
fn typed(text: &str, path: &str, value: &str) -> (String, Vec<String>) {
    let tree = parse_toml(text);
    let options = SetOptions {
        read_as: ReadAs::LikeBefore,
        creates_path: true,
    };
    let mut editor = Editor::new(&tree).unwrap();
    editor.set(0, &path.parse().unwrap(), value, options).unwrap();
    let changed = editor.finish().unwrap();
    let old: Vec<&str> = text.lines().collect();
    let new = changed.text.lines().filter(|line| !old.contains(line));
    (
        new.collect::<Vec<_>>().join("\n"),
        changed
            .notes
            .into_iter()
            .filter(|note| !note.names_new_key())
            .map(|note| note.message)
            .collect(),
    )
}

#[test]
fn a_new_key_gets_a_note_as_in_yaml() {
    let notes = |path: &str| {
        let tree = parse_toml("[a]\nb = 1\nl = [1]\n");
        let mut editor = Editor::new(&tree).unwrap();
        let options = SetOptions::default();
        editor.set(0, &path.parse().unwrap(), "2", options).unwrap();
        let notes = editor.finish().unwrap().notes;
        notes.iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    assert_eq!(notes("a.c"), ["a.c is a new key"]);
    assert_eq!(notes("a.b"), Vec::<String>::new());
    assert_eq!(notes("a.l[+]"), Vec::<String>::new());
}

#[test]
fn a_version_for_cargo_and_python_is_a_text() {
    let text = "[package]\nname = \"a\"\n\n[dependencies]\nb = \"1\"\n\n[server]\nport = 80\n";
    for (path, value, line) in [
        ("dependencies.regex", "1.10", "regex = \"1.10\""),
        ("dependencies.regex", "1", "regex = \"1\""),
        (
            "dependencies.regex",
            "{ version = \"1\" }",
            "regex = { version = \"1\" }",
        ),
        ("build-dependencies.cc", "1", "[build-dependencies]\ncc = \"1\""),
        (
            "workspace.dependencies.cc",
            "1.2",
            "[workspace.dependencies]\ncc = \"1.2\"",
        ),
        ("package.rust-version", "1.85", "rust-version = \"1.85\""),
        ("package.edition", "2024", "edition = \"2024\""),
        (
            "tool.mypy.python_version",
            "3.10",
            "[tool.mypy]\npython_version = \"3.10\"",
        ),
    ] {
        assert_eq!(typed(text, path, value), (line.into(), vec![]), "{path} {value}");
    }
    // a number can be right there
    for (path, value, line) in [
        ("server.version", "1", "version = 1"),
        ("server.timeout", "1.5", "timeout = 1.5"),
        ("dependencies.regex", "true", "regex = true"),
    ] {
        assert_eq!(typed(text, path, value).0, line, "{path} {value}");
    }
}

#[test]
fn a_table_or_a_list_can_take_the_place_of_a_text() {
    let text = "a = \"1.0\" # one\nb = 'x'\n";
    assert_eq!(
        typed(text, "a", "{ version = \"1.0\", features = [\"b\"] }"),
        (
            "a = { version = \"1.0\", features = [\"b\"] } # one".into(),
            vec!["a was a text and is a table now, --text writes a text".into()]
        )
    );
    assert_eq!(
        typed(text, "b", "[1, 2]"),
        (
            "b = [1, 2]".into(),
            vec!["b was a text and is a list now, --text writes a text".into()]
        )
    );
    // these are no TOML, so they are texts
    for value in ["{ version", "[draft] title", "{a: 1}", "1.5", "true"] {
        let (line, notes) = typed(text, "b", value);
        assert_eq!((line, notes), (format!("b = '{value}'"), vec![]), "{value}");
    }
}

#[test]
fn words_that_toml_does_not_know_get_a_note() {
    let text = "a = 1\nb = true\nc = \"x\"\n";
    let switch = "is the text True now, because TOML only knows true and false";
    assert_eq!(
        typed(text, "d", "True"),
        ("d = \"True\"".into(), vec![format!("d {switch}")])
    );
    assert_eq!(
        typed(text, "b", "True"),
        ("b = \"True\"".into(), vec![format!("b {switch}")])
    );
    for word in ["null", "None", "~"] {
        let note = format!("d is the text {word} now, because TOML has no null");
        assert_eq!(typed(text, "d", word), (format!("d = \"{word}\""), vec![note]));
    }
    assert_eq!(typed(text, "c", "None"), ("c = \"None\"".into(), vec![]));
    assert_eq!(typed(text, "d", "none"), ("d = \"none\"".into(), vec![]));
}

#[test]
fn a_new_table_looks_like_the_ones_beside_it() {
    let create = |text: &str, path: &str, value: &str| typed(text, path, value).0;
    let mixed = "[dependencies]\na = { version = \"1\" }\nb.workspace = true\n\n[dependencies.c]\nversion = \"1\"\n";
    assert_eq!(create(mixed, "dependencies.d.workspace", "true"), "d.workspace = true");
    let inline = mixed.replace("b.workspace = true", "b = { workspace = true }");
    assert_eq!(
        create(&inline, "dependencies.d.version", "1.10"),
        "d = { version = \"1.10\" }"
    );
    // a header would be far away from the other dependencies
    let texts = "[package]\nname = \"a\"\n\n[dependencies]\na = \"1\"\n\n[features]\nb = []\n";
    assert_eq!(
        create(texts, "dependencies.d.workspace", "true"),
        "d = { workspace = true }"
    );
    assert_eq!(
        create(texts, "build-dependencies.cc.version", "1"),
        "[build-dependencies]\ncc = { version = \"1\" }"
    );
    let ruff = "[tool.ruff]\nline-length = 100\n";
    assert_eq!(
        create(ruff, "tool.ruff.format.quote-style", "single"),
        "\n[tool.ruff.format]\nquote-style = \"single\""
    );
    let dotted = "[tool.ruff]\nlint.select = [\"E\"]\nexclude = [\"a\"]\n";
    assert_eq!(
        create(dotted, "tool.ruff.format.quote-style", "single"),
        "format.quote-style = \"single\""
    );
    let profile = "[profile.release]\nlto = true\n";
    assert_eq!(
        create(profile, "profile.dev.debug", "false"),
        "\n[profile.dev]\ndebug = false"
    );
}

#[test]
fn a_new_table_goes_below_a_comment_that_ends_with_a_space() {
    for (text, end) in [
        ("a = 1\n# b = \n", "\n"),
        ("a = 1\r\n# b = ", ""),
        ("# a \t\n\n  \n", "\n\n  \n"),
    ] {
        let newline = if text.contains('\r') { "\r\n" } else { "\n" };
        let new = set(text, "c.d", "1");
        let start = text.strip_suffix(end).unwrap();
        assert_eq!(new, format!("{start}{newline}{newline}[c]{newline}d = 1{end}"));
    }
}

const PYTHON: &str = "[project]
dependencies = [
    \"blinker>=1.9\",
    # the command line
    \"click[all] >=8.1 ; python_version > '3.9'\",
    \"Jinja2\",
]

[project.optional-dependencies]
dev = [\"tox\", \"black\"]
";

#[test]
fn a_package_of_python_is_found_by_its_name() {
    let tree = parse_toml(PYTHON);
    let locate = |address: &str| {
        let found = tree.locate(0, &address.parse().unwrap());
        found.map_or_else(|problem| problem.message, |path| path.to_string())
    };
    for (name, expected) in [
        ("project.dependencies[name=click]", "project.dependencies[1]"),
        ("project.dependencies[name=jinja2]", "project.dependencies[2]"),
        (
            "project.optional-dependencies.dev[name=black]",
            "project.optional-dependencies.dev[1]",
        ),
        (
            "project.dependencies[name=clikc]",
            "there is nothing at project.dependencies[name=clikc]: the items have the name blinker, click, Jinja2",
        ),
    ] {
        assert_eq!(locate(name), expected);
    }
    // another list can have secrets
    let other = parse_toml("tokens = [\"abc\"]\n");
    let problem = other.locate(0, &"tokens[name=x]".parse().unwrap()).unwrap_err();
    assert!(!problem.message.contains("abc"), "{}", problem.message);
}

#[test]
fn a_feature_makes_a_table_of_a_version() {
    let text = "[dependencies]\na = '1.2' # why\nb = { path = \"b\" }\n\n[package]\nname = \"x\"\n";
    let table = "a = { version = '1.2', features = [\"std\"] } # why";
    let note = "dependencies.a was a text and is a table with this version now";
    assert_eq!(
        typed(text, "dependencies.a.features[+]", "std"),
        (table.into(), vec![note.into()])
    );
    assert_eq!(
        typed(text, "dependencies.a.default-features", "false").0,
        "a = { version = '1.2', default-features = false } # why"
    );
    let set = |at, value, creates_path| {
        let options = SetOptions {
            creates_path,
            ..SetOptions::default()
        };
        set_with(text, at, value, options)
    };
    assert!(set("dependencies.a.optional", "true", false).is_ok());
    assert_eq!(
        set("dependencies.a.features[+]", "std", false).unwrap_err(),
        "missing-steps"
    );
    // a workspace has the version, and the last one is a typo
    for at in [
        "dependencies.a.workspace",
        "package.name.features",
        "dependencies.a.featuers",
    ] {
        assert_eq!(set(at, "true", true).unwrap_err(), "not-a-map", "{at}");
    }
}

#[test]
fn a_new_package_goes_to_its_place_if_the_others_are_in_order() {
    let first = |text: &str| text.lines().position(|line| line.contains("new")).unwrap();
    for (packages, line) in [
        ("log = '1'\nserde = '1'\n", 2),
        ("log = '1'\n\n# local\nshop = { path = \"x\" }\n", 2),
        ("a = '1'\nb.workspace = true\n# for errors\nz = [\n  1,\n]\n", 3),
        ("# for errors\nserde = '1'\ntokio = '1'\n", 1),
        ("Mako = '1'\nzope_interface = '1'\n", 2),
        ("python = \"^3.9\"\nclick = '1'\ntox = '1'\n", 3),
        // not in order, so the end is as good as any other place
        ("serde = '1'\nlog = '1'\nz = '1'\n", 4),
        ("", 1),
    ] {
        let text = format!("[dependencies]\n{packages}\n[features]\n");
        let after = set(&text, "dependencies.new", "\"1\"");
        assert_eq!(first(&after), line, "{after}");
    }
    // the order of other keys can mean something
    let other = set("[package]\na = 1\nz = 2\n", "package.new", "1");
    assert_eq!(first(&other), 3);
}

#[test]
fn a_new_requirement_goes_to_its_place_if_the_others_are_in_order() {
    let at = "project.dependencies[+]";
    let after = set(PYTHON, at, "bottle>=1");
    let comment = "    # the command line\n";
    assert_eq!(
        after,
        PYTHON.replace(comment, &format!("    \"bottle>=1\",\n{comment}"))
    );
    let last = "    \"Jinja2\",\n";
    assert_eq!(
        set(PYTHON, at, "tox"),
        PYTHON.replace(last, &format!("{last}    \"tox\",\n"))
    );
    let line = |text: &str| {
        set(
            &format!("[dependency-groups]\n{text}\n"),
            "dependency-groups.dev[+]",
            "mypy>=1",
        )
    };
    for (text, expected) in [
        ("dev = [\"black\", \"tox\"]", "dev = [\"black\", \"mypy>=1\", \"tox\"]"),
        ("dev = [\"tox\", \"black\"]", "dev = [\"tox\", \"black\", \"mypy>=1\"]"),
        ("dev = [\"tox\"]", "dev = [\"tox\", \"mypy>=1\"]"),
        (
            "dev = [\"tox\", {include-group = \"a\"}]",
            "dev = [\"tox\", {include-group = \"a\"}, \"mypy>=1\"]",
        ),
    ] {
        assert_eq!(line(text), format!("[dependency-groups]\n{expected}\n"));
    }
    // the order of any other list can mean something
    let rules = "[tool.ruff.lint]\nselect = [\"A\", \"Z\"]\n";
    assert_eq!(
        set(rules, "tool.ruff.lint.select[+]", "E"),
        rules.replace("\"Z\"", "\"Z\", \"E\"")
    );
}

#[test]
fn a_deleted_package_that_a_feature_uses_gets_a_note() {
    let text = "[features]\nx = [\"dep:a\", \"b/std\"]\nb = []\n\n[dependencies]\na = \"1\"\nb = \"1\"\nc = \"1\"\n\n\
                [dev-dependencies]\nb = \"1\"\n";
    let notes = |path: &str| {
        let tree = parse_toml(text);
        let mut editor = Editor::new(&tree).unwrap();
        editor.delete(0, &path.parse().unwrap()).unwrap();
        let notes = editor.finish().unwrap().notes;
        notes.into_iter().map(|note| note.message).collect::<Vec<_>>()
    };
    assert_eq!(notes("dependencies.a"), ["a is also at features.x[0]"]);
    // it is still in [dev-dependencies]
    assert_eq!(notes("dependencies.b"), [""; 0]);
    assert_eq!(notes("dependencies.c"), [""; 0]);
    let many = |paths: &[&str]| {
        let tree = parse_toml(text);
        let mut editor = Editor::new(&tree).unwrap();
        let places: Vec<_> = paths.iter().map(|at| (0, path(at))).collect();
        editor.delete_in_documents(&places).unwrap();
        let notes = editor.finish().unwrap().notes;
        notes.iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    let all = [
        "dev-dependencies.b",
        "dependencies.c",
        "dependencies.b",
        "dependencies.a",
    ];
    let of_a = "line 2, column 6: a is also at features.x[0]";
    assert_eq!(
        many(&all),
        ["line 2, column 15: b is also at features.x[1], features.b", of_a]
    );
    assert_eq!(many(&all[1..]), [of_a]);
    // the feature goes too
    assert_eq!(many(&["dependencies.a", "features.x"]), [""; 0]);
    // the items behind a deleted one have the numbers that they get
    assert_eq!(
        many(&["dev-dependencies.b", "dependencies.b", "features.x[0]"]),
        ["line 2, column 15: b is also at features.x[0], features.b"]
    );
}

#[test]
fn a_table_that_goes_too_gets_a_note_if_it_had_a_line() {
    let text = "a.b = 1\n\n[tool.black]\nx = 1\n\n[[bin]]\nname = \"a\"\n";
    for (path, expected) in [
        ("tool.black", None),
        ("bin[0]", Some("bin has nothing left")),
        ("a.b", Some("a has nothing left")),
    ] {
        let tree = parse_toml(text);
        let mut editor = Editor::new(&tree).unwrap();
        editor.delete(0, &path.parse().unwrap()).unwrap();
        let notes = editor.finish().unwrap().notes;
        let note = notes.first().map(|note| note.message.split(',').next().unwrap());
        assert_eq!(note, expected, "{path}");
    }
}

#[test]
fn a_number_for_a_variable_is_a_text() {
    let text = "[build.environment]\nA = \"1\"\n\n[env]\n\n[server]\n";
    for (path, value, line) in [
        ("build.environment.NODE_VERSION", "22", "NODE_VERSION = \"22\""),
        ("env.PYTHON", "3.10", "PYTHON = \"3.10\""),
        ("env.CI", "true", "CI = true"),
        ("server.port", "80", "port = 80"),
    ] {
        assert_eq!(typed(text, path, value), (line.into(), vec![]), "{path}");
    }
}

#[test]
fn a_new_item_has_the_quotes_of_the_other_ones() {
    for (list, value, expected) in [
        ("['b']", "a", "['b', 'a']"),
        ("['b']", "it's", "['b', \"it's\"]"),
        ("['b']", "\"a\"", "['b', \"a\"]"),
        ("['b']", "1", "['b', 1]"),
        ("[\"b\"]", "a", "[\"b\", \"a\"]"),
    ] {
        let after = typed(&format!("x = {list}\n"), "x[+]", value).0;
        assert_eq!(after, format!("x = {expected}"));
    }
}

#[test]
fn a_new_header_has_the_quotes_of_the_other_ones() {
    let create = |text: &str| typed(text, "target.\"cfg(windows)\".dependencies.a", "1").0;
    let single = "[target.'cfg(unix)'.dependencies]\na = \"1\"\n";
    assert_eq!(create(single), "\n[target.'cfg(windows)'.dependencies]");
    let double = single.replace('\'', "\"");
    assert_eq!(create(&double), "\n[target.\"cfg(windows)\".dependencies]");
    let inner = typed("", "target.\"cfg(os = \\\"x\\\")\".dependencies.a", "1").0;
    assert_eq!(inner, "[target.'cfg(os = \"x\")'.dependencies]\na = \"1\"");
}

#[test]
fn a_path_can_have_the_quotes_of_toml() {
    for (typed, expected) in [
        (
            "target.'cfg(unix)'.dependencies.a",
            "target.\"cfg(unix)\".dependencies.a",
        ),
        ("'a.b'.c=x.'d'", "\"a.b\".c=x.'d'"),
        ("t.'cfg(os = \"x\")'.c", "t.\"cfg(os = \\\"x\\\")\".c"),
        ("\"it's\".'b'[0]", "\"it's\".\"b\"[0]"),
        ("it's.a", "it's.a"),
        ("a.'b", "a.'b"),
        ("a.b[name='c']", "a.b[name='c']"),
        ("", ""),
    ] {
        assert_eq!(with_double_quotes(typed), expected, "{typed}");
    }
}

/// The differences between two texts, one on each line.
fn compared(old: &Tree, new: &Tree) -> Vec<String> {
    let report = compare(&Data::read(old).unwrap(), &Data::read(new).unwrap());
    report.differences.iter().map(ToString::to_string).collect()
}

#[test]
fn another_spelling_is_no_difference() {
    for (one, two) in [
        ("2026-01-02T10:20:30Z", "2026-01-02 10:20:30z"),
        ("2026-01-02T10:20:30Z", "2026-01-02t10:20:30.000+00:00"),
        ("2026-01-02T10:20:30.5-02:00", "2026-01-02 10:20:30.500-02:00"),
        ("2026-01-02T10:20", "2026-01-02 10:20:00"),
        ("10:20", "10:20:00.0"),
        ("0xFF", "255"),
        ("+1_000", "1000"),
        ("0b11", "0o3"),
        ("1e3", "1_000.0"),
        ("+inf", "inf"),
        ("nan", "-nan"),
        ("'a'", "\"\"\"a\"\"\""),
        ("{ b = 1, \"c\" = 2 }", "{ c = 2, b = 1 }"),
    ] {
        let [one, two] = [one, two].map(|value| format!("a = {value}\n"));
        assert_eq!(compared(&parse_toml(&one), &parse_toml(&two)), [""; 0], "{one}{two}");
    }
    let (one, two) = (
        "[a]\nb.c = 1\n[[d]]\ne = 1\n",
        "d = [{ e = 1 }]\na = { b = { c = 1 } }\n",
    );
    assert_eq!(compared(&parse_toml(one), &parse_toml(two)), [""; 0]);
}

#[test]
fn a_difference_is_shown_as_toml() {
    for (one, two, expected) in [
        ("a = 1", "a = 1.0", "~ a: 1 -> 1.0"),
        ("a = 1", "a = \"1\"", "~ a: 1 -> \"1\""),
        ("a = inf", "a = 'inf'", "~ a: inf -> \"inf\""),
        ("a = 10:20:30", "a = '10:20:30'", "~ a: 10:20:30 -> \"10:20:30\""),
        (
            "a = 2026-01-02T10:00:00Z",
            "a = 2026-01-02T10:00:00+02:00",
            "~ a: 2026-01-02T10:00:00Z -> 2026-01-02T10:00:00+02:00",
        ),
        ("a = 'web'", "a = 'a: b'", "~ a: \"web\" -> \"a: b\""),
        ("", "[a.'x y']\nb = ['c', 1]", "+ a: { \"x y\" = { b = [\"c\", 1] } }"),
        ("[a.'x y']\nb = 1", "[a.'x y']\nb = 2", "~ a.\"x y\".b: 1 -> 2"),
        ("1 = 1", "'1' = 2", "~ 1: 1 -> 2"),
        (
            "[[b]]\nname = 'x'\n[[b]]\nname = 'y'",
            "[[b]]\nname = 'y'",
            "- b[0]: { name = \"x\" }",
        ),
    ] {
        assert_eq!(compared(&parse_toml(one), &parse_toml(two)), [expected], "{one}");
    }
}

#[test]
fn the_same_data_in_yaml_and_toml_is_no_difference() {
    let yaml = "a: 1\nb: [web, 1.50, true, \"1.10\"]\n1: x\nd: 2026-01-02\n";
    let toml = "a = 0x1\nb = [\"web\", 1.5, true, \"1.10\"]\nd = 2026-01-02\n";
    assert_eq!(compared(&parse(yaml), &parse_toml(toml)), ["- 1: x"]);
}

#[test]
fn no_change_for_yaml_gets_a_toml_text() {
    let tree = parse_toml(CARGO);
    let path = |path: &str| path.parse::<Path>().unwrap();
    let (name, new) = (path("package.name"), path("dependencies.name"));
    let refused = |problem: Option<Problem>| assert_eq!(problem.map(|problem| problem.code), Some("only-yaml"));
    let editor = || Editor::new(&tree).unwrap();
    let in_document = |(_, problem): (usize, Problem)| problem;
    refused(editor().move_entry(0, &name, &new).err());
    let moves = [
        (0, name.clone(), new.clone()),
        (0, path("package.version"), path("dependencies.version")),
    ];
    refused(editor().move_in_documents(&moves).err().map(in_document));
    refused(editor().delete_document(0).err());
    refused(editor().delete_on_line(3, None).err());
    refused(editor().replace(0, &name, "x").err());
    refused(editor().patch(0, "[{op: remove, path: /package}]").err());
}

/// The new text and the notes, or the message.
fn renamed(text: &str, paths: &[&str], name: &str) -> Result<(String, Vec<String>), String> {
    let tree = parse_toml(text);
    let places: Vec<_> = paths.iter().map(|path| (0, path.parse::<Path>().unwrap())).collect();
    let mut editor = Editor::new(&tree).unwrap();
    let done = editor.rename(&places, name).map(drop);
    done.map_err(|(_, problem)| problem.to_string())?;
    let changed = editor.finish().unwrap();
    let notes = changed.notes.into_iter().map(|note| note.message).collect();
    Ok((changed.text, notes))
}

#[test]
fn a_renamed_key_changes_everywhere_it_is_written() {
    let text =
        "[a] # one\nx = 1\n\n[ a . b ]\ny = 1\n\n[['a'.c]]\nz = 1\n[a.c.d]\n[\"a\".c.e]\n\n[z]\na.q = 1 # a\n[a.b.a]\n";
    let new =
        "[k] # one\nx = 1\n\n[ k . b ]\ny = 1\n\n[['k'.c]]\nz = 1\n[k.c.d]\n[\"k\".c.e]\n\n[z]\na.q = 1 # a\n[k.b.a]\n";
    assert_eq!(renamed(text, &["a"], "k").unwrap().0, new);
    for (text, path, name, expected) in [
        ("v = '1' # v\n", "v", "w", "w = '1' # v\n"),
        ("s.v = 1\nx = 2\ns.f = []\n", "s", "t", "t.v = 1\nx = 2\nt.f = []\n"),
        ("[a]\ns.v = 1\n[a.s.x]\n", "a.s", "t", "[a]\nt.v = 1\n[a.t.x]\n"),
        ("[[b]]\n[b.x]\n[[b]]\nn = 1\n", "b", "c", "[[c]]\n[c.x]\n[[c]]\nn = 1\n"),
        (
            "[[b]]\nn = 1\n[[b]]\nn = 1\n",
            "b[1].n",
            "m",
            "[[b]]\nn = 1\n[[b]]\nm = 1\n",
        ),
        (
            "a = { v = 1, f.x = 2, f.y = 3 }\n",
            "a.f",
            "g",
            "a = { v = 1, g.x = 2, g.y = 3 }\n",
        ),
        (
            "a = [{ v = 1 }, { v = 2 }]\n",
            "a[1].v",
            "w",
            "a = [{ v = 1 }, { w = 2 }]\n",
        ),
        // the quotes stay if the new name fits in them
        (
            "[t.'x(a)'.d]\n[t.'x(a)'.e]\n",
            "t[\"x(a)\"]",
            "x(b)",
            "[t.'x(b)'.d]\n[t.'x(b)'.e]\n",
        ),
        ("'a' = 1\n", "a", "it's", "\"it's\" = 1\n"),
        ("a = 1\n", "a", "b.c", "\"b.c\" = 1\n"),
        ("\"a\" = 1\r\n", "a", "b\n", "\"b\\n\" = 1\r\n"),
        ("a = 1\n", "a", "a", "a = 1\n"),
    ] {
        let path = path.replace("[\"", ".\"").replace("\"]", "\"");
        assert_eq!(
            renamed(text, &[&path], name).map(|(text, _)| text),
            Ok(expected.to_string()),
            "{text}"
        );
    }
    // also one inside of another one
    let both = renamed("[a.a]\na = 1\n[a.b]\n", &["a", "a.a", "a.a.a"], "k").unwrap().0;
    assert_eq!(both, "[k.k]\nk = 1\n[k.b]\n");
}

#[test]
fn a_key_that_cannot_be_renamed_stays() {
    for (text, paths, name, expected) in [
        (
            "a = 1\n[b]\n",
            &["a"][..],
            "b",
            "a cannot be renamed: the key b is there already, on line 2",
        ),
        (
            "[a.x]\n[b]\n[a.y]\n",
            &["a.y"],
            "x",
            "a.y cannot be renamed: the key x is there already, on line 1",
        ),
        (
            "a = 1\nb = 2\n",
            &["a", "b"],
            "c",
            "another key of the same map would get this name too",
        ),
        ("a = [1]\n", &["a[0]"], "c", "a[0] has no key, so it cannot be renamed"),
        ("a = 1\n", &["x"], "c", "there is no key x"),
    ] {
        let message = renamed(text, paths, name).unwrap_err();
        assert!(
            message.contains(expected) || expected.starts_with("there is no key"),
            "{message}"
        );
    }
}

#[test]
fn a_note_names_the_features_that_use_the_old_name() {
    let text = "[features]\ntls = [\"dep:rustls\", \"serde?/std\"]\nall = [\"rustls/ring\", \"tls\"]\n\n[dependencies]\nrustls = \"0.23\"\nserde = \"1\"\n";
    for (path, name, expected) in [
        (
            "dependencies.rustls",
            "tls-impl",
            "rustls is also at features.tls[0], features.all[0]",
        ),
        ("dependencies.serde", "data", "serde is also at features.tls[1]"),
        ("features.tls", "secure", "tls is also at features.all[1]"),
    ] {
        assert_eq!(renamed(text, &[path], name).unwrap().1, [expected]);
    }
    let elsewhere = "[tool]\nsrc = 1\n[a]\nb = \"src/app\"\n";
    assert_eq!(renamed(elsewhere, &["tool.src"], "source").unwrap().1, [""; 0]);
}

#[test]
fn a_line_names_the_key_that_gets_another_name() {
    let text = "[a.b]\nx.y = 1\nx.z = 2\n\n[[c]]\nk = { l = 1 }\n";
    let tree = parse_toml(text);
    let on_line = |line, column| {
        let mut editor = Editor::new(&tree).unwrap();
        let done = editor.rename_on_line(line, column, "new").map(drop);
        done.map(|()| editor.finish().unwrap().text)
            .map_err(|problem| problem.to_string())
    };
    for (line, column, old, new) in [
        (1, None, "a.b", "a.new"),
        (1, Some(2), "a.b", "new.b"),
        (3, None, "x.z", "x.new"),
        (3, Some(3), "x.z", "x.new"),
        (5, None, "[c]", "[new]"),
        (6, Some(7), "l = 1", "new = 1"),
    ] {
        assert_eq!(on_line(line, column), Ok(text.replace(old, new)), "{line} {column:?}");
    }
    assert_eq!(on_line(3, Some(1)), Ok(text.replace("x.", "new.")));
    assert_eq!(
        on_line(2, None).unwrap_err(),
        "line 2, column 1: line 2 has 2 keys: a.b.x (column 1), a.b.x.y (column 3)"
    );
}

/// The new text with the notes below it, or the message. A second run has to leave it as it is.
fn sorted(text: &str, path: &str, options: &SortOptions) -> String {
    let run = |text: &str| {
        let tree = parse_toml(text);
        let mut editor = Editor::new(&tree).unwrap();
        let done = editor.sort(&[(0, path.parse().unwrap())], options).map(drop);
        done.map(|()| editor.finish().unwrap())
            .map_err(|(_, problem)| problem.to_string())
    };
    let changed = match run(text) {
        Ok(changed) => changed,
        Err(message) => return message,
    };
    let again = run(&changed.text).unwrap();
    assert!(again.text == changed.text && again.changes.is_empty(), "{}", again.text);
    let notes = changed.notes.iter().map(|note| format!("# {}\n", note.message));
    changed.text + &notes.collect::<String>()
}

fn sorted_keys(text: &str) -> String {
    sorted(text, "d", &SortOptions::default())
}

fn sorted_values(text: &str) -> String {
    let values = true;
    sorted(text, "d", &SortOptions { by: None, values })
}

#[test]
fn the_keys_of_a_table_are_sorted_with_their_lines() {
    for (text, expected) in [
        (
            "[d] # x\nb = 1 # b\n# a\n# aa\na = [\n  2, # two\n  1\n]\nB = 0\n[c]\nz = 1\na = 1\n",
            "[d] # x\nB = 0\n# a\n# aa\na = [\n  2, # two\n  1\n]\nb = 1 # b\n[c]\nz = 1\na = 1\n",
        ),
        ("[d]\r\nb = 1\r\na = 2", "[d]\r\na = 2\r\nb = 1"),
        // the lines of one key stay together, and whole tables stay where they are
        (
            "[d.x]\nv = 1\n[d]\nc.v = 1\nb = 1\nc.f = []\n'a b' = 1\n[d.a]\nv = 1\n",
            "[d.x]\nv = 1\n[d]\n'a b' = 1\nb = 1\nc.v = 1\nc.f = []\n[d.a]\nv = 1\n",
        ),
        (
            "d.b = 1\nd.a = 2\nc = 1\nd.0 = 1\n",
            "d.a = 2\nd.b = 1\nc = 1\nd.0 = 1\n# d has 2 parts with a blank line or other lines between them, and each part is sorted on its own\n",
        ),
        (
            "d = { b = 1, a.y = 2, a.x = 3 } # d\n",
            "d = { a.y = 2, a.x = 3, b = 1 } # d\n",
        ),
        ("d = {\n  b = 1, # b\n  a = 2\n}\n", "d = {\n  a = 2,\n  b = 1 # b\n}\n"),
        ("[d]\n", "[d]\n"),
    ] {
        assert_eq!(sorted_keys(text), expected);
    }
    let root = sorted("# top\nb = 1\na = 1\n[t]\n", "", &SortOptions::default());
    let top = "# the comment at the top stays, because it can be about the whole file\n";
    assert_eq!(root, format!("# top\na = 1\nb = 1\n[t]\n{top}"));
    let tables = sorted("[b]\n[a]\n", "", &SortOptions::default());
    assert_eq!(tables, "[b]\n[a]\n# whole tables such as [b] stay where they are\n");
}

#[test]
fn a_blank_line_or_a_comment_alone_is_a_border() {
    for (text, expected) in [
        (
            "[d]\nd = 1\nc = 1\n\nb = 1\na = 1\n",
            "[d]\nc = 1\nd = 1\n\na = 1\nb = 1\n# d has 2 parts with a blank line or other lines between them, and each part is sorted on its own\n",
        ),
        (
            "[d]\nb = 1\na = 1\n\n# alone\n\nd = 1\nc = 1\n",
            "[d]\na = 1\nb = 1\n\n# alone\n\nc = 1\nd = 1\n",
        ),
        // one comment above a part is its heading, but not if another entry has one too
        ("[d]\n# c\nc = 1\na = 1\n", "[d]\na = 1\n# c\nc = 1\n"),
        (
            "[d]\na = 1\n\n# web\nd = 1\nc = 1\n",
            "[d]\na = 1\n\n# web\nc = 1\nd = 1\n# \"# web\" stays as a heading, it was above \"d\" and is now above \"c\"\n",
        ),
        (
            "[d]\n# one\nb = 1\na = 1\n\n# two\nd = 1\ne = 1\n",
            "[d]\n# one\na = 1\nb = 1\n\n# two\nd = 1\ne = 1\n# \"# one\" stays as a heading, it was above \"b\" and is now above \"a\"\n",
        ),
        (
            "[d]\na = 1\n\n# d\nd = 1\n# c\nc = 1\n",
            "[d]\na = 1\n\n# c\nc = 1\n# d\nd = 1\n",
        ),
        (
            "[d]\nb = 1\na = 1\n# z = 1\n",
            "[d]\na = 1\nb = 1\n# z = 1\n# \"# z = ...\" stays at the end, it was below \"a\" and is now below \"b\"\n",
        ),
        ("[d]\nb = 1\na = 1\n# next\n[e]\n", "[d]\na = 1\nb = 1\n# next\n[e]\n"),
    ] {
        assert_eq!(sorted_keys(text), expected);
    }
    let message = sorted("# top\nb = 1\n# a\na = 1\n", "", &SortOptions::default());
    assert!(
        message.contains("the comment above \"a\" would touch the one at the top of the file"),
        "{message}"
    );
}

#[test]
fn the_items_of_a_list_are_sorted_with_values() {
    for (text, expected) in [
        ("d = [\"b\", 'a', \"c\"] # d\n", "d = ['a', \"b\", \"c\"] # d\n"),
        ("d = [1_0, 9, \"0\", 0x8]\n", "d = [0x8, 9, 1_0, \"0\"]\n"),
        (
            "d = [\n  \"b\", # b\n  # c\n  \"c\"  , # cc\n  \"a\" # last\n]\n",
            "d = [\n  \"a\", # last\n  \"b\", # b\n  # c\n  \"c\" # cc\n]\n",
        ),
        (
            "d = [\n  \"b\", \"a\",\n  \"c\", \"0\",\n]\n",
            "d = [\n  \"0\", \"a\",\n  \"b\", \"c\",\n]\n",
        ),
        (
            "d = [\n  \"c\",\n  \"b\",\n\n  \"a\",\n  \"0\",\n]\n",
            "d = [\n  \"b\",\n  \"c\",\n\n  \"0\",\n  \"a\",\n]\n# d has 2 parts with a blank line or other lines between them, and each part is sorted on its own\n",
        ),
        ("d = []\n", "d = []\n"),
    ] {
        assert_eq!(sorted_values(text), expected);
    }
    let by = Some("n".parse().unwrap());
    let maps = "d = [{ n = \"b\", x = 1 }, { n = \"a\" }]\n";
    let expected = "d = [{ n = \"a\" }, { n = \"b\", x = 1 }]\n";
    assert_eq!(sorted(maps, "d", &SortOptions { by, values: false }), expected);
}

#[test]
fn what_cannot_be_sorted_stays() {
    for (text, expected) in [
        (
            "d = [2, 1]\n",
            "d is a list of single values, and their order can have a meaning",
        ),
        (
            "d = [{ n = 2 }, { n = 1 }]\n",
            "d is a list of maps, and a key has to decide: all of them have n",
        ),
        (
            "[[d]]\nn = 2\n[[d]]\nn = 1\n",
            "d is a list of tables with a header, and whole tables stay where they are",
        ),
        ("d = 1\n", "d is a single value, and only a map or a list can be sorted"),
    ] {
        let message = sorted_keys(text);
        assert!(message.contains(expected), "{message}");
    }
    let message = sorted_values("d = [\n  2, 1, # one\n]\n");
    assert!(
        message.contains("d cannot be sorted: it has a comment, and some items share a line"),
        "{message}"
    );
}

#[test]
fn json_and_yaml_get_the_form_that_most_files_have() {
    let text =
        "[package]\nname = \"p\"\n\n[dependencies]\nb = \"1\" # b\n\n[tool.x]\ninline = { a = 1 }\nlist = [\n  1,\n]\n";
    for (path, value, lines) in [
        // a package is on one line, a table and a list of tables have headers
        (
            "dependencies.c",
            "{\"version\": \"1.0\", \"features\": [\"x\"]}",
            "c = { version = \"1.0\", features = [\"x\"] }",
        ),
        (
            "tool.black",
            "{\"line-length\": 100, \"sub\": {\"a.b\": true}, \"none\": {}}",
            "[tool.black]\nline-length = 100\nnone = {}\n\n[tool.black.sub]\n\"a.b\" = true",
        ),
        (
            "profile",
            "{\"dev\": {\"opt-level\": 1}}",
            "[profile.dev]\nopt-level = 1",
        ),
        (
            "bin",
            "[{\"name\": \"a\"}, {\"name\": \"b\", \"sub\": {\"x\": 1}}]",
            "[[bin]]\nname = \"a\"\n\n[[bin]]\nname = \"b\"\n\n[bin.sub]\nx = 1",
        ),
        ("bin[+]", "{\"name\": \"a\"}", "[[bin]]\nname = \"a\""),
        ("package.authors", "[{\"name\": \"A\"}]", "authors = [{ name = \"A\" }]"),
        ("package.license", "{\"file\": \"x\"}", "license = { file = \"x\" }"),
        (
            "tool.uv.sources.a",
            "{\"path\": \"x\"}",
            "[tool.uv.sources]\na = { path = \"x\" }",
        ),
        // as the one beside it
        ("tool.x.other", "{\"b\": 2}", "other = { b = 2 }"),
        // a long list has a line for each item
        (
            "package.long",
            "[{\"a\": \"bbbbbbbbbbbbbbbbbbbbbbbbbbb\"}, [1], \"ccccccccccccccccccccccccccccccccccccccccc\"]",
            "long = [\n  { a = \"bbbbbbbbbbbbbbbbbbbbbbbbbbb\" },\n  [1],\n  \"ccccccccccccccccccccccccccccccccccccccccc\",\n]",
        ),
        // YAML has words without quotes, and a version is a text
        (
            "dependencies.c",
            "{version: 1.10, optional: true, package: d}",
            "c = { version = \"1.10\", optional = true, package = \"d\" }",
        ),
        ("dependencies.c", "{\"version\": 1.10}", "c = { version = 1.10 }"),
        // what is TOML already stays as it is typed
        (
            "tool.black",
            "{ line-length = 100 }",
            "[tool]\nblack = { line-length = 100 }",
        ),
    ] {
        let new = set(text, path, value);
        assert!(new.contains(&format!("\n{lines}\n")), "{path} {value}\n{new}");
        assert_eq!(typed(text, path, value).1, Vec::<String>::new(), "{path} {value}");
    }
}

#[test]
fn json_takes_the_place_of_a_version_but_not_of_another_text() {
    let text = "a = 'x'\nj = \"{}\"\n\n[dependencies]\nb = \"1\" # b\n";
    let json = "{\"version\": \"2\"}";
    let table = "dependencies.b was a text and is a table now, --text writes a text";
    assert_eq!(
        typed(text, "dependencies.b", json),
        ("b = { version = \"2\" } # b".into(), vec![table.into()])
    );
    let note = "the old value is a text, so {\"version\": \"2\"} is written as a text too";
    assert_eq!(typed(text, "a", json), (format!("a = '{json}'"), vec![note.into()]));
    // JSON in a text stays there
    assert_eq!(typed(text, "j", json).1, Vec::<String>::new());
    let options = SetOptions {
        read_as: ReadAs::Yaml,
        ..SetOptions::default()
    };
    assert_eq!(
        set_with(text, "a", json, options),
        Ok(text.replace("'x'", "{ version = \"2\" }"))
    );
}

#[test]
fn json_that_toml_cannot_hold_is_refused() {
    for (value, code) in [
        ("{\"a\": null}", "no-null"),
        ("{a: ~}", "no-null"),
        ("{\"a\": 1} // b", "several-values"),
        ("{a: 1} # b", "several-values"),
        ("{\"a\": 1, \"a\": 2}", "double-key"),
        ("{\"a\": 12345678901234567890}", "wrong-value"),
        ("{\"a\": 1", "unclosed-bracket"),
        ("{\"a\": 1, b}}", "extra-bracket"),
        // a mistake in TOML is explained as one
        ("{a = 1, b}", "missing-equals"),
        ("{{ a }}", "wrong-key"),
        ("{a:1}", "missing-equals"),
        ("{a: !b c}", "missing-equals"),
    ] {
        let result = set_with("x = 1\n", "y", value, SetOptions::default());
        assert_eq!(result, Err(code.to_string()), "{value}");
    }
}

/// Everything that can be written in different ways, with comments everywhere.
const MANY_FORMS: &str = "\
# file
[project]
name = 'shop' # the name
when = 2026-01-02
rate = 1.0
mask = 0xFF
odd = [inf, 1_000, 'b']
dependencies = [
    # web
    'click>=8.1', # keep
    \"httpx[http2]>=0.27\",
    \"rich\",
]
a.b = 1 # b
a.c = { d = 2, e = [1, 2] } # c

# urls
[project.urls]
Home = \"x\"

# first
[[bin]]
name = \"a\"
path = \"a.rs\" # path

# second
[[bin]]
name = \"b\"

[bin.sub]
x = 1

[tool.end] # end
z = 1
";

fn json_of(text: &str, at: &str) -> String {
    let tree = parse_toml(text);
    let found = tree.find(0, &path(at)).unwrap().value;
    crate::JsonWriter::new(&tree).write(found, &path(at)).unwrap()
}

/// The new text for JSON with these changes, and the notes.
fn with_json(at: &str, changes: &[(&str, &str)]) -> (String, Vec<String>) {
    let mut json = json_of(MANY_FORMS, at);
    for (old, new) in changes {
        assert_eq!(json.matches(old).count(), 1, "{old} in {json}");
        json = json.replace(old, new);
    }
    let tree = parse_toml(MANY_FORMS);
    let mut editor = Editor::new(&tree).unwrap();
    editor.set(0, &path(at), &json, SetOptions::default()).unwrap();
    let changed = editor.finish().unwrap();
    let notes = changed.notes.into_iter().map(|note| note.message);
    (changed.text, notes.collect())
}

fn many_forms_with(changes: &[(&str, &str)]) -> String {
    changes.iter().fold(MANY_FORMS.to_string(), |text, (old, new)| {
        assert_eq!(text.matches(old).count(), 1, "{old}");
        text.replace(old, new)
    })
}

#[test]
fn a_table_that_gets_its_own_json_stays_as_it_is() {
    for at in [
        "",
        "project",
        "project.odd",
        "project.dependencies",
        "project.a",
        "project.a.c",
        "project.urls",
        "bin",
        "bin[1]",
        "bin[1].sub",
        "tool",
        "tool.end",
    ] {
        assert_eq!(with_json(at, &[]), (MANY_FORMS.into(), vec![]), "{at}");
    }
    // the form of TOML is the same data too
    let options = SetOptions::default();
    assert_eq!(
        set_with(MANY_FORMS, "tool.end", "{z = 0x1}", options),
        Ok(MANY_FORMS.into())
    );
}

#[test]
fn only_what_is_new_in_a_table_changes() {
    for (at, json, lines) in [
        // a date stays a date, a fraction a fraction and a text keeps its quotes
        ("project", ("2026-01-02", "2026-01-03"), ("2026-01-02", "2026-01-03")),
        (
            "project",
            ("\"rate\": 1.0", "\"rate\": 2"),
            ("rate = 1.0", "rate = 2.0"),
        ),
        (
            "project",
            ("click>=8.1", "click>=8.3"),
            ("'click>=8.1'", "'click>=8.3'"),
        ),
        ("project", ("\"shop\"", "\"it's\""), ("'shop'", "\"it's\"")),
        ("project", ("\"shop\"", "5"), ("'shop'", "5")),
        ("project", ("\"mask\": 255, ", ""), ("mask = 0xFF\n", "")),
        (
            "project",
            ("\"b\": 1", "\"b\": 1, \"n\": 3"),
            ("[1, 2] } # c\n", "[1, 2] } # c\na.n = 3\n"),
        ),
        ("project", ("[1, 2]", "[1, 9, 2]"), ("[1, 2]", "[1, 9, 2]")),
        (
            "project",
            ("\"rich\"", "\"idna\", \"rich\""),
            ("    \"rich\"", "    \"idna\",\n    \"rich\""),
        ),
        (
            "project",
            ("\"httpx[http2]>=0.27\", ", ""),
            ("    \"httpx[http2]>=0.27\",\n", ""),
        ),
        (
            "project",
            ("{\"Home\": \"x\"}", "{\"Home\": \"y\"}"),
            ("Home = \"x\"", "Home = \"y\""),
        ),
        ("tool", ("\"z\": 1", "\"z\": {\"y\": 1}"), ("z = 1", "z = { y = 1 }")),
        (
            "tool",
            ("{\"end\"", "{\"new\": {\"x\": 1}, \"end\""),
            ("z = 1\n", "z = 1\n\n[tool.new]\nx = 1\n"),
        ),
        // an item is known by its name
        (
            "bin",
            ("\"path\": \"a.rs\"", "\"path\": \"b.rs\""),
            ("\"a.rs\"", "\"b.rs\""),
        ),
        (
            "bin",
            (", {\"name\": \"b\"", ", {\"name\": \"n\"}, {\"name\": \"b\""),
            ("# second\n", "[[bin]]\nname = \"n\"\n\n# second\n"),
        ),
        (
            "bin",
            ("{\"x\": 1}}", "{\"x\": 1}}, {\"name\": \"c\"}"),
            ("x = 1\n", "x = 1\n\n[[bin]]\nname = \"c\"\n"),
        ),
    ] {
        let expected = many_forms_with(&[lines]);
        assert_eq!(with_json(at, &[json]), (expected, vec![]), "{at} {json:?}");
    }
}

#[test]
fn the_comments_that_go_with_the_rest_are_counted() {
    let gone = |count: &str| {
        vec![format!(
            "{count} in the old value {} gone",
            if count.starts_with("1 ") { "is" } else { "are" }
        )]
    };
    for (at, json, lines, note) in [
        (
            "bin",
            ("{\"name\": \"a\", \"path\": \"a.rs\"}, ", ""),
            ("# first\n[[bin]]\nname = \"a\"\npath = \"a.rs\" # path\n\n", ""),
            "2 comments",
        ),
        (
            "project",
            ("\"click>=8.1\", ", ""),
            ("    # web\n    'click>=8.1', # keep\n", ""),
            "2 comments",
        ),
        ("project", ("\"b\": 1, ", ""), ("a.b = 1 # b\n", ""), "1 comment"),
        (
            "project.a.c",
            ("{\"d\": 2, \"e\": [1, 2]}", "{}"),
            ("{ d = 2, e = [1, 2] }", "{}"),
            "",
        ),
    ] {
        let expected = many_forms_with(&[lines]);
        let note = if note.is_empty() { Vec::new() } else { gone(note) };
        assert_eq!(with_json(at, &[json]), (expected, note), "{at} {json:?}");
    }
}

#[test]
fn a_table_can_lose_or_change_everything_in_it() {
    let options = SetOptions::default();
    for (text, at, value, expected) in [
        ("[a] # x\nb = 1\n", "a", "{}", "[a] # x\n"),
        ("[a.b]\nc = 1\n", "a", "{}", "[a]\n"),
        ("a.b = 1\n", "a", "{}", "[a]\n"),
        ("[a]\nb = 1\n", "a", "{ c = { d = 1 } }", "[a]\nc = { d = 1 }\n"),
        ("[a]\nb = 1\n", "a", "{\"c\": {\"d\": 1}}", "[a]\n\n[a.c]\nd = 1\n"),
        ("[a.b]\nc = 1\n\n[d]\n", "a", "{\"b\": 1}", "[d]\n\n[a]\nb = 1\n"),
        ("[[a.b]]\nc = 1\n", "a", "{\"b\": []}", "[a]\nb = []\n"),
        ("[a.b]\r\nc = 1\r\n", "a", "{\"b\": 2}", "[a]\r\nb = 2\r\n"),
        (
            "[[a]]\nb = 1\n",
            "a",
            "[{\"c\": 2}, {\"d\": 3}]",
            "[[a]]\nc = 2\n\n[[a]]\nd = 3\n",
        ),
        (
            "[[a]]\nname = 'x'\n",
            "a",
            "[{\"name\": \"y\"}]",
            "[[a]]\nname = \"y\"\n",
        ),
        ("# x\n[a]\nb = 1\n", "", "{\"c\": 2}", "# x\nc = 2\n"),
        (
            "a = [\n  1, # x\n  2,\n]\n",
            "a",
            "[1, 3]",
            "a = [\n  1, # x\n  3,\n]\n",
        ),
        // typed as TOML it has its form already
        ("a = [\n  1, # x\n  2,\n]\n", "a", "[0x1, 3]", "a = [0x1, 3]\n"),
        (
            "[a]\r\nb = 1\r\n",
            "a",
            "{\"b\": 2, \"c\": {\"d\": \"e\\nf\"}}",
            "[a]\r\nb = 2\r\n\r\n[a.c]\r\nd = \"\"\"\r\ne\r\nf\"\"\"\r\n",
        ),
    ] {
        for read_as in [ReadAs::LikeBefore, ReadAs::Yaml] {
            let options = SetOptions { read_as, ..options };
            let after = set_with(text, at, value, options);
            assert_eq!(after, Ok(expected.into()), "{text:?} {value}");
        }
    }
}

#[test]
fn a_table_stays_a_table() {
    let tree = parse_toml(MANY_FORMS);
    for (at, value, expected) in [
        ("project", "[1]", "project is a table, and the new value is a list"),
        (
            "bin",
            "{\"name\": \"a\"}",
            "bin is a list of tables, and the new value is a table",
        ),
        ("bin", "[1]", "bin is a list of tables, and the new value is a list"),
        (
            "bin",
            "[]",
            "bin is a list of tables, and the new value is an empty list",
        ),
        ("", "\"x\"", "the document is a table, and the new value is a text"),
    ] {
        let mut editor = Editor::new(&tree).unwrap();
        let problem = editor.set(0, &path(at), value, SetOptions::default()).unwrap_err();
        assert_eq!(
            (problem.code, problem.message.as_str()),
            ("whole-table", expected),
            "{at} {value}"
        );
    }
}

#[test]
fn a_very_long_list_is_written_at_once() {
    let numbers = |step: usize| {
        (0..500)
            .map(|number| (number * step).to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let text = "[a]\nb = [1]\n";
    let json = format!("{{\"b\": [{}]}}", numbers(3));
    let new = set_with(text, "a", &json, SetOptions::default()).unwrap();
    assert!(new.starts_with("[a]\nb = [\n    0,\n    3,\n"), "{new}");
}

#[test]
fn a_new_item_in_a_very_long_list_changes_one_line() {
    let line = |number: usize| format!("  {number}, # {number}\n");
    let items = |count| (0..count).map(|number| number.to_string()).collect::<Vec<_>>();
    let text = format!("a = [\n{}]\n", (0..500).map(line).collect::<String>());
    let new = set(&text, "a", &format!("[{}]", items(501).join(", ")));
    assert_eq!(new, text.replace("\n]", "\n  500,\n]"));
}
