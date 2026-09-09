//! `set --stdin`, for a value that nobody should see.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const YAML: &str = "db: # main\n  password: old1\n  port: 80\n  hosts: [a, b]\n";

fn place() -> Workplace {
    Workplace::new(&[
        ("a.yml", YAML),
        ("a.json", "{\n  \"password\": \"old1\", // main\n  \"port\": 80\n}\n"),
        ("a.toml", "[db]\npassword = 'old1' # main\n"),
        (".env", "PASSWORD=old1 # main\nPORT=80\n"),
        ("a.ini", "[db]\npassword = old1\n"),
        ("k8s/a.yml", "password: old1\n"),
        ("k8s/b.yml", "password: old2\n"),
    ])
}

#[test]
fn the_value_is_a_text_in_every_kind_of_file() {
    let place = place();
    for (name, path, value, expected) in [
        ("a.yml", "db.password", "0123", "password: \"0123\"\n"),
        ("a.yml", "db.password", "pw #1", "password: \"pw #1\"\n"),
        ("a.yml", "db.password", "\"pw\"", "password: \"\\\"pw\\\"\"\n"),
        ("a.yml", "db.new", "*x", "new: \"*x\"\n"),
        ("a.yml", "db.port", "81", "port: \"81\"\n"),
        ("a.json", "password", "a\"b", "\"password\": \"a\\\"b\", // main\n"),
        ("a.toml", "db.password", "a b", "password = 'a b' # main\n"),
        (".env", "PASSWORD", "a b", "PASSWORD='a b' # main\n"),
        (".env", "NEW", "1", "PORT=80\nNEW=1\n"),
        ("a.ini", "db.password", "a b", "password = a b\n"),
    ] {
        place
            .run_with(value, &["set", name, path, "--stdin"])
            .says(0, &["changed"]);
        let text = place.read(name);
        assert!(text.contains(expected), "{name} {path} {value}: {text}");
    }
    place.run_with("x", &["set", "a.yml:2", "--stdin"]).says(0, &[]);
    assert!(
        place.read("a.yml").contains("password: \"x\"\n"),
        "{}",
        place.read("a.yml")
    );
    // a dash as VALUE is a text, as in 1.0
    place.run_with("x", &["set", "a.toml", "db.password", "-"]).says(0, &[]);
    assert!(
        place.read("a.toml").contains("password = '-'"),
        "{}",
        place.read("a.toml")
    );
}

#[test]
fn only_the_last_line_break_is_no_part_of_the_value() {
    let place = place();
    for (input, expected) in [
        ("pw", "pw"),
        ("pw\n", "pw"),
        ("pw\r\n", "pw"),
        ("pw\n\n", "pw\n"),
        (" pw ", " pw "),
        ("a\nb\n", "a\nb"),
    ] {
        place
            .run_with(input, &["set", "a.yml", "db.password", "--stdin"])
            .says(0, &[]);
        let run = place.run(&["get", "a.yml", "db.password", "--format", "json"]);
        let value = expected.replace('\n', "\\n");
        assert!(
            run.output.contains(&format!("\"data\": \"{value}\"")),
            "{input:?}: {}",
            run.output
        );
    }
    place
        .run_with("-- key\nx=1\n--\n", &["set", ".env", "PASSWORD", "--stdin"])
        .says(0, &[]);
    assert_eq!(place.read(".env"), "PASSWORD='-- key\nx=1\n--' # main\nPORT=80\n");
    assert_eq!(place.run(&["get", ".env", "PORT"]).output, "80\n");
}

#[test]
fn many_files_get_the_same_value() {
    let place = place();
    let run = place.run_with("new1", &["set", "k8s", "password", "--stdin", "--dry-run"]);
    assert_eq!(
        run.output,
        "k8s/a.yml:1  password  changed\nk8s/b.yml:1  password  changed\n"
    );
    place
        .run_with("new1", &["set", "k8s", "password", "--stdin"])
        .says(0, &["2 values in 2 files changed"]);
    assert_eq!(place.read("k8s/b.yml"), "password: new1\n");
}

#[test]
fn nothing_is_written_without_a_value() {
    let place = place();
    for (input, arguments, words) in [
        (
            "",
            vec!["set", "a.yml", "db.password", "--stdin"],
            "standard input is empty",
        ),
        (
            "\n",
            vec!["set", "a.yml", "db.password", "--stdin"],
            "standard input is empty",
        ),
        ("x", vec!["set", "a.yml", "--stdin"], "PATH is missing"),
        ("x", vec!["set", "a.yml", "db.password", "y", "--stdin"], "one PATH"),
        ("x", vec!["set", "a.yml:2", "y", "--stdin"], "FILE:LINE alone"),
        ("x", vec!["set", "-", "db.password", "--stdin"], "not both"),
        (
            "x",
            vec!["set", "a.yml", "db.password", "--stdin", "--yaml"],
            "--stdin or --yaml",
        ),
        (
            "x",
            vec!["set", "a.yml", "db.password", "--stdin", "--tag"],
            "--stdin or --tag",
        ),
        ("x", vec!["set", "a.yml", "db", "--stdin"], "db is a map"),
        ("x", vec!["set", "a.yml", "db.hosts", "--stdin"], "db.hosts is a list"),
    ] {
        place.run_with(input, &arguments).says(2, &[words]);
        assert_eq!(place.read("a.yml"), YAML, "{arguments:?}");
    }
}

#[test]
fn neither_the_new_nor_the_old_value_is_shown() {
    for value in [
        "hunter2",
        "hunter2 # x",
        "'hunter2",
        "\"hunter2\" x",
        "*hunter2",
        "a: hunter2",
        "hunter2\nx",
        "[hunter2",
        "{{ hunter2 }}",
    ] {
        for (name, path) in [
            ("a.yml", "db.password"),
            ("a.yml", "db.port"),
            ("a.yml", "db.new"),
            ("a.yml", "db.passwrd"),
            ("a.yml", "db.hosts"),
            ("a.yml", "db.x.y"),
            ("a.yml", "db.hosts[9]"),
            ("a.yml:2", ""),
            ("a.yml:1", ""),
            ("a.json", "password"),
            ("a.json", "port"),
            ("a.toml", "db.password"),
            ("a.toml", "x.y"),
            (".env", "PASSWORD"),
            (".env", "PASSWRD"),
            ("a.ini", "db.password"),
            ("a.ini", "db.passwrd"),
            ("k8s", "password"),
            ("k8s", "passwrd"),
        ] {
            for flags in [
                &["--dry-run"][..],
                &["--dry-run", "--format", "json"],
                &["--format", "json"],
                &[],
                &["--create"],
            ] {
                let place = place();
                let words: Vec<&str> = [name, path].into_iter().filter(|word| !word.is_empty()).collect();
                let arguments = [&["set"], &words[..], &["--stdin"], flags].concat();
                let run = place.run_with(value, &arguments);
                let shown = format!("{}{}", run.output, run.messages);
                for word in ["hunter2", "old1", "old2", "panicked"] {
                    assert!(!shown.contains(word), "{value:?} {arguments:?}\n{shown}");
                }
            }
        }
    }
}
