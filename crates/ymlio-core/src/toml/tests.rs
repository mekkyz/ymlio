use super::parse_toml;
use crate::Path;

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

fn get(text: &str, at: &str) -> String {
    let shown = parse_toml(text).valid().unwrap().get(0, &path(at)).unwrap();
    shown.single.unwrap_or(shown.text)
}

#[test]
fn a_table_in_several_places_is_shown_as_one() {
    let text = "[a.b]\nx = 1\n\n[c]\ny = 2\n\n[a]\nz = 3\n\n[a.d]\n";
    assert_eq!(get(text, "a"), "z = 3\n\n[b]\nx = 1\n\n[d]\n");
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
