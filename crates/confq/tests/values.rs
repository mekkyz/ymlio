//! Reading and changing values in one file: get, set, delete, patch, paths, why and edit.

#[cfg(test)]
mod workplace;

use workplace::{COMPOSE, Workplace};

const STREAM: &str = "kind: Deployment\nmetadata: {name: web}\nspec:\n  replicas: 1 # small\n---\nkind: Deployment\n\
                      metadata: {name: worker}\nspec:\n  replicas: 2\n---\nkind: Service\nmetadata: {name: web}\nport: 80\n";

#[test]
fn get_takes_paths_lines_and_names_of_items() {
    let pod = "spec:\n  containers:\n    - name: web\n      image: nginx\n    - name: log\n      image: fluent\n";
    let place = Workplace::new(&[("compose.yml", COMPOSE), ("pod.yml", pod), ("k8s.yml", STREAM)]);
    for (arguments, expected) in [
        (vec!["compose.yml", "services.web.image"], "nginx:1.25\n"),
        (vec!["compose.yml", "services.web.ports[0]"], "80:80\n"),
        (vec!["compose.yml", "services.web.ports.1"], "443\n"),
        (vec!["compose.yml", "/services/web/ports/1"], "443\n"),
        (vec!["compose.yml", "services.web.environment"], "DEBUG: no\n"),
        (vec!["compose.yml:4"], "nginx:1.25\n"),
        (vec!["compose.yml:5:22"], "443\n"),
        (vec!["--path", "compose.yml:8"], "services.web.environment.DEBUG\n"),
        (
            vec!["--path", "compose.yml", "services.web.ports.1"],
            "services.web.ports[1]\n",
        ),
        (vec!["pod.yml", "spec.containers[name=log].image"], "fluent\n"),
        (vec!["k8s.yml", "port"], "80\n"),
        (vec!["k8s.yml", "spec.replicas", "--document", "2"], "2\n"),
        (vec!["k8s.yml:9"], "2\n"),
    ] {
        place.run(&[vec!["get"], arguments].concat()).expect(0, expected, &[]);
    }
    place.run_with("a: [x]\n", &["get", "-:1"]).expect(0, "x\n", &[]);
    for (arguments, messages) in [
        (
            vec!["compose.yml:5"],
            vec![
                "line 5 has 2 values: services.web.ports[0] (column 13)",
                "confq get compose.yml:5:13 takes the first",
            ],
        ),
        (vec!["compose.yml:1"], vec!["there is no value on line 1"]),
        (vec!["compose.yml:99"], vec!["there is no line 99, the last one is 10"]),
        (vec!["compose.yml:4", "image"], vec!["already names a value"]),
        (
            vec!["pod.yml", "spec.containers[name=wbe]"],
            vec!["the items have the name \"web\", \"log\""],
        ),
        (
            vec!["k8s.yml", "spec.replicas"],
            vec![
                "2 documents have this path, choose one with --document:\n  1   Deployment/web     line 4\n  2   Deployment/worker  line 9",
                "tip: confq get k8s.yml spec.replicas --document Deployment/web",
            ],
        ),
        (
            vec!["k8s.yml", "port", "--document", "Service/wbe"],
            vec![
                "there is no document Service/wbe",
                "did you mean confq get k8s.yml port --document Service/web",
            ],
        ),
        (
            vec!["k8s.yml", "port", "--document", "web"],
            vec!["--document is a number or kind/name"],
        ),
    ] {
        place.run(&[vec!["get"], arguments].concat()).expect(2, "", &messages);
    }
    place
        .run(&["get", "--path", "k8s.yml:9"])
        .expect(0, "spec.replicas\n", &["this is --document Deployment/worker"]);
}

#[test]
fn a_file_without_a_value_says_so() {
    let place = Workplace::new(&[("empty.yml", "\u{FEFF}\n"), ("notes.yml", "# only this\n")]);
    for (file, message) in [
        ("empty.yml", "error: empty.yml: the file is empty\n"),
        ("notes.yml", "error: notes.yml: the file has no keys and no values\n"),
    ] {
        for arguments in [
            vec!["get", file, "a"],
            vec!["delete", file, "a"],
            vec!["get", file, "a", "--document", "1"],
            vec!["get", file, "a", "--document", "2"],
            vec!["get", file, "a", "--document", "Service/web"],
        ] {
            let ran = place.run(&arguments);
            assert_eq!(
                (ran.code, ran.output.as_str(), ran.messages.as_str()),
                (2, "", message),
                "{arguments:?}"
            );
        }
    }
}

#[test]
fn a_file_with_a_number_in_its_name_wins() {
    let place = Workplace::new(&[("odd:2", "a: 1\nb: 2\n"), ("odd", "c: 3\n")]);
    place.run(&["get", "odd:2", "a"]).expect(0, "1\n", &[]);
    place.run(&["get", "odd:2:2"]).expect(0, "2\n", &[]);
    place.run(&["get", "odd:1"]).expect(0, "3\n", &[]);
}

#[test]
fn set_keeps_texts_and_all_other_lines() {
    let place = Workplace::new(&[("compose.yml", COMPOSE)]);
    place
        .run(&[
            "set",
            "compose.yml",
            "services.web.image",
            "nginx:1.29",
            "services.web.ports.1",
            "444",
        ])
        .expect(
            0,
            "",
            &["changed compose.yml (2 lines changed, 8 stay exactly as they are)"],
        );
    let expected = COMPOSE.replace("1.25", "1.29").replace("443", "444");
    assert_eq!(place.read("compose.yml"), expected);
    place
        .run(&["set", "compose.yml:10", "mariadb"])
        .expect(0, "", &["changed compose.yml (1 line changed"]);
    assert_eq!(place.read("compose.yml"), expected.replace("postgres", "mariadb"));
    place
        .run(&["set", "compose.yml:10", "mariadb"])
        .expect(0, "", &["compose.yml stays as it is"]);
    place
        .run_with("a: 1\n", &["set", "-", "a", "-7"])
        .expect(0, "a: -7\n", &[]);
    place.run_with("a: \"3.9\"\n", &["set", "-", "a", "3.10"]).expect(
        0,
        "a: \"3.10\"\n",
        &["use --yaml if it is something else"],
    );
    let note = "line 1: the quotes of \"hi\" are read as YAML and are not part of the text, use --text to keep them";
    place
        .run_with("say: hello\n", &["set", "-", "say", "\"hi\""])
        .expect(0, "say: \"hi\"\n", &[note]);
    place
        .run_with("say: hello\n", &["set", "-", "say", "\"hi\"", "--text"])
        .expect(0, "say: \"\\\"hi\\\"\"\n", &[]);
    let action = "uses: x@1f # v7\n";
    place.run_with(action, &["set", "-", "uses", "x@2e # v8"]).expect(
        0,
        "uses: \"x@2e # v8\" # v7\n",
        &["# v8 is a part of the text and not a comment, use --yaml to write a comment"],
    );
    place.run_with(action, &["set", "-", "uses", "x@2e"]).expect(
        0,
        "uses: x@2e # v7\n",
        &["'VALUE # COMMENT' with --yaml changes both"],
    );
    // the same note comes once for all lines
    let actions = "- uses: x@1f # v7\n- uses: x@1f # v7\n- uses: x@1f # v7\n- uses: y@1f # v3\n";
    let ran = place.run_with(actions, &["set", "-", "[*].uses", "x@2e", "--all-documents"]);
    ran.expect(
        0,
        &actions.replace("x@1f", "x@2e").replace("y@1f", "x@2e"),
        &["lines 1, 2, 3, 4: the comment behind the value stays"],
    );
    assert_eq!(
        ran.messages.matches("behind the value stays").count(),
        1,
        "{}",
        ran.messages
    );
    place
        .run_with(action, &["set", "-", "uses", "x@2e # v8", "--yaml"])
        .expect(0, "uses: x@2e # v8\n", &["# v8 is read as a comment"]);
    place
        .run_with("a: 3.9\n", &["set", "-", "a", "3.10"])
        .expect(0, "a: 3.10\n", &["use --text to keep it a text"]);
}

#[test]
fn an_alias_as_a_key_is_no_reason_for_a_second_one() {
    let text = "name: &x foo\nm:\n  *x : 1\n  b: 2\nl:\n  - foo: 3\n  - *x : 4\n";
    let place = Workplace::new(&[("a.yml", text)]);
    place
        .run(&["paths", "a.yml"])
        .expect(0, "name\tfoo\nm.foo\t1\nm.b\t2\nl[0].foo\t3\nl[1].foo\t4\n", &[]);
    place.run(&["get", "a.yml", "[**].foo"]).expect(0, "1\n3\n4\n", &[]);
    place.run(&["get", "a.yml:3"]).expect(0, "1\n", &[]);
    let ran = place.run(&["set", "a.yml", "m.foo", "5"]);
    ran.expect(0, "", &["1 line changed"]);
    assert!(!ran.messages.contains("new key"), "{}", ran.messages);
    assert_eq!(place.read("a.yml"), text.replace("*x : 1", "*x : 5"));
    place.run(&["set", "a.yml", "l[*].foo", "6"]).expect(0, "", &[]);
    place.run(&["delete", "a.yml", "m.foo"]).expect(0, "", &[]);
    assert_eq!(
        place.read("a.yml"),
        "name: &x foo\nm:\n  b: 2\nl:\n  - foo: 6\n  - *x : 6\n"
    );
}

#[test]
fn set_refuses_what_is_probably_a_mistake() {
    let place = Workplace::new(&[("compose.yml", COMPOSE)]);
    let before = place.all();
    for (arguments, messages) in [
        (
            vec!["services.web.imgae", "x"],
            vec![
                "it looks like a typo of image",
                "did you mean confq set compose.yml services.web.image x",
                "--create adds it",
            ],
        ),
        (
            vec!["services.web.image:", "x"],
            vec![
                "there is no key image:, and it looks like a typo of image",
                "did you mean confq set compose.yml services.web.image x",
                "--create adds it",
            ],
        ),
        (
            vec!["services.web.image ", "x"],
            vec!["there is no key \"image \", and it looks like a typo of image"],
        ),
        (
            vec!["services.web.environment.DEBUG=", "x"],
            vec!["did you mean confq set compose.yml services.web.environment.DEBUG x"],
        ),
        (
            vec!["services.web", "x"],
            vec![
                "services.web is a map with 3 keys, and x would replace all of it",
                "confq set compose.yml services.web x --yaml replaces it",
            ],
        ),
        (
            vec!["services.x.y", "1"],
            vec![
                "there is nothing at services.x: the keys are web, db. The rest of the path is missing too, --create adds all of it",
            ],
        ),
        (vec!["services.web.image"], vec!["VALUE is missing"]),
        (
            vec!["a", "1", "b"],
            vec!["there is no VALUE for the path b", "set takes pairs"],
        ),
        (
            vec!["services.web.image", "x: y: z", "--yaml"],
            vec!["the new value: this is not valid YAML: line 1"],
        ),
        (
            vec!["services.web.image", "1", "--text", "--yaml"],
            vec!["use --text or --yaml, not both"],
        ),
        (vec!["services.web.image", "-x"], vec!["put -- in front of it"]),
    ] {
        place
            .run(&[vec!["set", "compose.yml"], arguments].concat())
            .expect(2, "", &messages);
    }
    assert_eq!(place.all(), before);
    place
        .run(&["set", "compose.yml", "services.web.imgae", "x", "--create"])
        .expect(0, "", &["1 line added"]);
    place
        .run(&["set", "compose.yml", "services.db.user", "admin"])
        .expect(0, "", &["services.db.user is a new key"]);
    place
        .run(&["set", "compose.yml", "services.db", "x", "--yaml"])
        .expect(0, "", &["changed compose.yml"]);
    assert!(place.read("compose.yml").ends_with("  db: x\n"));
}

#[test]
fn a_tip_for_several_documents_leads_to_the_first_one_that_has_the_path() {
    for title in [
        "",
        "kind: Pod\n",
        "kind: Pod\nmetadata: {name: web}\n",
        "kind: Pod\nmetadata: {name: my web}\n",
        "kind: Pod\nmetadata: {name: \"{{ x }}\"}\n",
    ] {
        let text = format!("a: 1\n---\n{title}b: 1\n---\n{title}b: 2\n");
        let place = Workplace::new(&[("d.yml", &text)]);
        let ran = place.run(&["set", "d.yml", "b", "3"]);
        ran.expect(2, "", &["2 documents have this path"]);
        let (_, document) = ran.messages.rsplit_once(" --document ").unwrap();
        place
            .run(&["set", "d.yml", "b", "3", "--document", document.trim()])
            .expect(0, "", &["1 line changed"]);
        assert_eq!(place.read("d.yml"), text.replace("b: 1", "b: 3"));
    }
}

#[test]
fn a_new_key_called_star_is_never_advised() {
    let place = Workplace::new(&[("compose.yml", COMPOSE), ("cors.yml", "cors:\n  '*':\n    allow: no\n")]);
    let before = place.all();
    for arguments in [
        vec!["compose.yml", "services.*.restart", "always"],
        vec!["compose.yml", "/services/*/restart", "always"],
        vec!["compose.yml", "services.*.deploy.replicas", "2"],
        vec![
            "compose.yml",
            "services.*.restart",
            "always",
            "--where",
            "services.db.image=postgres",
        ],
        vec![
            ".",
            "services.*.restart",
            "always",
            "--where",
            "services.db.image=postgres",
        ],
    ] {
        let ran = place.run(&[vec!["set"], arguments].concat());
        ran.expect(2, "", &["error: "]);
        assert!(!ran.messages.contains("--create"), "{}", ran.messages);
    }
    assert_eq!(place.all(), before);
    // a key that is really called * is one of many
    place
        .run(&["set", "cors.yml", "cors.*.allow", "yes", "/cors/*/deny", "no"])
        .expect(0, "", &["/cors/*/deny is a new key"]);
    assert_eq!(place.read("cors.yml"), "cors:\n  '*':\n    allow: yes\n    deny: no\n");
    place
        .run(&["set", "cors.yml", "cors.*.max.age", "5"])
        .expect(2, "", &["--create adds all of it"]);
    place
        .run(&["set", "compose.yml", "services.*.restart", "always", "--create"])
        .expect(0, "", &["changed compose.yml"]);
    assert!(place.read("compose.yml").ends_with("  \"*\":\n    restart: always\n"));
}

#[test]
fn a_trial_shows_the_lines_and_writes_nothing() {
    let place = Workplace::new(&[("compose.yml", COMPOSE)]);
    let before = place.all();
    let expected = "--- compose.yml\n+++ compose.yml (changed)\n@@ -7,4 +7,4 @@\n     environment:\n       DEBUG: no\n   db:\n\
                    -    image: postgres\n+    image: mariadb\n";
    for flag in ["-n", "--dry-run"] {
        place
            .run(&["set", "compose.yml", "services.db.image", "mariadb", flag])
            .expect(
                0,
                expected,
                &["dry run, nothing was written (1 line changed, 9 stay exactly as they are)"],
            );
    }
    place
        .run(&["set", "compose.yml", "services.db.image", "postgres", "-n"])
        .expect(0, "", &["would stay as it is"]);
    assert_eq!(place.all(), before);
}

#[test]
fn several_documents_are_changed_only_if_somebody_asks() {
    let place = Workplace::new(&[("k8s.yml", STREAM)]);
    let before = place.all();
    place
        .run(&["set", "k8s.yml", "spec.replicas", "9"])
        .expect(2, "", &["2 documents have this path"]);
    place
        .run(&["set", "k8s.yml", "spec.replicas", "9", "--where", "kind=Pod"])
        .expect(2, "", &["no document has kind=Pod"]);
    place
        .run(&["set", "k8s.yml", "spec.replicas", "9", "--where", "=Pod"])
        .expect(2, "", &["--where needs a path, such as kind=Deployment"]);
    place
        .run(&["set", "k8s.yml", "port", "9", "--where", "kind=Deployment"])
        .expect(
            2,
            "",
            &["no document with kind=Deployment has port", "--create adds it"],
        );
    let below = place.run_with("web: 1\n# cache:\n#   image: redis\n\ndb: 1\n", &["delete", "-", "web"]);
    below.expect(
        0,
        "db: 1\n",
        &["note: standard input: line 2: the comment below web goes with it: # cache: and 1 more line\n"],
    );
    let line = "k8s.yml:4";
    for (choice, reason) in [
        (["--where", "kind=Service"], "is in a document without kind=Service"),
        (["--document", "2"], "is not in document 2"),
    ] {
        for call in [&["set", line, "9"][..], &["delete", line]] {
            let ran = place.run(&[call, &choice].concat());
            ran.expect(2, "", &[&format!("error: {line} {reason}")]);
        }
    }
    for command in ["get", "why", "edit", "log"] {
        place
            .run(&[command, line, "--document", "2"])
            .expect(2, "", &[&format!("error: {line} is not in document 2")]);
    }
    let deleted = place.run(&["delete", "k8s.yml", "port", "--where", "kind=Deployment"]);
    deleted.expect(2, "", &["no document with kind=Deployment has port"]);
    assert!(!deleted.messages.contains("--create"), "{}", deleted.messages);
    assert_eq!(place.all(), before);
    place
        .run(&["set", "k8s.yml", "spec.replicas", "9", "--where", "metadata.name=web"])
        .expect(0, "", &["changed k8s.yml"]);
    let first = STREAM.replace("replicas: 1", "replicas: 9");
    assert_eq!(place.read("k8s.yml"), first);
    place
        .run(&[
            "set",
            "k8s.yml",
            "spec.replicas",
            "5",
            "--where",
            "kind=Deployment",
            "--where",
            "metadata.name=worker",
        ])
        .expect(0, "", &[]);
    assert_eq!(place.read("k8s.yml"), first.replace("replicas: 2", "replicas: 5"));
    place
        .run(&["delete", "k8s.yml", "metadata", "--all-documents"])
        .expect(0, "", &["lines removed"]);
    assert!(!place.read("k8s.yml").contains("metadata"));
}

#[test]
fn delete_means_the_paths_of_the_file_as_it_is() {
    let place = Workplace::new(&[
        ("compose.yml", COMPOSE),
        ("list.yml", "- 1\n- 2\n- 3\n"),
        ("anchor.yml", "a: &x 1\nb: *x\n"),
    ]);
    place
        .run(&["delete", "list.yml", "[0]", "[1]", "[0]"])
        .expect(0, "", &["changed list.yml"]);
    assert_eq!(place.read("list.yml"), "- 3\n");
    place
        .run(&["delete", "compose.yml:5", "services.db"])
        .expect(2, "", &["line 5 has 2 values"]);
    place
        .run(&["delete", "compose.yml:3", "services.db"])
        .expect(0, "", &["changed compose.yml"]);
    assert_eq!(place.read("compose.yml"), "# demo\nservices: {}\n");
    place.run(&["delete", "anchor.yml", "a"]).expect(
        2,
        "",
        &["line 2 uses the anchor &x", "tip: change that line first"],
    );
    place.run(&["delete", "anchor.yml"]).expect(2, "", &["PATH is missing"]);
    place.run(&["delete", "anchor.yml", ""]).expect(
        2,
        "",
        &["this is the whole document", "tip: name a key or an item in it"],
    );
}

#[test]
fn several_paths_are_deleted_in_the_order_of_version_1_0() {
    let place = Workplace::new(&[]);
    for (text, paths, left) in [
        (
            "version: 3\n# the shop\nname: shop\nservices: {}\n",
            "version name",
            "# the shop\nservices: {}\n",
        ),
        ("cmd: |\n  run\nargs: 1\n\n  # old\n", "cmd args", "{}\n\n  # old\n"),
        (
            "a: 1\nb:\n\n  - 0\n  - 1\n  - 2\n  - 3\n  - 4\n  - 5\n  - 6\n  - 7\n\nc: 1\n",
            "b[0] b[1] b[2] b[3] b[4] b[5] b[6] b[7] a c",
            "b: []\n\n",
        ),
        // only the other order works
        ("b: &x 1\na: *x\nc: 1\n", "a b", "c: 1\n"),
        (
            "jobs:\n  a:\n    cmd: |\n      run\n    args: 1\n\n      # old\n",
            "jobs[*].cmd jobs[*].args",
            "jobs:\n  a: {}\n\n      # old\n",
        ),
        // no order keeps this comment
        (
            "cmd: |\n  run\nargs: 1\nenv: 2\n\n  # old\n",
            "args env",
            "cmd: |\n  run\n",
        ),
    ] {
        place
            .run_with(
                text,
                &[&["delete", "-"], &*paths.split(' ').collect::<Vec<_>>()].concat(),
            )
            .expect(0, left, &[]);
    }
}

#[test]
fn a_folder_with_the_name_of_standard_input_is_no_input() {
    let place = Workplace::new(&[("-/a.yml", "a: folder\n")]);
    let input = "a: input\n";
    place.run_with(input, &["get", "-", "a"]).expect(0, "input\n", &[]);
    place.run_with(input, &["paths", "-"]).expect(0, "a\tinput\n", &[]);
    place.run_with(input, &["set", "-", "a", "b"]).expect(0, "a: b\n", &[]);
    assert_eq!(place.read("-/a.yml"), "a: folder\n");
}

#[test]
fn a_document_that_one_condition_leaves_out_is_not_asked_for_the_next() {
    let place = Workplace::new(&[]);
    for other in ["x: 1\nx: 2\n", "x: *no\n"] {
        let text = |spec| format!("kind: A\nx: {{y: 1}}\nspec: {spec}\n---\nkind: B\n{other}spec: 2\n");
        let words = ["set", "-", "spec", "9", "--where", "kind=A", "--where", "x.y=1"];
        place.run_with(&text(1), &words).expect(0, &text(9), &[]);
    }
}

#[test]
fn a_patch_is_applied_as_a_whole() {
    let place = Workplace::new(&[
        ("compose.yml", COMPOSE),
        (
            "good.json",
            r#"[{"op": "test", "path": "/services/db/image", "value": "postgres"}, {"op": "remove", "path": "/services/db"}]"#,
        ),
        (
            "other.json",
            r#"[{"op": "remove", "path": "/services/db"}, {"op": "test", "path": "/services/web/image", "value": "x"}]"#,
        ),
        ("wrong.json", r#"{"op": "remove"}"#),
        ("k8s.yml", STREAM),
    ]);
    let before = place.all();
    place.run(&["patch", "compose.yml", "other.json"]).expect(
        1,
        "",
        &["compose.yml: operation 2 of the patch: /services/web/image has another value"],
    );
    place.run(&["patch", "compose.yml", "wrong.json"]).expect(
        2,
        "",
        &["wrong.json: a JSON Patch is a list of operations"],
    );
    place.run(&["patch", "compose.yml", "good.json", "-n"]).expect(0, "--- compose.yml\n+++ compose.yml (changed)\n@@ -6,5 +6,3 @@\n \n     environment:\n       DEBUG: no\n-  db:\n-    image: postgres\n", &["nothing was written"]);
    place.run(&["patch", "-", "-"]).expect(2, "", &["only one of the two"]);
    place
        .run(&["patch", "k8s.yml", "good.json"])
        .expect(2, "", &["choose one with --document"]);
    assert_eq!(place.all(), before);
    place
        .run(&["patch", "compose.yml", "good.json"])
        .expect(0, "", &["changed compose.yml (2 lines removed"]);
    assert_eq!(
        place.read("compose.yml"),
        COMPOSE.replace("  db:\n    image: postgres\n", "")
    );
    let patch = "- {op: replace, path: /port, value: 81}\n";
    place
        .run_with(patch, &["patch", "k8s.yml", "-", "--document", "Service/web"])
        .expect(0, "", &["changed k8s.yml"]);
    assert_eq!(place.read("k8s.yml"), STREAM.replace("port: 80", "port: 81"));
}

#[test]
fn every_value_has_a_line_with_its_path() {
    let place = Workplace::new(&[
        ("compose.yml", COMPOSE),
        ("k8s.yml", STREAM),
        ("text.yml", "a: |\n  one\n  two\tx\n\"b.c\": []\n"),
    ]);
    let all = "services.web.image\tnginx:1.25\nservices.web.ports[0]\t80:80\nservices.web.ports[1]\t443\n\
               services.web.environment.DEBUG\tno\nservices.db.image\tpostgres\n";
    for arguments in [
        vec!["paths", "compose.yml"],
        vec!["compose.yml"],
        vec!["compose.yml", "--plain"],
    ] {
        place.run(&arguments).expect(0, all, &[]);
    }
    let web = all.split_inclusive('\n').take(4).collect::<String>();
    for arguments in [
        vec!["paths", "compose.yml", "services.web"],
        vec!["paths", "compose.yml:3"],
        vec!["compose.yml:3"],
    ] {
        place.run(&arguments).expect(0, &web, &[]);
    }
    place.run_with("a: 1\n", &["-"]).expect(0, "a\t1\n", &[]);
    place
        .run(&["text.yml"])
        .expect(0, "a\tone\\ntwo\\tx\\n\n\"b.c\"\t[]\n", &[]);
    let stream = place.run(&["paths", "k8s.yml"]);
    assert!(
        stream.output.contains("spec.replicas\t2\tDeployment/worker\n"),
        "{}",
        stream.output
    );
    place
        .run(&["paths", "k8s.yml", "--document", "3"])
        .expect(0, "kind\tService\nmetadata.name\tweb\nport\t80\n", &[]);
}

#[test]
fn why_explains_what_programs_read() {
    let place = Workplace::new(&[
        ("compose.yml", COMPOSE),
        ("base.yml", "base: &base {level: 1.10}\nuse: {<<: *base}\n"),
    ]);
    let expected = "services.web.environment.DEBUG: no\n  line 8, column 14\n  YAML 1.1 (PyYAML, Ansible, Ruby): false\n  \
                    YAML 1.2 (npm yaml): the text \"no\"\n  Write \"no\" in quotes if it is a text, or false if it is a switch.\n";
    place
        .run(&["why", "compose.yml", "services.web.environment.DEBUG"])
        .expect(0, expected, &[]);
    place.run(&["why", "compose.yml:8"]).expect(0, expected, &[]);
    let used = place.run(&["why", "base.yml", "use.level"]);
    assert!(
        used.output.contains("comes from &base on line 1, through << on line 2"),
        "{}",
        used.output
    );
    place
        .run(&["why", "base.yml", "use.levle"])
        .expect(2, "", &["did you mean confq why base.yml use.level"]);
}

/// A shell removes the quotes of `"@ops"`, so a tip that only says "in quotes" leads in a circle.
#[test]
fn a_tip_for_a_value_works_if_it_is_copied() {
    let text = "web:\n  image: nginx\n  port: 80\n";
    let place = Workplace::new(&[]);
    for (path, value, shown, expected) in [
        (
            "web.image",
            "",
            "'' --text writes an empty text, null with",
            "image: \"\"",
        ),
        (
            "web.port",
            "",
            "'' --text writes an empty text, null with",
            "port: \"\"",
        ),
        (
            "web.new",
            "@ops",
            "'@ops' --text writes it as a text\n",
            "new: \"@ops\"",
        ),
        (
            "web.new",
            "%d.%m",
            "%d.%m --text writes it as a text\n",
            "new: \"%d.%m\"",
        ),
        ("web.new", "[a", "'[a' --text writes it as a text\n", "new: \"[a\""),
        (
            "web.new",
            "#ff8800",
            "'#ff8800' --text writes it as a text\n",
            "new: \"#ff8800\"",
        ),
        (
            "web.new",
            "*.txt",
            "'*.txt' --text writes it as a text, otherwise",
            "new: \"*.txt\"",
        ),
    ] {
        place.write("c.yml", text);
        let tip = format!("  tip: confq set c.yml {path} {shown}");
        place.run(&["set", "c.yml", path, value]).expect(2, "", &[&tip]);
        place.run(&["set", "c.yml", path, value, "--text"]).says(0, &[]);
        assert!(place.read("c.yml").contains(expected), "{}", place.read("c.yml"));
    }
    // --text would be for the other values too
    for (value, quoted) in [("", "\"\""), ("@ops", "\"@ops\""), ("*x", "\"*x\"")] {
        for (before, path, after) in [
            (["web.port", "81"].as_slice(), "web.new", [].as_slice()),
            (&[], "web.image", &["--yaml"]),
        ] {
            place.write("c.yml", text);
            let with = |value| [&["set", "c.yml"], before, &[path, value], after].concat();
            place
                .run(&with(value))
                .expect(2, "", &[&format!("  tip: '{quoted}' writes ")]);
            place.run(&with(quoted)).says(0, &[]);
            assert!(
                place.read("c.yml").contains(&format!(": {quoted}\n")),
                "{}",
                place.read("c.yml")
            );
        }
    }
    place.write("k8s/a.yml", text);
    for (path, value, shown) in [
        ("web.image", "", "'' --text writes an empty text"),
        ("web.port", "@ops", "'@ops' --text writes it as a text"),
        ("web.port", "*x", "'*x' --text writes it as a text"),
    ] {
        let tip = format!("  tip: confq set k8s {path} {shown}");
        place.run(&["set", "k8s", path, value]).expect(2, "", &[&tip]);
    }
    assert_eq!(place.read("k8s/a.yml"), text);
}

#[test]
fn a_lost_end_of_a_value_is_said() {
    let place = Workplace::new(&[("c.yml", "web:\n  port: 80\n")]);
    let note = "#123 is read as a comment, use --text to keep it a text";
    place
        .run(&["set", "c.yml", "web.password", "abc #123"])
        .expect(0, "", &[&format!("note: c.yml: {note}")]);
    assert_eq!(place.read("c.yml"), "web:\n  port: 80\n  password: abc #123\n");
    place
        .run(&["set", "c.yml", "web.port", "81 #123"])
        .expect(0, "", &[&format!("note: c.yml: line 2: {note}")]);
    place
        .run(&["set", "c.yml", "web.secret", "abc #123", "--text"])
        .expect(0, "", &["1 line added"]);
    assert!(place.read("c.yml").ends_with("  secret: \"abc #123\"\n"));
}

/// `*.example.com` is an alias for YAML, and without its anchor no program can read the file.
#[test]
fn a_star_needs_an_anchor_or_quotes() {
    let files = [
        ("a.yml", "a: 1\nl: [1]\n"),
        ("text.yml", "a: x\n"),
        ("empty.yml", ""),
        ("comment.yml", "# hosts\n"),
        ("anchor.yml", "a: &x 1\n"),
        ("old.yml", "a: *x\nb: 1\n"),
        ("patch.yml", "- {op: add, path: /new, value: *x}\n"),
    ];
    let place = Workplace::new(&files);
    let before = place.all();
    let no_anchor = "the alias \"*...\" has no anchor before it\n\n  tip: ";
    let host = "*.example.com";
    for (arguments, start) in [
        (vec!["a.yml", "host", host], "a.yml: host cannot be added: "),
        (vec!["a.yml", "a", host], "a.yml: a cannot be set: "),
        (vec!["a.yml", "l[+]", host], "a.yml: l[+] cannot be added: "),
        (vec!["a.yml:1", host], "a.yml: a cannot be set: "),
        (vec!["a.yml", "a", "2", "host", host], "a.yml: host cannot be added: "),
        (
            vec!["a.yml", "x.y.host", host, "--create"],
            "a.yml: x.y.host cannot be added: ",
        ),
        (
            vec!["a.yml", "host", host, "--dry-run"],
            "a.yml: host cannot be added: ",
        ),
        (vec!["empty.yml", "host", host], "empty.yml: host cannot be added: "),
        (
            vec!["empty.yml", "x.host", host, "--create"],
            "empty.yml: x.host cannot be added: ",
        ),
        (vec!["comment.yml", "host", host], "comment.yml: host cannot be added: "),
        (vec!["old.yml", "b", host], "old.yml: b cannot be set: "),
    ] {
        place.run(&[vec!["set"], arguments].concat()).expect(
            2,
            "",
            &[
                &format!("error: {start}{no_anchor}"),
                "writes it as a text, otherwise check the name",
            ],
        );
    }
    let in_quotes = "tip: check the name, or put the text in quotes if the * belongs to it";
    for arguments in [
        ["set", "a.yml", "new", "[*x]"].as_slice(),
        &["set", "empty.yml", "new", "{a: *x}"],
        &["patch", "a.yml", "patch.yml"],
        &["patch", "empty.yml", "patch.yml"],
    ] {
        let messages = ["the alias \"*x\" has no anchor before it", in_quotes];
        place.run(arguments).expect(2, "", &messages);
    }
    place
        .run_with("a: 1\n", &["set", "-", "host", host])
        .expect(2, "", &[no_anchor]);
    assert_eq!(place.all(), before);

    for (file, arguments, expected) in [
        (
            "a.yml",
            vec!["host", host, "--text"],
            "a: 1\nl: [1]\nhost: \"*.example.com\"\n",
        ),
        ("empty.yml", vec!["host", "'*.example.com'"], "host: '*.example.com'\n"),
        (
            "comment.yml",
            vec!["hosts", "{a: &x 1, b: *x}"],
            "# hosts\nhosts: {a: &x 1, b: *x}\n",
        ),
        ("text.yml", vec!["a", host], "a: \"*.example.com\"\n"),
        ("anchor.yml", vec!["b", "*x"], "a: &x 1\nb: *x\n"),
        ("old.yml", vec!["b", "2"], "a: *x\nb: 2\n"),
    ] {
        place
            .run(&[vec!["set", file], arguments].concat())
            .expect(0, "", &["changed "]);
        assert_eq!(place.read(file), expected);
    }
}

#[test]
fn a_repair_says_what_is_left() {
    let place = Workplace::new(&[("a.yml", "a: \"x\nb: *foo\n"), ("b.yml", "a: \"x\nb: 1\n")]);
    place.run(&["get", "a.yml", "b"]).expect(
        2,
        "",
        &["After this change one thing is left: line 2, the alias \"*foo\" has no anchor before it. Nothing was written, "],
    );
    place.run(&["get", "b.yml", "b"]).expect(
        2,
        "",
        &["With this change the file can be read. Nothing was written, confq lint b.yml --repair writes it."],
    );
}

/// Such as `command[-c=]` for `-c=/etc/app.conf`.
#[test]
fn paths_from_the_log_lead_to_the_same_texts() {
    let start = "command:\n  - run\n  - -c=/etc/a.conf # main\n  - --verbose\n";
    let place = Workplace::new(&[("a.yml", &format!("{start}env: [PORT=80, HOST, A=1, A=2]\n"))]);
    for (path, expected) in [
        ("command[-c=]", "-c=/etc/a.conf\n"),
        ("command[--verbose=]", "--verbose\n"),
        ("env[PORT=]", "PORT=80\n"),
        ("env[\"HOST\"=]", "HOST\n"),
    ] {
        place.run(&["get", "a.yml", path]).expect(0, expected, &[]);
    }
    place
        .run(&["get", "a.yml", "env[A=]"])
        .expect(2, "", &["2 items fit, the first is [2]"]);
    place.run(&["get", "a.yml", "env[POR=]"]).expect(
        2,
        "",
        &["no item of the list is the text POR or starts with POR="],
    );
    place
        .run(&["set", "a.yml", "env[PORT=]", "PORT=90"])
        .expect(0, "", &["1 line changed"]);
    place
        .run(&["delete", "a.yml", "command[-c=]", "env[HOST=]"])
        .expect(0, "", &["changed a.yml"]);
    let expected = "command:\n  - run\n  - --verbose\nenv: [PORT=90, A=1, A=2]\n";
    assert_eq!(place.read("a.yml"), expected);
    place
        .run(&["set", "*.yml", "env[PORT=]", "PORT=70"])
        .expect(0, "", &["1 value in 1 file changed"]);
    assert!(place.read("a.yml").contains("[PORT=70, "));
}

#[test]
fn broken_files_name_their_line() {
    let place = Workplace::new(&[
        ("broken.yml", "a: 1\nb: c: d\n"),
        ("chart.yaml", "{{ if x }}\na: 1\n{{ end }}\nb: c: d\n"),
    ]);
    place.run(&["get", "broken.yml", "a"]).expect(
        2,
        "",
        &[
            "error: broken.yml:2: ",
            "\n\n  possible repair: ",
            "\n  + 2 | b: \"...: ...\"\n",
            "Nothing was written, confq lint broken.yml --repair writes it.\n",
        ],
    );
    place.run(&["get", "chart.yaml", "a"]).expect(
        2,
        "",
        &["chart.yaml:4: this template cannot be read", "so no repair is shown"],
    );
    std::fs::write(place.path("wide.yml"), b"\xff\xfea\x00").unwrap();
    std::fs::write(place.path("image.png"), b"a\n\x89PNG").unwrap();
    place
        .run(&["get", "wide.yml", "a"])
        .expect(2, "", &["wide.yml: this text is UTF-16"]);
    place.run(&["get", "image.png", "a"]).expect(
        2,
        "",
        &["image.png: this is not UTF-8 text, the byte 0x89 is not UTF-8 on line 2"],
    );
}

#[test]
fn a_broken_patch_is_explained_under_its_own_name() {
    let place = Workplace::new(&[("a.yml", "a: 1\n"), ("patch.yml", "- op: remove\n  path: \"/a\n")]);
    place.run(&["patch", "a.yml", "patch.yml"]).expect(
        2,
        "",
        &[
            "error: patch.yml:2: the quote \" that opens here is never closed",
            "possible repair: ",
        ],
    );
    assert_eq!(place.read("a.yml"), "a: 1\n");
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
        .expect(0, "", &["template, not everything is checked"]);
}

/// For Helm this is an action, and Ansible needs quotes around it.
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
            "confq set play.yml vars.port '{{ http_port }}' --text puts it in quotes",
            "confq set play.yml vars.port 80 --yaml replaces it",
        ],
    );
    // quotes would make a text of what Helm writes there
    let helm = "a: {{ toYaml .Values.a }}\n";
    let ran = place.run_with(helm, &["set", "-", "a", "1"]);
    ran.expect(
        2,
        "",
        &["tip: change the template itself", "set - a 1 --yaml replaces it"],
    );
    assert!(!ran.messages.contains("in quotes"), "{}", ran.messages);
    place
        .run_with(helm, &["set", "-", "a", "1", "--yaml"])
        .expect(0, "a: 1\n", &[]);
    place
        .run_with("a: {}\n", &["set", "-", "a", "{{ toYaml .Values.a }}"])
        .expect(0, helm, &[]);
    // a text in an action could be a password
    let default = "vars:\n  password: {{ pw | default('hunter2') }}\n";
    let ran = place.run_with(default, &["set", "-", "vars.password", "x"]);
    ran.expect(
        2,
        "",
        &["the template action {{ pw | default('...') }} on line 2 belongs to this value"],
    );
    assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
    place
        .run(&["lint", "t.yaml"])
        .expect(0, "", &["t.yaml: template, not everything is checked (line 2"]);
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

#[cfg(test)]
#[cfg(unix)]
mod editing {
    use super::workplace::Ran;
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    /// The editor is a script that gets the file as `$1`.
    fn editing(script: &str) -> Workplace {
        let mut place = Workplace::new(&[("compose.yml", COMPOSE)]);
        let editor = place.path("../editor.sh");
        fs::write(&editor, script).unwrap();
        place.set("EDITOR", &format!("sh '{}'", editor.display()));
        place
    }

    #[test]
    fn a_part_is_put_back() {
        let place = editing(
            "perl -e 'printf qq(%o %s\\n), (stat $ARGV[0])[2] & 07777, $ARGV[0]' \"$1\" > ../log; cat \"$1\" >> ../log; perl -pi -e s/1.25/1.29/ \"$1\"",
        );
        place
            .run(&["edit", "compose.yml", "services.web"])
            .expect(0, "", &["changed compose.yml (1 line changed"]);
        assert_eq!(place.read("compose.yml"), COMPOSE.replace("1.25", "1.29"));
        let log = place.read("../log");
        assert!(
            log.starts_with("600 ") && log.contains("/services-web.yml\nimage: 'nginx:1.25' # the page\nports:"),
            "{log}"
        );
        assert_eq!(place.names(), ["compose.yml"]);
        place
            .run(&["edit", "compose.yml:4"])
            .expect(0, "", &["nothing was edited, compose.yml stays as it is"]);
    }

    #[test]
    fn a_block_text_stays_one_behind_a_last_line_of_blanks() {
        let place = editing("printf '|\\n  x\\n  y\\n  ' > \"$1\"");
        fs::write(place.path("run.yml"), "a: 1\nb: |\n  x").unwrap();
        place.run(&["edit", "run.yml", "b"]).expect(0, "", &["changed run.yml"]);
        assert_eq!(place.read("run.yml"), "a: 1\nb: |\n  x\n  y\n");
    }

    #[test]
    fn a_mistake_can_be_edited_again_or_given_up() {
        let place = editing("perl -pi -e 's/: /: [/' \"$1\"");
        place.run_with("n\n", &["edit", "compose.yml", "services.db"]).expect(
            2,
            "",
            &[
                "this is not valid YAML: line ",
                "Edit again? [Y/n] ",
                "gave up, compose.yml stays as it is",
            ],
        );
        assert_eq!(place.names(), ["compose.yml"]);
        for kept in ["compose.yml.edited", "compose.yml.edited-2"] {
            place
                .run(&["edit", "compose.yml", "services.db"])
                .expect(2, "", &[&format!("your text is in {kept}")]);
            assert_eq!(place.read(kept), "image: [postgres\n");
            assert_eq!(
                fs::metadata(place.path(kept)).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert_eq!(place.read("compose.yml"), COMPOSE);
    }

    #[test]
    fn somebody_elses_change_is_never_lost() {
        let place = editing("echo '# other' >> compose.yml; perl -pi -e s/nginx/caddy/ \"$1\"");
        place.run(&["edit", "compose.yml", "services.web.image"]).expect(
            2,
            "",
            &["compose.yml was changed in the meantime and stays as it is now, your text is in compose.yml.edited"],
        );
        assert_eq!(place.read("compose.yml"), format!("{COMPOSE}# other\n"));
        assert_eq!(place.read("compose.yml.edited"), "'caddy:1.25' # the page\n");
    }

    /// As after `:w` and `:cq` in vi, or if the editor crashes.
    #[test]
    fn a_saved_text_is_kept_if_the_editor_fails() {
        let place = editing("perl -pi -e s/nginx/caddy/ \"$1\"; exit 1");
        let said = [
            "ended with an error (exit status 1), compose.yml stays as it is, your text is in compose.yml.edited",
            "tip: VISUAL='cp compose.yml.edited' confq edit compose.yml services.web puts it into the file",
        ];
        let ran = place.run(&["edit", "compose.yml", "services.web"]);
        ran.expect(2, "", &said);
        assert_eq!(place.read("compose.yml"), COMPOSE);
        assert!(
            place
                .read("compose.yml.edited")
                .starts_with("image: 'caddy:1.25' # the page\n")
        );
        follow_tip(&place, &ran);
        assert_eq!(place.read("compose.yml"), COMPOSE.replace("nginx", "caddy"));
    }

    /// Runs the command of the tip in a shell where another editor is set.
    fn follow_tip(place: &Workplace, ran: &Ran) {
        let (_, tip) = ran.messages.split_once("tip: ").unwrap();
        let command = tip.trim_end().strip_suffix(" puts it into the file").unwrap();
        let command = command.replace("confq edit", &format!("'{}' edit", env!("CARGO_BIN_EXE_confq")));
        let mut shell = std::process::Command::new("sh");
        shell
            .args(["-c", &command])
            .current_dir(place.path(""))
            .env("VISUAL", "false");
        assert!(shell.output().unwrap().status.success(), "{command}");
    }

    #[test]
    fn the_tip_finds_the_part_again_after_a_change_elsewhere() {
        for (added, words, tip) in [
            (
                "# top\\n",
                &["edit", "compose.yml:4"][..],
                "confq edit compose.yml services.web.image puts it",
            ),
            (
                "a: 1\\n---\\n",
                &["edit", "compose.yml", "services.web.image"],
                "confq edit compose.yml services.web.image --document 2 puts it",
            ),
        ] {
            let place = editing(&format!(
                "printf '{added}' > new; cat compose.yml >> new; mv new compose.yml; perl -pi -e s/nginx/caddy/ \"$1\""
            ));
            let ran = place.run(words);
            ran.expect(2, "", &["compose.yml was changed in the meantime", tip]);
            let theirs = place.read("compose.yml");
            assert_ne!(theirs, COMPOSE);
            follow_tip(&place, &ran);
            assert_eq!(place.read("compose.yml"), theirs.replace("nginx", "caddy"));
        }
    }

    #[test]
    fn no_tip_takes_back_a_change_in_the_same_part() {
        for (script, reason) in [
            ("", "compose.yml was changed in the meantime"),
            (
                "; exit 1",
                "ended with an error (exit status 1), compose.yml stays as it is",
            ),
        ] {
            let place = editing(&format!(
                "perl -pi -e s/443/444/ compose.yml; perl -pi -e s/nginx/caddy/ \"$1\"{script}"
            ));
            let ran = place.run(&["edit", "compose.yml", "services.web"]);
            let tip = "tip: services.web was changed too or has moved, compare it with your text first";
            ran.expect(2, "", &[reason, "your text is in compose.yml.edited", tip]);
            assert!(!ran.messages.contains("VISUAL"), "{}", ran.messages);
            assert_eq!(place.read("compose.yml"), COMPOSE.replace("443", "444"));
        }
        let place = editing("rm compose.yml; perl -pi -e s/nginx/caddy/ \"$1\"");
        let ran = place.run(&["edit", "compose.yml", "services.web"]);
        ran.expect(
            2,
            "",
            &["there is no file compose.yml, your text is in compose.yml.edited"],
        );
        assert!(!ran.messages.contains("compare"), "{}", ran.messages);
    }

    #[test]
    fn nothing_is_written_if_the_editor_fails() {
        for (script, expected) in [
            (
                "exit 1",
                "ended with an error (exit status 1), compose.yml stays as it is",
            ),
            (": > \"$1\"", "the text is empty, so compose.yml stays as it is"),
        ] {
            let place = editing(script);
            place
                .run(&["edit", "compose.yml", "services.web"])
                .expect(2, "", &[expected]);
            assert_eq!(place.names(), ["compose.yml"]);
        }
        let place = editing("echo started > ../started");
        place
            .run(&["edit", "-", "a"])
            .expect(2, "", &["standard input cannot be edited"]);
        place
            .run(&["edit", "compose.yml", "services.x"])
            .expect(2, "", &["there is nothing at services.x"]);
        fs::set_permissions(place.path("compose.yml"), fs::Permissions::from_mode(0o444)).unwrap();
        place
            .run(&["edit", "compose.yml", "services.web"])
            .expect(2, "", &["compose.yml is read-only"]);
        assert!(!place.path("../started").exists(), "the editor was started");
    }
}

#[test]
fn delete_removes_exactly_the_named_items() {
    let list = |items: &str| -> String {
        let lines = items.chars().map(|item| format!("  - {item}\n"));
        format!("l:\n{}", lines.collect::<String>())
    };
    for (paths, left) in [
        (["l[2]", "/l/2"], "abdefghijkl"),
        (["/l/2", "l[2]"], "abdefghijkl"),
        (["/l/1", "l[2]"], "adefghijkl"),
        (["l[1]", "/l/2"], "adefghijkl"),
        (["/l/1", "l.2"], "adefghijkl"),
        (["l[2]", "l[10]"], "abdefghijl"),
        (["/l/2", "/l/10"], "abdefghijl"),
        (["/l/10", "l[9]"], "abcdefghil"),
    ] {
        let all = list("abcdefghijkl");
        let place = Workplace::new(&[("a.yml", &all), ("b/a.yml", &all)]);
        for (name, file) in [("a.yml", "a.yml"), ("b", "b/a.yml")] {
            let shown = place.run(&["delete", name, paths[0], paths[1]]);
            assert_eq!(shown.code, 0, "{}", shown.messages);
            assert_eq!(place.read(file), list(left), "{file} without {paths:?}");
        }
    }
}

#[test]
fn the_list_of_documents_has_the_lines_of_the_value() {
    let place = Workplace::new(&[("k8s.yml", STREAM)]);
    for (path, lines) in [
        ("spec.replicas", ["4", "9"]),
        ("spec", ["3", "8"]),
        ("metadata", ["2:1", "7:1"]),
    ] {
        let ran = place.run(&["get", "k8s.yml", path]);
        for (name, line) in [("Deployment/web", lines[0]), ("Deployment/worker", lines[1])] {
            let shown = ran.messages.lines().find(|shown| shown.contains(name)).unwrap();
            assert!(shown.ends_with(&format!(" line {line}")), "{shown}");
            // the line leads to the value
            let named = place.run(&["get", "--path", &format!("k8s.yml:{line}")]);
            assert_eq!(named.output, format!("{path}\n"));
        }
    }
}

#[test]
fn a_new_comment_is_a_change_too() {
    let place = Workplace::new(&[]);
    for (text, arguments, expected, message) in [
        (
            "steps:\n  - uses: a@1f # v6\n",
            vec!["a.yml:2", "a@1f # v7"],
            "steps:\n  - uses: a@1f # v7\n",
            "a.yml:2  steps[0].uses  changed\n",
        ),
        (
            "a: 1 # old\n",
            vec!["a.yml:1", "1 # new"],
            "a: 1 # new\n",
            "1 line changed",
        ),
        ("a: 1\n", vec!["a.yml:1", "1 # new"], "a: 1 # new\n", "1 line changed"),
        (
            "a: 1 # old\n---\na: 1\n---\na: 1 # new\n",
            vec!["a.yml", "a", "1 # new", "--all-documents"],
            "a: 1 # new\n---\na: 1 # new\n---\na: 1 # new\n",
            "2 lines changed",
        ),
        (
            "a: 1 # old\nb: 1 # new\nc: 2\n",
            vec!["a.yml", "[*]", "1 # new"],
            "a: 1 # new\nb: 1 # new\nc: 1 # new\n",
            "2 lines changed",
        ),
        (
            "kind: x\na: 1 # old\n",
            vec![".", "a", "1 # new", "--where", "kind=x"],
            "kind: x\na: 1 # new\n",
            "1 value in 1 file changed",
        ),
        (
            "a:\n  b: 1 # old\n",
            vec!["a.yml:1", "{b: 1} # new"],
            "a: # old\n  {b: 1} # new\n",
            "changed a.yml",
        ),
        (
            "a:\n  b: 1 # old\n",
            vec![".", "a", "b: 1 # new"],
            "a:\n  b: 1 # new\n",
            "1 value in 1 file changed",
        ),
        (
            "a: 1 # new\n",
            vec!["a.yml:1", "1 # new"],
            "a: 1 # new\n",
            "nothing is different",
        ),
        ("a: 1 # old\n", vec![".", "a", "1"], "a: 1 # old\n", "1 is so already"),
    ] {
        place.write("a.yml", text);
        let ran = place.run(&[&["set"], arguments.as_slice(), &["--yaml"]].concat());
        assert_eq!(ran.code, 0, "{arguments:?}: {}", ran.messages);
        assert_eq!(place.read("a.yml"), expected, "{arguments:?}: {}", ran.messages);
        assert!(ran.messages.contains(message), "{arguments:?}: {}", ran.messages);
    }
}

#[test]
fn a_place_in_a_folder_leads_back_to_its_value() {
    let text = "a: {x: 1, y: 2}\nl: [1, {z: 3}]\nb:\n  - name: q\n    ports: [80,\n      443]\n";
    let place = Workplace::new(&[("k/a.yml", text)]);
    for path in ["a[*]", "l[*]", "[**].z", "b[*]", "b[*].ports[*]", "[*]"] {
        let ran = place.run(&["get", "--path", "k", path]);
        assert!(ran.code == 0 && !ran.output.is_empty(), "{path}: {}", ran.messages);
        for line in ran.output.lines() {
            let (at, path) = line.split_once('\t').unwrap();
            place.run(&["get", "--path", at]).expect(0, &format!("{path}\n"), &[]);
        }
    }
}

/// As in 1.0, where a script could read it.
#[test]
fn only_an_item_of_a_list_has_its_column_in_a_list_of_changes() {
    let text = "a: 5\nb: {c: 1}\nl: [1, 2]\nm:\n  x: 1\nn:\n  - y: 1\n  - [1]\n  - 5\n";
    let place = Workplace::new(&[("k/a.yml", text)]);
    let ran = place.run(&["delete", "k", "a", "b", "l", "m", "n[0]", "n[1]", "n[2]", "-n"]);
    let places = ran.output.lines().filter_map(|line| line.split("  ").next());
    let expected = ["1", "2", "3", "4", "7:3", "8:3", "9"].map(|line| format!("k/a.yml:{line}"));
    assert_eq!(places.collect::<Vec<_>>(), expected);
    let ran = place.run(&["set", "k", "b", "{c: 2}", "n[1]", "[3]", "--yaml", "-n"]);
    let expected = "k/a.yml:2    b     {c: 1} -> {c: 2}\nk/a.yml:8:3  n[1]  [1] -> [3]\n";
    assert_eq!(ran.output, expected);
}

#[test]
fn a_changed_line_says_which_value_it_was() {
    let text = "- alias: one\n  mode: single\n- alias: two\n";
    for (arguments, message) in [
        (vec!["delete", "a.yml:1"], "a.yml:1  [0].alias  removed\n"),
        (vec!["delete", "a.yml:3:1"], "a.yml:3:1  [1]  removed\n"),
        (
            vec!["set", "a.yml:2", "queued"],
            "a.yml:2  [0].mode  changed\nchanged a.yml (1 line changed",
        ),
        (
            vec!["set", "a.yml:2", "single"],
            "a.yml stays as it is, nothing is different",
        ),
    ] {
        let place = Workplace::new(&[("a.yml", text)]);
        let ran = place.run(&arguments);
        assert_eq!(ran.code, 0, "{}", ran.messages);
        assert!(
            ran.output.is_empty() && ran.messages.contains(message),
            "{}",
            ran.messages
        );
    }
}

#[test]
fn a_new_key_at_the_top_names_the_same_one_further_down() {
    let text = "alias: x\nactions:\n  - entity_id: a\n    target: {area: b}\n";
    let place = Workplace::new(&[("a.yml", text)]);
    for (arguments, other) in [
        (vec!["entity_id", "light.b"], Some("actions[0].entity_id")),
        (vec!["target.area", "c", "--create"], Some("actions[0].target")),
        (vec!["mode", "single"], None),
        (vec!["actions[0].alias", "y"], None),
    ] {
        let ran = place.run(&[&["set", "a.yml"][..], &arguments, &["--dry-run"]].concat());
        ran.says(0, &[" is a new key\n"]);
        if let Some(other) = other {
            ran.says(0, &[&format!("note: a.yml: there is {other} already\n")]);
        } else {
            assert!(!ran.messages.contains("already"), "{}", ran.messages);
        }
    }
}

#[test]
fn a_new_item_where_there_is_no_list_gets_a_way_on() {
    let text = "- triggers:\n    trigger: sun\n  mode: single\n";
    let place = Workplace::new(&[("a.yml", text)]);
    let dash = "tip: every item of a list has a dash in front of it";
    for path in ["[0].triggers", "[0].mode"] {
        let ran = place.run(&["set", "a.yml", &format!("{path}[+]"), "x"]);
        let tip = format!("{dash}, confq edit a.yml '{path}' opens this part\n");
        ran.expect(2, "", &["not a list", &tip]);
    }
    let ran = place.run_with(text, &["set", "-", "[0].mode[+]", "x"]);
    ran.expect(2, "", &[&format!("{dash}\n")]);
    assert_eq!(place.read("a.yml"), text);
}

#[test]
fn a_new_key_with_another_last_letter_is_added_and_the_known_one_is_named() {
    let text = "spec:\n  replicas: 1\n  port: 80\n  env: a\n  on: b\n  v1: c\n";
    for (key, known) in [
        ("replica", Some("replicas")),
        ("ports", Some("port")),
        ("envs", Some("env")),
        // two letters, another letter, a short word and a number are other keys
        ("portal", None),
        ("pord", None),
        ("one", None),
        ("v11", None),
        ("image", None),
    ] {
        let place = Workplace::new(&[("a.yml", text)]);
        let path = format!("spec.{key}");
        let ran = place.run(&["set", "a.yml", &path, "3"]);
        ran.says(
            0,
            &[
                &format!("note: a.yml: {path} is a new key\n"),
                "changed a.yml (1 line added",
            ],
        );
        match known {
            Some(known) => assert!(
                ran.messages
                    .contains(&format!("note: a.yml: there is spec.{known} already\n"))
            ),
            None => assert!(!ran.messages.contains("already"), "{}", ran.messages),
        }
        assert_eq!(place.read("a.yml"), format!("{text}  {key}: 3\n"));
        // whoever says that it is new knows it
        place.write("a.yml", text);
        let ran = place.run(&["set", "a.yml", &path, "3", "--create"]);
        assert!(ran.code == 0 && !ran.messages.contains("already"), "{}", ran.messages);
    }
}

#[test]
fn a_failed_test_of_a_patch_does_not_show_the_value() {
    let place = Workplace::new(&[
        ("one.yml", "db: {password: hunter2}\n"),
        ("two.yml", "a: 1\n---\ndb: {password: hunter2}\n"),
        ("first.yml", "[{op: test, path: /db/password, value: secret}]\n"),
        (
            "second.yml",
            "[{op: add, path: /db/user, value: ada}, {op: test, path: /db/user, value: bob}]\n",
        ),
        ("whole.yml", "[{op: test, path: \"\", value: secret}]\n"),
    ]);
    let before = place.all();
    for (arguments, tip) in [
        (
            vec!["one.yml", "first.yml"],
            "tip: confq get one.yml /db/password shows the value\n",
        ),
        (
            vec!["two.yml", "first.yml", "--document", "2"],
            "tip: confq get two.yml /db/password --document 2 shows the value\n",
        ),
        (
            vec!["one.yml", "whole.yml"],
            "tip: confq get one.yml '' shows the value\n",
        ),
        // the value is not the one in the file
        (vec!["one.yml", "second.yml"], "wants, after the operations before it"),
    ] {
        let ran = place.run(&[&["patch"], &arguments[..]].concat());
        ran.expect(1, "", &["has another value than the test wants", tip]);
        for value in ["hunter2", "secret", "ada", "bob"] {
            assert!(!ran.messages.contains(value), "{}", ran.messages);
        }
        assert_eq!(ran.messages.contains("confq get"), tip.contains("confq get"));
    }
    let ran = place.run_with("db: {password: hunter2}\n", &["patch", "-", "first.yml"]);
    ran.expect(1, "", &["has another value"]);
    assert!(!ran.messages.contains("confq get") && !ran.messages.contains("hunter2"));
    assert_eq!(place.all(), before);
}

#[test]
fn patch_names_add_only_where_it_works() {
    let text = "services:\n  web: {image: x}\n";
    for (path, is_right) in [
        ("/services/web/port", true),
        ("/services/nn", true),
        ("/services/nn/zz", false),
        ("/nn/zz/y", false),
    ] {
        let place = Workplace::new(&[("p.yml", text)]);
        let patch = |name: &str| format!("[{{op: {name}, path: {path}, value: 1}}]");
        let ran = place.run_with(&patch("replace"), &["patch", "p.yml", "-"]);
        assert_eq!(ran.code, 2, "{}", ran.messages);
        assert_eq!(
            ran.messages.contains("the operation add makes a new key"),
            is_right,
            "{}",
            ran.messages
        );
        let added = place.run_with(&patch("add"), &["patch", "p.yml", "-"]);
        assert_eq!(added.code == 0, is_right, "{}", added.messages);
    }
}

#[test]
fn delete_with_a_line_takes_one_of_two_equal_keys() {
    let text = "web:\n  image: a\n  ports: [1]\n  image: b\nx: 1\n";
    let note = "note: a.yml: line 4: until now this value counted for most programs, now the one on line 2 does";
    for (line, more, left, messages) in [
        (
            "a.yml:2",
            "",
            "web:\n  ports: [1]\n  image: b\nx: 1\n",
            "a.yml:2  web.image  removed\n",
        ),
        ("a.yml:4", "", "web:\n  image: a\n  ports: [1]\nx: 1\n", note),
        (
            "a.yml:4",
            "x",
            "web:\n  image: a\n  ports: [1]\n",
            "a.yml:4  web.image  removed\n",
        ),
        ("a.yml:4", "[*].ports", "web:\n  image: a\nx: 1\n", note),
    ] {
        let place = Workplace::new(&[("a.yml", text)]);
        let words = ["delete", line, more];
        let ran = place.run(words.split_at(if more.is_empty() { 2 } else { 3 }).0);
        ran.says(0, &[messages]);
        assert_eq!(place.read("a.yml"), left);
    }
}

#[test]
fn the_tip_for_two_equal_keys_removes_the_one_that_most_programs_do_not_read() {
    let place = Workplace::new(&[
        ("a.yml", "web:\n  image: a\n  image: b\n"),
        ("one.yml", "{a: 1, b: 2, a: 3}\n"),
        ("t.yml", "{{ if .x }}\na: 1\n{{ else }}\na: 2\n{{ end }}\n"),
    ]);
    for (command, tip) in [
        (
            ["set", "a.yml", "web.image", "c"],
            "tip: confq delete a.yml:2 removes the first one",
        ),
        (
            ["get", "a.yml", "web.image", ""],
            "tip: confq delete a.yml:2 removes the first one",
        ),
        (
            ["delete", "one.yml", "a", ""],
            "tip: confq delete one.yml:1:2 removes the first one",
        ),
        (["delete", "t.yml:2", "", ""], "tip: change it in the template yourself"),
    ] {
        let words: Vec<_> = command.into_iter().filter(|word| !word.is_empty()).collect();
        place.run(&words).says(2, &[tip]);
    }
    let ran = place.run(&["delete", "one.yml:1:2"]);
    assert_eq!((ran.code, place.read("one.yml").as_str()), (0, "{b: 2, a: 3}\n"));
}

#[test]
fn a_line_with_an_action_shows_no_text_of_it() {
    let place = Workplace::new(&[(
        "a.yml",
        "pw: {{ x | default(\"hunter2\") }}\nb: [{{ y | default('s3cret') }}, 1]\n",
    )]);
    for (command, code) in [("set", 2), ("delete", 0), ("why", 0), ("get", 0)] {
        let value: &[&str] = if command == "set" { &["new"] } else { &[] };
        let ran = place.run(&[&[command, "a.yml:1"], value].concat());
        assert_eq!(ran.code, code, "{command}: {}", ran.messages);
        assert!(!ran.messages.contains("hunter2"), "{command}: {}", ran.messages);
        place.write(
            "a.yml",
            "pw: {{ x | default(\"hunter2\") }}\nb: [{{ y | default('s3cret') }}, 1]\n",
        );
        let several = place.run(&[&[command, "a.yml:2"], value].concat());
        several.expect(2, "", &["line 2 has 2 values: b[0] (column 5), b[1] (column 34)\n"]);
    }
    let set = place.run(&["set", "a.yml:1", "new"]);
    set.says(
        2,
        &["pw: the template action {{ x | default(\"...\") }} on line 1 belongs to this value"],
    );
}

#[test]
fn lint_shows_no_text_of_an_action() {
    let place = Workplace::new(&[("a.yml", "pw: {{ x | default(\"hunter2\") }}\nimage: {{ image }}\n")]);
    for format in ["text", "json", "sarif", "github"] {
        let ran = place.run(&["lint", "a.yml", "--format", format]);
        assert!(!ran.output.contains("hunter2"), "{format}: {}", ran.output);
        assert!(
            ran.output.contains("{{ image }} without quotes"),
            "{format}: {}",
            ran.output
        );
    }
    let ran = place.run(&["lint", "a.yml"]);
    assert!(
        ran.output.contains("Write '{{ x | default(\"...\") }}' in quotes."),
        "{}",
        ran.output
    );
    assert!(
        ran.output.contains("Write \"{{ image }}\" in quotes."),
        "{}",
        ran.output
    );
}

#[test]
fn a_note_names_a_map_that_contains_itself() {
    let text = "o: 1\nd: &d {a: 1}\ne: *d\n";
    let place = Workplace::new(&[("i.yml", text)]);
    let note = "note: i.yml: line 2: d contains itself now, because d.b is *d, and many programs cannot read that\n";
    let move_it = "[{op: move, from: /e, path: /d/b}]";
    let patch = place.run_with(move_it, &["patch", "i.yml", "-"]);
    patch.expect(0, "", &[note]);
    assert_eq!(place.read("i.yml"), "o: 1\nd: &d {a: 1, b: *d}\n");
    // it did so before
    let set = place.run(&["set", "i.yml", "d.a", "2"]);
    assert!(!set.messages.contains("contains itself"), "{}", set.messages);
    place.write("i.yml", text);
    place.run(&["set", "i.yml", "d.b", "*d", "--yaml"]).says(0, &[note]);
    place.write("i.yml", text);
    let other = place.run_with("[{op: move, from: /e, path: /f}]", &["patch", "i.yml", "-"]);
    assert!(!other.messages.contains("contains itself"), "{}", other.messages);
}

#[test]
fn a_map_that_contains_itself_is_named_once_and_on_its_line() {
    for (text, patch, expected) in [
        (
            "l:\n  - &d\n    a: 1\n  - z: 1\ne: *d\n",
            "[{op: add, path: /l/0, value: 0}, {op: move, from: /e, path: /l/1/b}]",
            vec!["line 2: l[1] contains itself now, because l[1].b is *d,"],
        ),
        // the old circle in l only moves
        (
            "l: &l [1, *l]\nd: &d {a: 1}\ne: *d\n",
            "[{op: add, path: /l/0, value: 0}, {op: move, from: /e, path: /d/b}]",
            vec!["line 2: d contains itself now, because d.b is *d,"],
        ),
        // one goes, another one comes
        (
            "d: &d {a: *d, b: 1}\nx: &x {y: 1}\ne: *x\n",
            "[{op: remove, path: /d/a}, {op: move, from: /e, path: /x/z}]",
            vec!["line 2: x contains itself now, because x.z is *x,"],
        ),
        (
            "d: &d {a: 1}\ne: [*d, *d, *d]\n",
            "[{op: move, from: /e, path: /d/b}]",
            vec!["line 1: d contains itself now, because d.b[0] is *d,"],
        ),
    ] {
        let place = Workplace::new(&[("i.yml", text)]);
        let ran = place.run_with(patch, &["patch", "i.yml", "-"]);
        ran.says(0, &expected);
        assert_eq!(
            ran.messages.matches("contains itself now").count(),
            1,
            "{}",
            ran.messages
        );
    }
}

#[test]
fn a_new_key_for_one_of_several_documents_gets_a_command() {
    const PIPELINE: &str = "spec:\n  inputs: {}\n---\nlint:\n  image: go\ntests:\n  image: go\n";
    let place = Workplace::new(&[("ci.yml", PIPELINE)]);
    let set = ["set", "ci.yml", "lint.timeout", "15 minutes"];
    let message =
        "none of the 2 documents has this path, document 2: there is nothing at lint.timeout: the keys are image";
    let command = "tip: confq set ci.yml lint.timeout '15 minutes' --document 2 adds it";
    place.run(&set).expect(2, "", &[message, command]);
    assert_eq!(place.read("ci.yml"), PIPELINE);
    place
        .run(&[&set[..], &["--document", "2"]].concat())
        .says(0, &["1 line added"]);
    for (arguments, tip) in [
        (
            ["set", "ci.yml", "deploy", "1"].to_vec(),
            "a new key could go into 2 documents, choose one with --document",
        ),
        (
            ["set", "ci.yml", "lint.iamge", "rust"].to_vec(),
            "did you mean confq set ci.yml lint.image rust\n",
        ),
        (
            ["get", "ci.yml", "tsets.image"].to_vec(),
            "did you mean confq get ci.yml tests.image\n",
        ),
    ] {
        place.run(&arguments).expect(2, "", &[tip]);
    }
    let missing = place.run(&["get", "ci.yml", "lint.needs"]);
    missing.expect(2, "", &["document 2: there is nothing at lint.needs"]);
    assert!(!missing.messages.contains("tip"), "{}", missing.messages);
}

#[test]
fn an_alias_of_the_same_value_stays_and_a_note_names_the_ones_that_are_left() {
    const SHOP: &str = "init: &image shop:1\nread: *image\nwrite: *image\n";
    let place = Workplace::new(&[("shop.yml", SHOP)]);
    for (init, read, lines, expected) in [
        (
            "shop:2",
            "shop:2",
            "lines 2, 3",
            "init: &image shop:2\nread: *image\nwrite: *image\n",
        ),
        (
            "shop:2",
            "shop:3",
            "line 3",
            "init: &image shop:2\nread: shop:3\nwrite: *image\n",
        ),
    ] {
        place.write("shop.yml", SHOP);
        let ran = place.run(&["set", "shop.yml", "init", init, "read", read]);
        let note = format!("note: shop.yml: {lines}: the alias *image gets the new value too\n");
        ran.says(0, &[&note]);
        assert_eq!(place.read("shop.yml"), expected);
    }
    place.write("shop.yml", SHOP);
    let json = place.run(&["set", "shop.yml", "[*]", "shop:2", "--format", "json"]);
    assert_eq!(json.output.matches("\"change\"").count(), 3, "{}", json.output);
    assert_eq!(place.read("shop.yml"), SHOP.replace("shop:1", "shop:2"));
    // a pair before it moves the lines
    place.write("moved.yml", "m:\n  z: 1\na: &x one\nc: *x\nd: *x\n");
    let ran = place.run(&["set", "moved.yml", "m.new", "1", "a", "two", "d", "three"]);
    ran.says(0, &["note: moved.yml: line 4: the alias *x gets the new value too\n"]);
    // the item with the alias only moves up
    place.write("list.yml", "a: &x one\nl:\n  - 1\n  - *x\n");
    let patch = "[{op: replace, path: /a, value: two}, {op: remove, path: /l/0}]";
    let ran = place.run_with(patch, &["patch", "list.yml", "-"]);
    ran.says(0, &["note: list.yml: line 4: the alias *x gets the new value too\n"]);
}

#[test]
fn an_alias_stays_as_it_was_or_the_value_is_written() {
    let near = "a: &x one\nb: 1\nc: *x\n";
    let place = Workplace::new(&[("f.yml", near)]);
    for (text, words, expected) in [
        (
            near,
            ["c", "two", "b", "&x 2", "a", "two"].to_vec(),
            "a: &x two\nb: &x 2\nc: two\n",
        ),
        (
            "a: &x one\nm:\n  k: 1\nc: *x\n",
            ["a", "two", "c", "two", "m.new", "&x 2"].to_vec(),
            "a: &x two\nm:\n  k: 1\n  new: &x 2\nc: two\n",
        ),
        (
            "d: &x uno\n{{- if .x }}\na: &x one\n{{- end }}\nb: *x\n",
            ["a", "two", "b", "two"].to_vec(),
            "d: &x uno\n{{- if .x }}\na: &x two\n{{- end }}\nb: two\n",
        ),
        (
            "a: &x one\nc:\n\n  *x # 1\n",
            ["a", "two", "c", "two"].to_vec(),
            "a: &x two\nc:\n\n  *x # 1\n",
        ),
        (
            "a: &x one\nl:\n- 1\n-\n  *x\n- &x 2\n- *x\n",
            ["l[*]", "two", "a", "two"].to_vec(),
            "a: &x two\nl:\n- two\n-\n  *x\n- &x two\n- *x\n",
        ),
    ] {
        for format in ["text", "json"] {
            place.write("f.yml", text);
            let ran = place.run(&[&["set", "f.yml", "--format", format], words.as_slice()].concat());
            ran.says(0, &[]);
            assert_eq!(place.read("f.yml"), expected, "{words:?} {format}");
        }
    }
}

#[test]
fn the_last_item_is_shown_and_a_whole_document_goes() {
    let place = Workplace::new(&[(
        "k8s.yml",
        "kind: Pod\nmetadata: {name: web}\n---\nkind: Service\nmetadata: {name: web}\nports: [80, 443]\n",
    )]);
    let delete = ["delete", "k8s.yml", "--document", "Service/web", "--whole"];
    let last = place.run(&["get", "k8s.yml", "ports[-1]"]);
    last.expect(2, "", &["confq get --path k8s.yml 'ports[*]' lists them"]);
    let note = "note: k8s.yml: document 2, Service/web, is deleted\n";
    let trial = place.run(&[&delete[..], &["-n"]].concat());
    trial.says(0, &[note, "dry run, nothing was written (4 lines removed"]);
    place.run(&delete).says(0, &[note, "changed k8s.yml (4 lines removed"]);
    assert_eq!(place.read("k8s.yml"), "kind: Pod\nmetadata: {name: web}\n");
    let only = place.run(&["delete", "k8s.yml", "--document", "1", "--whole"]);
    only.expect(2, "", &["this is the only document", "delete the file instead"]);
    place
        .run(&["delete", ".", "--document", "1", "--whole"])
        .expect(2, "", &["--document is for one file"]);
}

/// A variable of a script can be empty by mistake.
#[test]
fn no_document_goes_without_the_flag_for_it() {
    const TEXT: &str = "a: 1\n---\nb: 2\n";
    let place = Workplace::new(&[("f.yml", TEXT)]);
    let missing = ["PATH is missing", "tip: --whole removes the whole document"];
    for (more, messages) in [
        (&["--document", "2"][..], &missing[..]),
        (&["--document", "2", "-n"], &missing),
        (&[], &["PATH is missing"]),
        (&["--whole"], &["--whole needs --document"]),
        (&["b", "--document", "2", "--whole"], &["so it takes no path"]),
        (&["", "--document", "2"], &["this is the whole document"]),
    ] {
        let ran = place.run(&[&["delete", "f.yml"], more].concat());
        ran.expect(2, "", messages);
        assert_eq!(place.read("f.yml"), TEXT, "{more:?}");
    }
    let json = place.run(&["delete", "f.yml", "--document", "2", "--format", "json"]);
    assert_eq!(json.code, 2);
    assert!(json.output.contains("\"command\": null"), "{}", json.output);
}

#[test]
fn only_one_document_is_deleted_at_a_time() {
    const TEXT: &str = "a: 1\n---\na: 1\n---\na: 1\nc: 1\n";
    let place = Workplace::new(&[("f.yml", TEXT)]);
    let both = ["--document", "1", "--document", "3"];
    let ran = place.run(&[&["delete", "f.yml", "--whole"], &both[..]].concat());
    ran.expect(
        2,
        "",
        &["--document is there more than once, delete one document at a time"],
    );
    assert_eq!(place.read("f.yml"), TEXT);
    // with a path the last one counts
    let ran = place.run(&[&["delete", "f.yml", "a"], &both[..]].concat());
    ran.says(0, &["changed f.yml (1 line removed"]);
    assert_eq!(place.read("f.yml"), "a: 1\n---\na: 1\n---\nc: 1\n");
    // without a kind and a name
    let ran = place.run(&["delete", "f.yml", "--document", "1", "--whole"]);
    ran.says(0, &["note: f.yml: document 1 is deleted\n"]);
}

#[test]
fn a_note_says_how_the_printed_text_differs_from_the_file() {
    let text = "# the log\nx: &log {size: 1}\nweb:\n  log: *log\ndb:\n  <<: *log\n  tty: true\n  # the end\n";
    let place = Workplace::new(&[("a.yml", text), ("plain.yml", "a:\n  # one\n  b: 1\n")]);
    let alias = |line: u32| {
        format!("note: a.yml: line {line}: the alias *log is written out in full here, but not in the file\n")
    };
    let whole = "x: {size: 1}\nweb:\n  log: {size: 1}\ndb:\n  <<: {size: 1}\n  tty: true\n";
    let around = "note: a.yml: the comments at the top and at the end are left out here\n";
    place.run(&["get", "a.yml", ""]).expect(0, whole, &[around, &alias(4)]);
    place
        .run(&["get", "a.yml", "web"])
        .expect(0, "log: {size: 1}\n", &[&alias(4)]);
    place
        .run(&["get", "a.yml", "web", "--where", "x.size=1"])
        .expect(0, "log: {size: 1}\n", &[&alias(4)]);
    // nothing is different here
    for (file, path, expected) in [
        ("a.yml", "web.log.size", "1\n"),
        ("a.yml", "web.log", "{size: 1}\n"),
        ("plain.yml", "", "a:\n  # one\n  b: 1\n"),
    ] {
        let ran = place.run(&["get", file, path]);
        assert_eq!((ran.output.as_str(), ran.messages.as_str()), (expected, ""), "{path}");
    }
    let json = place.run(&["get", "a.yml", "", "--format", "json"]);
    assert_eq!((json.code, json.messages.as_str()), (0, ""));
}

#[test]
fn a_new_text_over_several_lines_keeps_them() {
    const RUN: &str = "#!/bin/bash\n# build it\nnpm ci\nnpm test";
    let place = Workplace::new(&[("w.yml", "steps:\n  - name: x\n"), ("p.json", "{\"a\": {}}\n")]);
    let note = "the new value is written as a text with all its lines, use --yaml if it is something else";
    let set = ["set", "w.yml", "steps[0].run", RUN];
    place.run(&set).expect(0, "", &["steps[0].run is a new key", note]);
    let expected =
        "steps:\n  - name: x\n    run: |-\n      #!/bin/bash\n      # build it\n      npm ci\n      npm test\n";
    assert_eq!(place.read("w.yml"), expected);
    place.run(&set).expect(0, "", &["w.yml stays as it is"]);
    place
        .run(&["get", "w.yml", "steps[0].run"])
        .expect(0, &format!("{RUN}\n"), &[]);
    place.run(&["set", "p.json", "a", "one\ntwo"]).expect(0, "", &[note]);
    assert_eq!(place.read("p.json"), "{\"a\": \"one\\ntwo\"}\n");
    let joined = "YAML joins the lines of the new value, because there is no | in front of them";
    place
        .run_with("a: 1\n", &["set", "-", "a", "one\ntwo", "--yaml"])
        .expect(0, "a: one\n  two\n", &[joined]);
    // a script that is a map only by accident
    place
        .run_with("a: 1\n", &["set", "-", "a", "#!/bin/bash\necho: x"])
        .expect(
            0,
            "a:\n  #!/bin/bash\n  echo: x\n",
            &["read as a map, and its lines with # as comments, use --text to keep it a text"],
        );
    place
        .run_with("a: 1\n", &["set", "-", "a", "npm ci\ncurl -H \"Accept: x\" y"])
        .expect(2, "", &["tip: --text writes it as a text with all its lines"]);
    // a whole map is still not replaced by mistake
    for value in ["npm ci\nnpm test", "# x\n# y"] {
        let tip = format!("tip: confq set - a '{value}' --text replaces it");
        place
            .run_with("a: {b: 1}\n", &["set", "-", "a", value])
            .expect(2, "", &["a is a map with 1 key", &tip]);
    }
}

#[test]
fn a_text_from_a_windows_file_gets_normal_line_breaks_in_every_format() {
    let note = "the line breaks of Windows in the new value are written as normal ones, use --text to keep them\n";
    let files = [
        ("a.yml", "a: 1\n", "one\r\ntwo", "a: |-\n  one\n  two\n"),
        ("a.json", "{\"a\": 1}\n", "one\r\ntwo", "{\"a\": \"one\\ntwo\"}\n"),
        ("a.toml", "a = 1\n", "one\r\ntwo", "a = \"\"\"\none\ntwo\"\"\"\n"),
        ("a.tfvars", "a = 1\n", "one\r\ntwo", "a = \"one\\ntwo\"\n"),
        // it is no map there
        ("a.env", "a=1\n", "one: 1\r\ntwo: 2", "a='one: 1\ntwo: 2'\n"),
    ];
    let place = Workplace::new(&files.map(|(name, text, ..)| (name, text)));
    for (name, _, value, expected) in files {
        place.run(&["set", name, "a", value]).says(0, &[note]);
        assert_eq!(place.read(name), expected);
    }
}
