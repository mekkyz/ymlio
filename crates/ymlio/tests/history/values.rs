//! What counts as a change of a value.

use super::*;

#[test]
fn layout_is_no_change() {
    let repository = Repository::new("layout");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    let indented = COMPOSE.replace("  ", "    ");
    repository.commit("Bob", "indent", &[("a.yml", &indented)]);
    let sorted = "services:\n  db:\n    command: postgres -c shared_buffers=1GB\n    image: postgres:16\n    user: shop\n  \
                  web:\n    ports: ['80:80']\n    image: nginx:1.27\n    restart: always\n";
    repository.commit("Carol", "sort", &[("a.yml", sorted)]);
    let quoted = sorted
        .replace("nginx:1.27", "\"nginx:1.27\"")
        .replace("always", "'always'");
    repository.commit("Dave", "quote", &[("a.yml", &format!("\n\n# a comment\n{quoted}"))]);
    repository.commit("Erin", "line endings", &[("a.yml", &quoted.replace('\n', "\r\n"))]);
    repository.commit("Frank", "update", &[("a.yml", &quoted.replace("1.27", "1.28"))]);
    let expected = [
        "Frank changed services.web.image: \"nginx:1.27\" -> \"nginx:1.28\"",
        "Alice added services.web.image: nginx:1.27",
    ];
    expect(&repository, "a.yml", "services.web.image", &expected);
    expect(
        &repository,
        "a.yml",
        "services.web.restart",
        &["Alice added services.web.restart: always"],
    );
    expect(
        &repository,
        "a.yml",
        "services",
        &[expected[0], "Alice added services: 6 values"],
    );
    expect(&repository, "a.yml", "", &[expected[0], "Alice added : 6 values"]);
}

#[test]
fn quotes_that_change_the_meaning_are_a_change() {
    let repository = Repository::new("meaning");
    repository.commit(
        "Alice",
        "first",
        &[("a.yml", "port: 80\ndebug: no\nempty: ~\nsame: !!str 5\n")],
    );
    repository.commit(
        "Bob",
        "quote",
        &[("a.yml", "port: \"80\"\ndebug: \"no\"\nempty:\nsame: '5'\n")],
    );
    expect(
        &repository,
        "a.yml",
        "port",
        &["Bob changed port: 80 -> \"80\"", "Alice added port: 80"],
    );
    expect(
        &repository,
        "a.yml",
        "debug",
        &["Bob changed debug: no -> \"no\"", "Alice added debug: no"],
    );
    expect(&repository, "a.yml", "empty", &["Alice added empty: ~"]);
    expect(&repository, "a.yml", "same", &["Alice added same: !!str 5"]);
}

#[test]
fn json_of_get_and_paths_has_the_type_and_the_value_of_log() {
    let repository = Repository::new("json-of-get");
    let text = "a: 1.10\nb: ~\nc: null\nd:\ne: 'no'\nf: no\ng: !Ref x\nh: !!str 5\ni: ! 5\nj: 0x1F\nk: |\n  one\n  two\nl: \"{{ x }}\"\nm: []\n\
                n: {o: 1}\np: !Sub {q: 1}\nr: True\ns: !!binary aGk=\nt: !!null ~\nu: \"\"\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    for key in "abcdefghijklmnprstu".chars().map(String::from) {
        let asked = history(&request(&repository, "a.yml", &key)).unwrap();
        let json = read_json(&to_json(&asked));
        let logged = json.get("changes").list()[0].get("new");
        for command in ["get", "paths"] {
            let found = read_json(&ymlio(&[command, &repository.path("a.yml"), &key, "--format", "json"]));
            let found = &found.list()[0];
            // paths goes into a map
            for field in ["type", "value", "line"]
                .iter()
                .filter(|_| command == "get" || !"np".contains(&key))
            {
                assert_eq!(found.get(field), logged.get(field), "{field} of {key}");
            }
        }
    }
}

#[test]
fn a_value_is_removed_and_comes_back() {
    let repository = Repository::new("back");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: one\n")]);
    repository.commit("Bob", "remove", &[("a.yml", "a: 1\n")]);
    repository.commit("Carol", "other", &[("a.yml", "a: 2\n")]);
    repository.commit("Dave", "back", &[("a.yml", "a: 2\nb: two\n")]);
    expect(
        &repository,
        "a.yml",
        "b",
        &["Dave came back b: two", "Bob removed b: one", "Alice added b: one"],
    );
    repository.commit("Erin", "remove again", &[("a.yml", "a: 2\n")]);
    expect(
        &repository,
        "a.yml",
        "b",
        &[
            "Erin removed b: two",
            "Dave came back b: two",
            "Bob removed b: one",
            "Alice added b: one",
        ],
    );
    assert_eq!(overview(&repository, "a.yml"), ["Carol changed a: 1 -> 2"]);
    repository.commit("Frank", "back again", &[("a.yml", "a: 2\nb: two\nc: 1\n")]);
    assert_eq!(
        overview(&repository, "a.yml"),
        ["Frank came back b: two", "Frank added c: 1", "Carol changed a: 1 -> 2"]
    );
}

#[test]
fn a_list_that_lost_its_last_entry() {
    let repository = Repository::new("emptied");
    repository.commit("Alice", "first", &[("a.yml", "args: [one]\nenv: {a: 1}\n")]);
    repository.commit("Bob", "empty", &[("a.yml", "args: []\nenv: {}\n")]);
    let expected = [
        "Bob changed args: 1 values -> 1 values",
        "Bob changed env: 1 values -> 1 values",
    ];
    assert_eq!(overview(&repository, "a.yml"), expected);
    let expected = ["Bob removed args[0]: one", "Alice added args: 1 values"];
    expect(&repository, "a.yml", "args", &expected);
}

#[test]
fn a_deleted_file_still_has_a_history() {
    let repository = Repository::new("deleted");
    repository.commit("Alice", "first", &[("x/a.yml", "a: 1\n"), ("b.txt", "x")]);
    repository.delete("x/a.yml");
    repository.commit("Bob", "delete", &[]);
    expect(&repository, "x/a.yml", "a", &["Bob removed a: 1", "Alice added a: 1"]);
    repository.commit("Carol", "again", &[("x/a.yml", "a: 1\n")]);
    expect(
        &repository,
        "x/a.yml",
        "a",
        &["Carol came back a: 1", "Bob removed a: 1", "Alice added a: 1"],
    );
}

#[test]
fn a_map_lists_the_changes_below_it() {
    let repository = Repository::new("map");
    repository.commit("Alice", "first", &[("a.yml", COMPOSE)]);
    let text = COMPOSE
        .replace("1.27", "1.28")
        .replace("restart: always", "labels: {a: 1, b: 2}")
        .replace("postgres:16", "postgres:17");
    repository.commit("Bob", "update", &[("a.yml", &text)]);
    expect(
        &repository,
        "a.yml",
        "services.web",
        &[
            "Bob changed services.web.image: nginx:1.27 -> nginx:1.28",
            "Bob added services.web.labels: 2 values",
            "Bob removed services.web.restart: always",
            "Alice added services.web: 3 values",
        ],
    );
    let expected = "\
2026-01-03  ID  Bob    update
  changed  services.web.image    nginx:1.27 -> nginx:1.28
  added    services.web.labels   {a: 1, b: 2}
  removed  services.web.restart  always
2026-01-02  ID  Alice  first
  added    services.web  a map with 3 values
";
    let text = repository.hide_ids(&table(&ask(&repository, "a.yml", "services.web")));
    assert_eq!(text, expected.replace("{a: 1, b: 2}", "a map with 2 values"));
}

#[test]
fn a_value_that_becomes_a_map_is_one_change() {
    let repository = Repository::new("shape");
    repository.commit("Alice", "first", &[("a.yml", "build: .\nx: 1\n")]);
    repository.commit(
        "Bob",
        "map",
        &[("a.yml", "build:\n  context: .\n  target: app\nx: 1\n")],
    );
    repository.commit(
        "Carol",
        "target",
        &[("a.yml", "build:\n  context: .\n  target: shop\nx: 1\n")],
    );
    expect(
        &repository,
        "a.yml",
        "build",
        &[
            "Carol changed build.target: app -> shop",
            "Bob changed build: . -> 2 values",
            "Alice added build: .",
        ],
    );
    expect(&repository, "a.yml", "build.context", &["Bob added build.context: ."]);
}

#[test]
fn quotes_around_a_key_are_no_change() {
    let repository = Repository::new("quoted-keys");
    let text =
        "kind: Job\nmetadata:\n  name: x\nsteps:\n  - name: build\n    run: make\n  - id: test\n    run: check\n";
    repository.commit("Alice", "first", &[("a.yml", text)]);
    let quoted = text
        .replace("name: build", "\"name\": \"build\"")
        .replace("id:", "'id':");
    let quoted = quoted.replace("kind", "\"kind\"").replace("metadata", "'metadata'");
    repository.commit("Bob", "quotes", &[("a.yml", &quoted)]);
    expect(
        &repository,
        "a.yml",
        "steps[0].run",
        &["Alice added steps[name=build].run: make"],
    );
    expect(
        &repository,
        "a.yml",
        "steps[id=test].run",
        &["Alice added steps[id=test].run: check"],
    );
    let expected = ["Alice added : 6 values"];
    expect(&repository, "a.yml", "", &expected);
    // with a second document the first one is known by its object
    repository.commit("Carol", "another", &[("a.yml", &format!("{quoted}---\nb: 1\n"))]);
    let report = ask(&repository, "a.yml", "steps[0].run");
    assert_eq!(report.place.document.as_deref(), Some("Job/x"));
}

#[test]
fn templates_are_read() {
    let repository = Repository::new("template");
    let template = "{{- if .Values.on }}\nkind: Service\nspec:\n  name: {{ .Values.name }}\n  port: 80\n{{- end }}\n";
    repository.commit("Alice", "first", &[("t.yaml", template)]);
    repository.commit(
        "Bob",
        "port",
        &[("t.yaml", &template.replace("80", "{{ .Values.port }}"))],
    );
    repository.commit(
        "Carol",
        "if",
        &[(
            "t.yaml",
            &template.replace(".on", ".enabled").replace("80", "{{ .Values.port }}"),
        )],
    );
    expect(
        &repository,
        "t.yaml",
        "spec.port",
        &[
            "Bob changed spec.port: 80 -> {{ .Values.port }}",
            "Alice added spec.port: 80",
        ],
    );
    expect(
        &repository,
        "t.yaml",
        "spec.name",
        &["Alice added spec.name: {{ .Values.name }}"],
    );
}

#[test]
fn a_key_that_is_there_twice_keeps_both_values() {
    let repository = Repository::new("twice");
    let template = "{{ if .x }}\nimage: a:1\n{{ else }}\nimage: b:1\n{{ end }}\n";
    repository.commit("Alice", "first", &[("t.yaml", template)]);
    repository.commit("Bob", "second", &[("t.yaml", &template.replace("b:1", "b:2"))]);
    let report = ask(&repository, "t.yaml", "image");
    assert_eq!(lines(&report)[0], "Bob changed image: b:1 -> b:2");
    assert!(report.notes[0].ends_with("the last one counts, as for most programs: image"));
    expect_each_value_once(&repository, "t.yaml", &["image (key number 1)", "image"]);
}

#[test]
fn of_a_key_that_is_there_twice_the_last_one_counts() {
    let repository = Repository::new("double");
    let web = "web:\n  type: markup\n";
    repository.commit("Alice", "first", &[("a.yml", web)]);
    let double = format!("web:\n  type: prose\n{web}");
    repository.commit("Bob", "one in front", &[("a.yml", &double)]);
    expect(&repository, "a.yml", "web.type", &["Alice added web.type: markup"]);
    assert!(ask(&repository, "a.yml", "web.type").notes[0].ends_with("web"));
    repository.commit(
        "Carol",
        "one behind",
        &[("a.yml", &format!("{double}web: {{type: data}}\n"))],
    );
    repository.commit("Dave", "only one", &[("a.yml", "web: {type: data}\n")]);
    let history = ["Carol changed web.type: markup -> data", "Alice added web.type: markup"];
    expect(&repository, "a.yml", "web.type", &history);
    assert_eq!(ask(&repository, "a.yml", "web.type").notes, [""; 0]);
    // the name of an entry too
    let entries = "x:\n  - name: one\n    name: two\n    of: 1\n";
    repository.commit("Erin", "list", &[("a.yml", entries)]);
    expect(
        &repository,
        "a.yml",
        "x[name=two].of",
        &["Erin added x[name=two].of: 1"],
    );
}

#[test]
fn comments_are_listed_only_if_somebody_asks() {
    let repository = Repository::new("comments");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\n# old\nb: 2 # two\n")]);
    repository.commit("Bob", "comment", &[("a.yml", "a: 1\n# new\nb: 2 # two\n")]);
    repository.commit(
        "Carol",
        "other comment",
        &[("a.yml", "a: 1 # one\n# new\nb: 2 # two\n")],
    );
    expect(&repository, "a.yml", "b", &["Alice added b: 2"]);
    let mut asked = request(&repository, "a.yml", "b");
    asked.has_comments = true;
    let report = history(&asked).unwrap();
    assert_eq!(report.changes.len(), 2);
    assert_eq!(report.changes[0].kind, ChangeKind::Comment);
    assert_eq!(report.changes[0].place.path, "b");
    assert_eq!(
        report.changes[0].new.as_ref().unwrap().value.as_deref(),
        Some("# new\n# two")
    );
}

#[test]
fn changes_on_the_disk_come_first() {
    let repository = Repository::new("disk");
    repository.commit("Alice", "first", &[("a.yml", "a: 1\nb: 1\n")]);
    repository.write("a.yml", "a: 2\nb: 1\nc: 1\n");
    let report = ask(&repository, "a.yml", "a");
    assert_eq!(lines(&report), ["nobody changed a: 1 -> 2", "Alice added a: 1"]);
    let text = table(&report);
    assert!(text.starts_with("not committed yet"), "{text}");
    expect(&repository, "a.yml", "c", &["nobody added c: 1"]);
    expect(&repository, "a.yml", "b", &["Alice added b: 1"]);
}

#[test]
fn a_line_means_the_value_in_it() {
    let repository = Repository::new("line");
    let text = "# top\nweb:\n  image: nginx\n  run: |\n    one\n    two\n  flow: {a: 1, b: 2}\n- x\n";
    let text = text.replace("- x\n", "list:\n  - name: x\n    of: 1\n");
    repository.commit("Alice", "first", &[("a.yml", &text)]);
    let path = |line: &str| {
        let asked = request_for(&repository, &format!("a.yml:{line}"), None);
        history(&asked).map(|report| report.place.path)
    };
    for (line, expected) in [
        ("2", "web"),
        ("3", "web.image"),
        ("3:1", "web.image"),
        ("4", "web.run"),
        ("6", "web.run"),
        ("7:10", "web.flow.a"),
        ("7:16", "web.flow.b"),
        ("8", "list"),
        ("9", "list[name=x].name"),
        ("10", "list[name=x].of"),
    ] {
        assert_eq!(path(line).unwrap(), expected, "line {line}");
    }
    assert!(
        path("7")
            .unwrap_err()
            .message
            .contains("2 values: web.flow.a, web.flow.b")
    );
    assert!(path("1").unwrap_err().message.contains("no value on line 1"));
    assert!(path("99").unwrap_err().message.contains("no value on line 99"));
}

#[test]
fn documents_are_known_by_their_object() {
    let repository = Repository::new("documents");
    let object = |kind: &str, name: &str, value: u32| {
        format!("kind: {kind}\nmetadata:\n  name: {name}\nspec:\n  replicas: {value}\n  size: {name}-large\n")
    };
    let (web, api) = (object("Deployment", "web", 1), object("Deployment", "api", 1));
    repository.commit("Alice", "first", &[("k.yml", &web)]);
    repository.commit("Bob", "api in front", &[("k.yml", &format!("{api}---\n{web}"))]);
    repository.commit(
        "Carol",
        "more",
        &[("k.yml", &format!("{api}---\n{}", object("Deployment", "web", 3)))],
    );
    let mut asked = request(&repository, "k.yml", "spec.replicas");
    let problem = history(&asked).unwrap_err();
    assert!(problem.message.contains("Deployment/api, Deployment/web"), "{problem}");
    for name in ["2", "Deployment/web"] {
        asked.document = Some(name.into());
        assert_eq!(
            lines(&history(&asked).unwrap()),
            ["Carol changed spec.replicas: 1 -> 3", "Alice added spec.replicas: 1"],
            "{name}"
        );
    }
    asked.document = Some("3".into());
    assert!(history(&asked).unwrap_err().message.contains("the file has 2"));
    let text = table(&list(&repository, "k.yml"));
    assert!(text.contains("Deployment/web: spec.replicas"), "{text}");
}

#[test]
fn an_empty_path_is_the_whole_file() {
    let repository = Repository::new("whole");
    repository.commit(
        "Alice",
        "first",
        &[("a.yml", "# nothing\n"), ("b.yml", "a: 1\n---\nb: 1\n")],
    );
    repository.commit("Bob", "second", &[("a.yml", "a: 1\n"), ("b.yml", "a: 1\n---\nb: 2\n")]);
    expect(&repository, "a.yml", "", &["Bob added : 1 values"]);
    let report = ask(&repository, "b.yml", "");
    assert_eq!(lines(&report)[0], "Bob changed b: 1 -> 2");
    assert_eq!(report.changes[0].place.document.as_deref(), Some("2"));
    repository.commit("Carol", "empty", &[("a.yml", "")]);
    expect(
        &repository,
        "a.yml",
        "",
        &["Carol removed : 1 values", "Bob added : 1 values"],
    );
}

#[test]
fn number_and_time_limit_the_list() {
    let repository = Repository::new("limits");
    for number in 0..6 {
        repository.commit("Alice", "change", &[("a.yml", &format!("a: {number}\nb: {number}\n"))]);
    }
    let mut asked = request(&repository, "a.yml", "");
    asked.most = Some(2);
    let report = history(&asked).unwrap();
    assert_eq!(report.changes.len(), 4, "two commits with two changes each");
    asked.most = None;
    asked.path = Some("a".into());
    asked.since = Some("2026-01-05".into());
    let expected = [
        "Alice changed a: 4 -> 5",
        "Alice changed a: 3 -> 4",
        "Alice changed a: 2 -> 3",
    ];
    assert_eq!(lines(&history(&asked).unwrap()), expected);
    asked.since = Some("nonsense".into());
    assert_eq!(history(&asked).unwrap_err().code, "wrong-time");
    asked = Request {
        file: repository.path("a.yml"),
        most: Some(1),
        ..Request::default()
    };
    assert_eq!(lines(&history(&asked).unwrap()), ["Alice changed a: 4 -> 5"]);
}

/// Twice the values take about twice the time. With four times the time for twice the values this would take minutes.
#[test]
fn many_values_are_listed_quickly() {
    let repository = Repository::new("many-values");
    repository.commit("Alice", "without the file", &[("x", "x")]);
    let values: String = (0..15_000).map(|number| format!("key{number}: {number}\n")).collect();
    repository.commit("Alice", "first", &[("a.yml", &format!("a: 1\n{values}"))]);
    repository.commit("Bob", "second", &[("a.yml", &format!("a: 2\n{values}"))]);
    let start = std::time::Instant::now();
    assert_eq!(overview(&repository, "a.yml").len(), 15_001);
    let seconds = start.elapsed().as_secs();
    assert!(seconds < 40, "{seconds} seconds");
}

#[test]
fn another_spelling_of_the_same_value_is_no_change() {
    let repository = Repository::new("spelling");
    let first = "a: False\nb: ~\nc: 1.0\nd: 0x1F\ne: yes\nf: 1\ng: 1_000\n";
    let second = "a: false\nb: null\nc: 1.00\nd: 31\ne: Yes\nf: 1.0\ng: 1000\n";
    repository.commit("Alice", "first", &[("a.yml", first)]);
    repository.commit("Bob", "other spelling", &[("a.yml", second)]);
    // what some programs read in another way is a change
    let expected = [
        "Bob changed e: yes -> Yes",
        "Bob changed f: 1 -> 1.0",
        "Bob changed g: 1_000 -> 1000",
        "Alice added a: false",
        "Alice added b: null",
        "Alice added c: 1.00",
        "Alice added d: 31",
    ];
    assert_eq!(overview(&repository, "a.yml"), expected);
    expect(&repository, "a.yml", "a", &["Alice added a: False"]);
    let report = ask(&repository, "a.yml", "c");
    let new = report.changes[0].new.as_ref().unwrap();
    assert_eq!((new.value.as_deref(), new.type_name.as_str()), (Some("1.0"), "float"));
}
