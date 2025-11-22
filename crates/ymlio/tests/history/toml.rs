//! Files in TOML, also if an older version was YAML.

use super::*;

const CARGO: &str = "[package]\nname = \"shop\"\nedition = \"2021\"\n\n[dependencies]\nserde = \"1.0\" # data\nrand = \"0.8\"\n\n\
                     [target.'cfg(unix)'.dependencies]\nnix = \"0.27\"\n\n[[bin]]\nname = \"web\"\npath = \"web.rs\"\n";

fn repository(name: &str) -> Repository {
    let repository = Repository::new(name);
    repository.commit("Alice", "first", &[("Cargo.toml", CARGO)]);
    repository
}

#[test]
fn only_changes_of_the_value_are_listed() {
    let repository = repository("toml-values");
    let table = "[dependencies.serde]\nversion = \"1.0\"\nfeatures = [\"derive\"]\n\n[[bin]]";
    let new = CARGO.replace("serde = \"1.0\" # data\n", "").replace("[[bin]]", table);
    repository.commit("Bob", "derive", &[("Cargo.toml", &new)]);
    let inline = "[dependencies]\nserde = { features = ['derive'], version = '1.0' }";
    let sorted = CARGO.replace("[dependencies]\nserde = \"1.0\"", inline);
    repository.commit("Carol", "another form", &[("Cargo.toml", &sorted)]);
    repository.commit("Dave", "update", &[("Cargo.toml", &sorted.replace("'1.0'", "'1.1'"))]);
    let expected = [
        "Dave changed dependencies.serde.version: '1.0' -> '1.1'",
        "Bob added dependencies.serde.version: \"1.0\"",
    ];
    expect(&repository, "Cargo.toml", "dependencies.serde.version", &expected);
    expect(
        &repository,
        "Cargo.toml",
        "bin[name=web].path",
        &["Alice added bin[name=web].path: \"web.rs\""],
    );
}

#[test]
fn another_spelling_is_no_change() {
    let repository = Repository::new("toml-spelling");
    let one = "a = 0xFF\nb = 1_000.50\nc = 2026-01-02 10:20:00Z\nd = 'x'\ne = inf\nf = \"inf\"\n";
    let two = "a = 255\nb = 1e3\nc = 2026-01-02T10:20:00.0+00:00\nd = \"\"\"x\"\"\"\ne = +inf\nf = inf\n";
    repository.commit("Alice", "first", &[("a.toml", one)]);
    repository.commit("Bob", "other", &[("a.toml", two)]);
    let since = Request {
        since: Some("2026-01-03 00:00".into()),
        ..request(&repository, "a.toml", "")
    };
    let expected = ["Bob changed b: 1_000.50 -> 1e3", "Bob changed f: \"inf\" -> inf"];
    assert_eq!(lines(&history(&since).unwrap()), expected);
    let listed = list(&repository, "a.toml").changes;
    let types: Vec<_> = listed
        .iter()
        .map(|change| change.new.as_ref().unwrap().type_name.as_str())
        .collect();
    assert_eq!(types, ["float", "float", "int", "timestamp", "str", "float"]);
}

#[test]
fn a_file_that_was_yaml_before_is_followed() {
    let repository = Repository::new("toml-was-yaml");
    let yaml = "web:\n  port: 80\n  hosts: [a.example.org, b.example.org]\n  since: 2026-01-02\nlevel: info\n";
    repository.commit("Alice", "first", &[("config.yml", yaml)]);
    repository.commit("Bob", "port", &[("config.yml", &yaml.replace("80", "8080"))]);
    repository.delete("config.yml");
    let toml =
        "level = \"info\"\n\n[web]\nport = 8080\nhosts = [\"a.example.org\", \"b.example.org\"]\nsince = 2026-01-02\n";
    repository.commit("Carol", "now TOML", &[("config.toml", toml)]);
    repository.commit("Dave", "level", &[("config.toml", &toml.replace("info", "debug"))]);
    let expected = [
        "Carol renamed  from config.yml (5 of 5)",
        "Bob changed web.port: 80 -> 8080",
        "Alice added web.port: 80",
    ];
    expect(&repository, "config.toml", "web.port", &expected);
    repository.commit("Eve", "broken", &[("config.toml", "a = 1\na = 2\n")]);
    repository.commit("Dave", "repaired", &[("config.toml", toml)]);
    let report = ask(&repository, "config.toml", "level");
    let note = "1 version is not valid TOML and was skipped, a change in it is listed at the next one: ";
    assert!(
        report.notes.iter().any(|one| one.starts_with(note)),
        "{:?}",
        report.notes
    );
}

#[test]
fn an_item_of_a_list_has_its_number() {
    let repository = Repository::new("toml-list");
    let text = "[project]\ndependencies = [\n  \"attrs==24.1\",\n  \"rich\", # colours\n]\n";
    repository.commit("Alice", "first", &[("pyproject.toml", text)]);
    repository.commit("Bob", "update", &[("pyproject.toml", &text.replace("24.1", "24.2"))]);
    let expected = [
        "Bob changed project.dependencies[0]: \"attrs==24.1\" -> \"attrs==24.2\"",
        "Alice added project.dependencies[0]: \"attrs==24.1\"",
    ];
    expect(&repository, "pyproject.toml", "project.dependencies[0]", &expected);
}

#[test]
fn the_command_takes_and_shows_the_quotes_of_the_file() {
    let repository = repository("toml-command");
    let new = CARGO.replace("0.27", "0.29").replace("1.0", "1.1");
    repository.commit("Bob", "update", &[("Cargo.toml", &new)]);
    let path = "target.'cfg(unix)'.dependencies.nix";
    for place in [vec!["Cargo.toml", path], vec!["Cargo.toml:10"]] {
        let (code, output, messages) = repository.log("", &[&place[..], &["-n", "1", "-p"]].concat());
        assert_eq!((code, messages.as_str()), (Some(0), ""));
        for part in [
            "Bob  changed  \"0.27\" -> \"0.29\"  update",
            "nix = \"0.27\"",
            "nix = \"0.29\"",
        ] {
            assert!(output.contains(part), "{part} in {output}");
        }
    }
    expect_list_like_paths(&repository, "Cargo.toml");
    let (_, output, _) = repository.log("", &["Cargo.toml"]);
    for part in [
        "target.\"cfg(unix)\".dependencies.nix  \"0.29\"  update",
        "bin[name=web].path",
    ] {
        assert!(output.contains(part), "{part} in {output}");
    }
}

#[test]
fn a_changed_comment_belongs_to_its_value() {
    let repository = repository("toml-comment");
    repository.commit(
        "Bob",
        "words",
        &[("Cargo.toml", &CARGO.replace("# data", "# all data"))],
    );
    let asked = Request {
        has_comments: true,
        ..request(&repository, "Cargo.toml", "dependencies.serde")
    };
    let expected = [
        "Bob comment dependencies.serde: # data -> # all data",
        "Alice added dependencies.serde: \"1.0\"",
    ];
    assert_eq!(lines(&history(&asked).unwrap()), expected);
}

#[test]
fn a_whole_table_is_shown_with_all_its_lines() {
    let repository = repository("toml-table");
    let table = "[dependencies.sqlx]\nversion = \"0.7\" # old\nfeatures = [\n  \"postgres\",\n]\n\n";
    let new = CARGO.replace("[[bin]]", &format!("{table}[[bin]]"));
    repository.commit("Bob", "sqlx", &[("Cargo.toml", &new)]);
    let two = format!("{new}\n[[bin]]\nname = \"job\"\n\n[dependencies.log]\nversion = \"1\"\n");
    repository.commit("Carol", "job", &[("Cargo.toml", &two)]);
    let lines_of = |path: &str| {
        let asked = Request {
            has_lines: true,
            ..request(&repository, "Cargo.toml", path)
        };
        let changes = history(&asked).unwrap().changes;
        changes.first().and_then(|change| change.new.clone()).unwrap()
    };
    let sqlx = lines_of("dependencies.sqlx");
    assert_eq!((sqlx.line, sqlx.lines.as_str()), (12, table.trim_end()));
    assert_eq!((sqlx.values, sqlx.raw.as_str()), (2, table.trim_end()));
    let job = lines_of("bin[name=job]");
    assert_eq!((job.line, job.lines.as_str()), (22, "[[bin]]\nname = \"job\""));
    // a table with other lines between its parts begins with its first part
    assert_eq!(lines_of("dependencies.log.version").line, 26);
    let (_, output, _) = repository.log("", &["Cargo.toml", "bin", "-n", "1"]);
    assert!(
        output.contains("added  bin[name=job]  a map with 1 value\n"),
        "{output}"
    );
}
