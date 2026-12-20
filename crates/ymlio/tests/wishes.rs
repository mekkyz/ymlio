//! What was asked for in the design and in the checks from outside, one test for each point that no other test shows.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

// ---- found from outside

#[test]
fn several_runs_into_one_folder_never_mix_their_files() {
    let text = |number: usize| (0..40).map(|key| format!("key{key}: {number}\n")).collect::<String>();
    let names: Vec<String> = (0..6).map(|number| format!("{number}.yml")).collect();
    let place = Workplace::new(&[]);
    for (number, name) in names.iter().enumerate() {
        place.write(name, &text(number));
    }
    for _ in 0..5 {
        let run = |name: &String| place.command(&["split", name, "-o", "out", "--force"]).spawn().unwrap();
        for mut child in names.iter().map(run).collect::<Vec<_>>() {
            assert!(child.wait().unwrap().success());
        }
        let written: Vec<String> = (0..40).map(|key| place.read(&format!("out/key{key}.yml"))).collect();
        assert!(written.iter().all(|content| *content == written[0]), "{written:?}");
        let all = place.names();
        assert!(!all.iter().any(|name| name.contains(".ymlio")), "{all:?}");
    }
}

#[test]
fn a_date_means_the_same_with_and_without_its_tag() {
    let place = Workplace::new(&[
        ("plain.yml", "a: 2003-07-16 14:28:11.223300000 Z\n"),
        ("tag.yml", "a: !!timestamp 2003-07-16 14:28:11.223300000 Z\n"),
    ]);
    place
        .run(&["diff", "plain.yml", "tag.yml"])
        .expect(0, "", &["no difference in meaning"]);
}

#[test]
fn switches_stay_switches_when_an_alias_is_written_out() {
    let place = Workplace::new(&[(
        "all.yml",
        "base: &base {on: Off, time: 12:30:00, q: \"no\"}\nsecond: {a: *base}\n",
    )]);
    place
        .run(&["split", "all.yml", "-o", "out"])
        .expect(0, "", &["the alias *base leads to another part"]);
    assert_eq!(
        place.read("out/second.yml"),
        "{a: {on: Off, time: 12:30:00, q: \"no\"}}\n"
    );
}

#[test]
fn a_block_at_the_end_and_an_empty_document_are_not_lost_without_a_word() {
    let block = "a: 1\ntext: |+\n  first\n  second\n\n\n";
    let place = Workplace::new(&[("block.yml", block), ("empty.yml", "a: 1\n---\n"), ("b.yml", "1\n")]);
    place
        .run(&["combine", "block.yml", "b.yml", "-o", "all.yml"])
        .expect(0, "", &[]);
    assert!(
        place.read("all.yml").contains("  text: |+\n    first\n"),
        "{}",
        place.read("all.yml")
    );
    place.run(&["split", "all.yml", "-o", "out"]).expect(0, "", &[]);
    assert_eq!(place.read("out/block.yml"), block);
    place.run(&["combine", "empty.yml", "b.yml", "--stdout"]).expect(
        0,
        "empty.yml:\n  a: 1\nb.yml: 1\n",
        &["an empty document of empty.yml is left out"],
    );
}

#[test]
fn aliases_that_explode_and_very_long_names_are_refused_in_a_sentence() {
    let mut laughs = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
    for number in 1..12 {
        let below = format!("*a{}, ", number - 1).repeat(10);
        laughs.push_str(&format!("a{number}: &a{number} [{}]\n", below.trim_end_matches(", ")));
    }
    let long = format!("{}: 1\nb: 1\n", "x".repeat(100_000));
    let place = Workplace::new(&[("laughs.yml", &laughs), ("long.yml", &long)]);
    let ran = place.run(&["split", "laughs.yml", "-o", "out"]);
    ran.expect(
        2,
        "",
        &[
            "the aliases would become more than 10 MiB",
            "keep the anchors and their aliases in one part",
        ],
    );
    let ran = place.run(&["split", "long.yml", "-o", "out"]);
    ran.expect(2, "", &["is longer than 255 bytes", "tip: choose a shorter name"]);
    assert!(ran.messages.len() < 600, "{} bytes", ran.messages.len());
    assert!(!place.path("out").exists());
}

#[test]
fn parts_of_an_api_go_there_and_back() {
    let api = "openapi: 3.0.0\npaths:\n  /pets:\n    get: {x: 1}\n  /pets/{id}: # one\n    get: {x: 2}\n";
    let place = Workplace::new(&[("api.yml", api), ("two.yml", "a: 1\na.yml: 2\n")]);
    place
        .run(&["split", "api.yml", "--at", "paths", "-o", "api"])
        .expect(0, "", &[]);
    place.write(
        "api/pets/{id}.yml",
        &place.read("api/pets/{id}.yml").replace("x: 2", "x: 3"),
    );
    place
        .run(&["combine", "api", "--into", "api.yml", "--at", "paths"])
        .expect(0, "", &["paths./pets/{id} (line 6)"]);
    assert_eq!(place.read("api.yml"), api.replace("x: 2", "x: 3"));
    place
        .run(&["split", "two.yml", "-o", "two"])
        .expect(2, "", &["line 1 and line 2 give the same file a.yml"]);
}

#[test]
fn only_the_alias_with_another_value_is_written_out() {
    let text = "base: &b {k: 1}\nweb:\n  a: *b\n  c: *b\n  n: 1\n";
    let place = Workplace::new(&[("all.yml", text)]);
    place.run(&["split", "all.yml", "-o", "out"]).expect(0, "", &[]);
    let web = place.read("out/web.yml");
    place.write(
        "out/web.yml",
        &web.replace("n: 1", "n: 2").replacen("{k: 1}", "{k: 9}", 1),
    );
    place
        .run(&["combine", "out", "--into", "all.yml"])
        .expect(0, "", &["web (line 3)"]);
    assert_eq!(
        place.read("all.yml"),
        text.replace("n: 1", "n: 2").replacen("a: *b", "a: {k: 9}", 1)
    );
}

// ---- additions

#[test]
fn set_never_changes_the_type_by_accident() {
    let place = Workplace::new(&[]);
    for (before, flag, value, after) in [
        ("\"3.9\"", "", "3.10", "\"3.10\""),
        ("'3.9'", "", "3.10", "'3.10'"),
        ("1.2.0", "", "1.10", "\"1.10\""),
        ("text", "", "no", "\"no\""),
        ("text", "", "2026-01-01", "\"2026-01-01\""),
        ("text", "", "~", "\"~\""),
        ("8080", "", "9090", "9090"),
        ("true", "", "false", "false"),
        ("3.9", "", "3.10", "3.10"),
        ("8080", "--text", "9090", "\"9090\""),
        ("text", "--yaml", "[a, b]", "[a, b]"),
        ("text", "--yaml", "5", "5"),
    ] {
        place.write("a.yml", &format!("a: {before} # why\nb: 1\n"));
        let words: Vec<&str> = ["set", "a.yml", "a", value, flag]
            .into_iter()
            .filter(|word| !word.is_empty())
            .collect();
        place.run(&words).expect(0, "", &[]);
        assert_eq!(
            place.read("a.yml"),
            format!("a: {after} # why\nb: 1\n"),
            "{before} {words:?}"
        );
    }
}

#[test]
fn new_keys_stand_like_their_neighbours_and_all_changes_come_together() {
    let text = "web:\n    ports:\n    - 80 # http\n    # - 81\n    env: [a, b]\nlast: 1";
    let place = Workplace::new(&[("a.yml", text)]);
    place
        .run(&[
            "set",
            "a.yml",
            "web.image",
            "nginx",
            "web.ports[+]",
            "443",
            "web.env[+]",
            "c",
            "new",
            "1",
        ])
        .expect(0, "", &["changed a.yml"]);
    let expected = "web:\n    ports:\n    - 80 # http\n    - 443\n    # - 81\n    env: [a, b, c]\n    image: nginx\nlast: 1\nnew: 1";
    assert_eq!(place.read("a.yml"), expected);
    // one wrong path, and nothing is written
    place
        .run(&["set", "a.yml", "new", "2", "web.x.y", "1"])
        .expect(2, "", &["web.x"]);
    assert_eq!(place.read("a.yml"), expected);
    place
        .run(&["set", "a.yml", "web.x.y", "1", "--create"])
        .expect(0, "", &["web.x is a new key"]);
    assert!(
        place.read("a.yml").contains("    x:\n        \"y\": 1\n"),
        "{}",
        place.read("a.yml")
    );
    place
        .run(&["delete", "a.yml", "web.env[0]", "web.env[1]", "web.env[2]"])
        .expect(0, "", &[]);
    assert!(place.read("a.yml").contains("    env: []\n"), "{}", place.read("a.yml"));
}

#[test]
fn a_new_part_is_found_by_check_and_added() {
    let place = Workplace::new(&[("compose.yml", "services:\n  web: {a: 1}\nname: x\n")]);
    place
        .run(&["split", "compose.yml", "--at", "services", "-o", "services"])
        .expect(0, "", &[]);
    place.write("services/db.yml", "image: postgres # new\n");
    place
        .run(&["check", "compose.yml", "services", "--at", "services"])
        .expect(
            1,
            &place
                .run(&["check", "compose.yml", "services", "--at", "services"])
                .output,
            &[],
        );
    let combine = ["combine", "services", "--into", "compose.yml", "--at", "services"];
    let trial = place.run(&[&combine[..], &["--dry-run"]].concat());
    assert!(
        trial.output.contains("+  db:\n+    image: postgres # new\n"),
        "{}",
        trial.output
    );
    place.run(&combine).expect(0, "", &["services/db.yml"]);
    assert_eq!(
        place.read("compose.yml"),
        "services:\n  web: {a: 1}\n  db:\n    image: postgres # new\nname: x\n"
    );
    place
        .run(&["check", "compose.yml", "services", "--at", "services"])
        .expect(0, "", &[]);
    place
        .run(&["combine", "services", "-o", "short.yml", "--short-keys"])
        .expect(0, "", &[]);
    assert!(place.read("short.yml").contains("\nweb: ") || place.read("short.yml").starts_with("db:"));
}

#[test]
fn values_of_a_template_are_changed_and_its_code_is_not() {
    let chart = "{{- include \"labels\" . }}\nkind: Service\nspec:\n  port: 80 # {{ .x }}\n  type: {{ .type }}\n{{- if .y }}\n  a: 1\n{{- else }}\n  a: 2\n{{- end }}\n";
    let place = Workplace::new(&[("chart.yaml", chart)]);
    place.run(&["set", "chart.yaml", "spec.port", "81"]).expect(0, "", &[]);
    assert_eq!(place.read("chart.yaml"), chart.replace("port: 80", "port: 81"));
    place
        .run(&["set", "chart.yaml", "spec.type", "x"])
        .expect(2, "", &["spec.type"]);
    place
        .run(&["set", "chart.yaml", "spec.a", "x"])
        .expect(2, "", &["7", "9"]);
    place
        .run(&["split", "chart.yaml", "-o", "out"])
        .expect(2, "", &["template"]);
    assert!(!place.path("out").exists());
    place
        .run(&["lint", "chart.yaml"])
        .expect(0, "", &["template, not checked"]);
}

#[test]
fn a_comment_allows_a_trap_at_its_place_only() {
    let text = "a: no # ymlio: ignore boolean-word\n# ymlio: ignore boolean-word\nb: yes\nc: |\n  # ymlio: ignore file boolean-word\nd: off\n";
    let place = Workplace::new(&[
        ("a.yml", text),
        ("b.yml", "# ymlio: ignore file boolean-word\na: no\n"),
        ("c.yml", "a: no # ymlio: ignore boolen-word\n"),
    ]);
    let ran = place.run(&["lint", "a.yml", "b.yml"]);
    ran.expect(1, &ran.output, &["1 finding in 1 of 2 files"]);
    assert!(ran.output.starts_with("a.yml:6:4: "), "{}", ran.output);
    place
        .run(&["lint", "a.yml", "--ignore", "boolean-word"])
        .expect(0, "", &[]);
    place
        .run(&["lint", "c.yml"])
        .expect(2, "", &["there is no rule \"boolen-word\""]);
}

// ---- weak points of the design

#[cfg(unix)]
#[test]
fn the_link_that_somebody_names_stays_a_link() {
    let place = Workplace::new(&[("real/a.yml", "a: 1\nb: 2\n")]);
    std::os::unix::fs::symlink("real/a.yml", place.path("link.yml")).unwrap();
    place.run(&["set", "link.yml", "a", "5"]).expect(0, "", &[]);
    place.run(&["delete", "link.yml", "b"]).expect(0, "", &[]);
    assert!(std::fs::symlink_metadata(place.path("link.yml")).unwrap().is_symlink());
    assert_eq!(place.read("real/a.yml"), "a: 5\n");
}

#[test]
fn marks_with_a_comment_and_lists_of_objects_are_split() {
    let list = "kind: List\nitems:\n- kind: Pod\n  metadata: {name: a}\n- kind: Service\n  metadata: {name: b}\n";
    let place = Workplace::new(&[
        ("marks.yml", "--- # first\na: 1\n--- # second\nb: 1\n"),
        ("list.yml", list),
    ]);
    place.run(&["split", "marks.yml", "-o", "marks"]).expect(0, "", &[]);
    assert_eq!(place.read("marks/document-2.yml"), "# second\nb: 1\n");
    place
        .run(&["combine", "marks", "--into", "marks.yml"])
        .expect(0, "", &["stays as it is"]);
    let names = ["--at", "items", "--name", "{kind}-{name}.yml"];
    place
        .run(&[&["split", "list.yml", "-o", "list"], &names[..]].concat())
        .expect(0, "", &["created list/pod-a.yml\ncreated list/service-b.yml"]);
    place
        .run(&[&["combine", "list", "--into", "list.yml"], &names[..]].concat())
        .expect(0, "", &["stays as it is"]);
    assert_eq!(place.read("list.yml"), list);
}

// ---- standards

#[test]
fn a_sarif_report_has_the_form_that_code_scanning_reads() {
    let place = Workplace::new(&[("a b.yml", "a: no\nb: [1\n"), ("c.yml", "version: 3.10\n")]);
    let ran = place.run(&["lint", ".", "--format", "sarif"]);
    ran.expect(1, &ran.output, &[]);
    for part in [
        "\"$schema\": \"https://json.schemastore.org/sarif-2.1.0.json\"",
        "\"version\": \"2.1.0\"",
        "\"uri\": \"a%20b.yml\"",
        "\"partialFingerprints\"",
        "\"ruleId\": \"lost-zero\"",
    ] {
        assert!(ran.output.contains(part), "{part} is not in\n{}", ran.output);
    }
}

/// Helm replaces such an action, and Ansible needs quotes around it. A new value must not delete it by accident.
#[test]
fn braces_without_quotes_are_a_template_action() {
    let place = Workplace::new(&[
        ("t.yaml", "spec:\n  replicas: {{ .Values.replicas }}\n"),
        ("play.yml", "vars:\n  port: {{ http_port }}\n"),
        (
            "broken.yaml",
            "a:\n{{- if .x }}\n  - b: 1\n{{ toYaml .y }}\n      c: 1\n{{- end }}\n",
        ),
    ]);
    let before = place.all();
    for more in [&[][..], &["--yaml"]] {
        let said = [
            "spec.replicas: the template action {{ .Values.replicas }} on line 2 belongs to this value",
            "tip: change the template itself",
        ];
        place
            .run(&[&["set", "t.yaml", "spec.replicas", "3"], more].concat())
            .expect(2, "", &said);
    }
    place.run(&["set", "play.yml", "vars.port", "80"]).expect(
        2,
        "",
        &[
            "the template action {{ http_port }} on line 2 belongs to this value",
            "ymlio set play.yml vars.port '{{ http_port }}' --text puts it in quotes",
            "ymlio set play.yml vars.port 80 --yaml replaces it",
        ],
    );
    place
        .run(&["lint", "t.yaml"])
        .expect(0, "", &["t.yaml: template, not checked (line 2"]);
    let ran = place.run(&["get", "broken.yaml", "a"]);
    ran.expect(
        2,
        "",
        &[
            "this template cannot be read: ",
            "only right after the template has run, so no repair is shown",
        ],
    );
    assert!(!ran.messages.contains("possible repair"), "{}", ran.messages);
    assert_eq!(place.all(), before);
    place
        .run(&["set", "play.yml", "vars.port", "{{ http_port }}", "--text"])
        .expect(0, "", &[]);
    assert_eq!(place.read("play.yml"), "vars:\n  port: \"{{ http_port }}\"\n");
}
