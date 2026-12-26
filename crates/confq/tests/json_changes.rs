//! `--format json` for the commands that change files.

#[cfg(test)]
mod workplace;

use workplace::Workplace;
use workplace::json::{Json, read_json};

const COMPOSE: &str =
    "# the shop\nservices:\n  web:\n    image: nginx:1.27 # page\n    ports: [80, 81]\n  db:\n    image: postgres:17\n";
const SHOP: &str =
    "kind: Deployment\nmetadata: {name: web}\nspec: {replicas: 1}\n---\nkind: Service\nmetadata: {name: web}\n";

fn place() -> Workplace {
    Workplace::new(&[
        ("compose.yml", COMPOSE),
        ("shared.yml", "a: &x one\nb: *x\n"),
        ("k8s/shop.yml", SHOP),
        ("k8s/helm.yml", "{{- if .x }}\nspec: {replicas: 1}\n{{- end }}\n"),
        (
            "patch.yml",
            "- {op: move, from: /services/db, path: /services/pg}\n- {op: replace, path: /services/web/image, value: x}\n",
        ),
    ])
}

/// Each entry as `FILE [DOCUMENT] PATH CHANGE OLD-LINE>NEW-LINE`, and the values behind it if there are some.
fn changes(report: &Json) -> Vec<String> {
    let entry = |entry: &Json| {
        let Json::Map(fields) = entry else {
            return format!("{entry:?} is no map");
        };
        let field = |name: &str| match fields.iter().find(|(key, _)| key == name) {
            Some((_, Json::Text(text) | Json::Number(text))) => text.clone(),
            _ => "-".into(),
        };
        let shown = format!(
            "{} [{}] {} {} {}>{}",
            field("file"),
            field("document"),
            field("path"),
            field("change"),
            field("old_line"),
            field("new_line")
        );
        match (field("old"), field("new")) {
            (old, new) if old == "-" && new == "-" => shown,
            (old, new) => format!("{shown} {old} {new}"),
        }
    };
    report.get("changes").list().iter().map(entry).collect()
}

#[test]
fn a_change_names_its_object_only_in_json() {
    let place = Workplace::new(&[
        ("k/all.yml", &SHOP.replace("metadata", "n: 1\nmetadata")),
        ("k/one.yml", "kind: Job\nmetadata: {name: load}\nn: 1\n"),
        ("k/open.yml", "kind: Job\nmetadata: {name: \"{{ name }}\"}\nn: 1\n"),
        ("k/plain.yml", "n: 1\n"),
        ("patch.yml", "- {op: replace, path: /n, value: 2}\n"),
    ]);
    for (arguments, expected) in [
        (
            vec!["set", "k", "n", "2", "--all-documents"],
            vec!["Deployment/web", "Service/web", "Job/load", "-", "-"],
        ),
        (vec!["set", "k/one.yml", "n", "2"], vec!["Job/load"]),
        (
            vec!["delete", "k/all.yml", "--document", "Service/web", "--whole"],
            vec!["Service/web"],
        ),
        (vec!["patch", "k/one.yml", "patch.yml"], vec!["Job/load"]),
    ] {
        let ran = place.run(&[&arguments[..], &["-n", "--format", "json"]].concat());
        let report = read_json(&ran.output);
        let object = |change: &Json| match change {
            Json::Map(fields) => fields.iter().find_map(|(name, value)| match value {
                Json::Text(text) if name == "object" => Some(text.clone()),
                _ => None,
            }),
            _ => None,
        };
        let changes = report.get("changes").list().iter();
        let objects: Vec<_> = changes.map(|change| object(change).unwrap_or("-".into())).collect();
        assert_eq!(objects, expected, "{arguments:?} {}{}", ran.output, ran.messages);
    }
    place.run(&["set", "k/o*.yml", "n", "2", "-n"]).expect(
        0,
        "k/one.yml:3   n  1 -> 2\nk/open.yml:3  n  1 -> 2\n",
        &[],
    );
}

#[test]
fn the_list_has_every_change_and_values_only_in_a_dry_run() {
    for (arguments, expected, values) in [
        (
            vec![
                "set",
                "compose.yml",
                "/services/web/image",
                "nginx:1.29",
                "services.web.ports[+]",
                "82",
                "services[*].restart",
                "always",
            ],
            vec![
                "compose.yml [-] services.web.image changed 4>4",
                "compose.yml [-] services.web.ports[2] added ->5",
                "compose.yml [-] services.web.restart added ->6",
                "compose.yml [-] services.db.restart added ->9",
            ],
            vec![" nginx:1.27 nginx:1.29", " - 82", " - always", " - always"],
        ),
        (
            vec!["set", "shared.yml", "a", "two", "b", "three"],
            vec!["shared.yml [-] a changed 1>1", "shared.yml [-] b changed 2>2"],
            vec![" one two", " one three"],
        ),
        (
            vec!["delete", "compose.yml", "services.web.ports[0]", "services.db"],
            vec![
                "compose.yml [-] services.web.ports[0] removed 5>-",
                "compose.yml [-] services.db removed 6>-",
            ],
            vec![" 80 -", " image: postgres:17 -"],
        ),
        (
            vec!["set", "k8s", "spec.replicas", "3", "--where", "kind=Deployment"],
            vec!["k8s/shop.yml [Deployment/web] spec.replicas changed 3>3"],
            vec![" 1 3"],
        ),
        (
            vec!["patch", "compose.yml", "patch.yml"],
            vec![
                "compose.yml [-] services.db removed ->-",
                "compose.yml [-] services.pg added ->-",
                "compose.yml [-] services.web.image changed ->-",
            ],
            vec!["", "", ""],
        ),
        (
            vec!["rename", "compose.yml", "services[*].image", "picture"],
            vec![
                "compose.yml [-] services.web.image removed 4>-",
                "compose.yml [-] services.web.picture added ->4",
                "compose.yml [-] services.db.image removed 7>-",
                "compose.yml [-] services.db.picture added ->7",
            ],
            vec![" nginx:1.27 -", " - nginx:1.27", " postgres:17 -", " - postgres:17"],
        ),
        (
            vec!["move", "compose.yml", "services.web.ports", "ports"],
            vec![
                "compose.yml [-] services.web.ports removed 5>-",
                "compose.yml [-] ports added ->7",
            ],
            vec![" [80, 81] -", " - [80, 81]"],
        ),
        (
            vec!["sort", "compose.yml", "services"],
            vec!["compose.yml [-] services changed 2>2"],
            vec![concat!(
                " web:\n  image: nginx:1.27 # page\n  ports: [80, 81]\ndb:\n  image: postgres:17",
                " db:\n  image: postgres:17\nweb:\n  image: nginx:1.27 # page\n  ports: [80, 81]"
            )],
        ),
    ] {
        let (place, without_json) = (place(), place());
        let json = [&arguments[..], &["--format", "json"]].concat();
        let trial = place.run(&[&json[..], &["--dry-run"]].concat());
        trial.says(0, &[]);
        let expected_values = expected.iter().zip(values);
        let expected_values: Vec<_> = expected_values.map(|(one, end)| format!("{one}{end}")).collect();
        assert_eq!(changes(&read_json(&trial.output)), expected_values, "{arguments:?}");
        assert_eq!(read_json(&trial.output).get("written"), &Json::Boolean(false));
        assert_eq!(place.all(), without_json.all());
        let ran = place.run(&json);
        ran.says(0, &[]);
        assert_eq!(changes(&read_json(&ran.output)), expected, "{arguments:?}");
        assert_eq!(read_json(&ran.output).get("written"), &Json::Boolean(true));
        without_json.run(&arguments).says(0, &[]);
        assert_eq!(place.all(), without_json.all(), "{arguments:?}");
    }
}

#[test]
fn the_values_are_what_get_prints() {
    let text = "a: \"3.9\"\nb: |\n  x\nc:\n  d: 'it''s' # why\n  e: [1, \"2\"]\nf:\ng: &g {h: 1}\ni: *g\n";
    let words = [
        "a", "3.10", "b", "y\nz", "c", "{k: 1}", "f", "[1]", "g", "{h: 2}", "i", "{h: 3}",
    ];
    for text in [text.to_string(), text.replace('\n', "\r\n")] {
        let place = Workplace::new(&[("old.yml", &text), ("new.yml", &text)]);
        let set = [&["set", "new.yml", "--yaml", "--format", "json"], &words[..]].concat();
        let trial = place.run(&[&set[..], &["--dry-run"]].concat());
        place.run(&set).says(0, &[]);
        let mut count = 0;
        for change in read_json(&trial.output).get("changes").list() {
            for (file, name) in [("old.yml", "old"), ("new.yml", "new")] {
                let printed = place.run(&["get", file, change.get("path").text()]).output;
                let text = printed.strip_suffix("\r\n").or(printed.strip_suffix('\n'));
                assert_eq!(Some(change.get(name).text()), text, "{change:?}");
                count += 1;
            }
        }
        assert_eq!(count, 12);
    }
    let place = Workplace::new(&[("a.yml", "a: 1\n")]);
    let refused = place.run(&[
        "set",
        "a.yml",
        "a",
        "{{ x }}",
        "--yaml",
        "--dry-run",
        "--format",
        "json",
    ]);
    assert_eq!(
        changes(&read_json(&refused.output)),
        ["a.yml [-] a changed 1>1 1 {{ x }}"]
    );
}

#[test]
fn an_entry_is_true_for_the_file_in_the_end() {
    let text = "a: {b: 1}\nl: [1]\nu: [{n: x}]\n";
    for (words, expected) in [
        (vec!["a.c", "5", "a", "{d: 1}"], vec!["a changed 1>1 {b: 1} {d: 1}"]),
        (
            vec!["a.b", "5", "a", "{d: 1}"],
            vec!["a.b removed 1>- 1 -", "a changed 1>1 {b: 1} {d: 1}"],
        ),
        (vec!["a.b", "5", "/a/b", "6"], vec!["a.b changed 1>1 1 6"]),
        (vec!["a.b", "5", "a.b", "1"], vec![]),
        (
            vec!["l[+]", "2", "/l/-", "3"],
            vec!["l[1] added ->2 - 2", "l[2] added ->2 - 3"],
        ),
        (vec!["l[+]", "2", "l", "[]"], vec!["l changed 2>2 [1] []"]),
        (
            vec!["u[+].n", "y", "u[+].n", "z", "u[n=y].n", "w"],
            vec!["u[1].n added ->3 - w", "u[2].n added ->3 - z"],
        ),
    ] {
        let place = Workplace::new(&[("a.yml", text)]);
        let flags = ["--create", "--yaml", "--dry-run", "--format", "json"];
        let ran = place.run(&[&["set", "a.yml"], &words[..], &flags].concat());
        ran.says(0, &[]);
        let expected: Vec<_> = expected.iter().map(|entry| format!("a.yml [-] {entry}")).collect();
        assert_eq!(changes(&read_json(&ran.output)), expected, "{words:?}");
    }
}

#[test]
fn an_alias_that_stays_is_a_change_too() {
    let text = "image: &i nginx:1\nweb:\n  image: *i\n";
    let place = Workplace::new(&[("d/f.yml", text)]);
    for set in [
        ["set", "d", "[**].image", "nginx:2"],
        ["set", "d/f.yml", "[**].image", "nginx:2"],
    ] {
        let ran = place.run(&[&set[..], &["--format", "json", "-n"]].concat());
        let expected = [
            "d/f.yml [-] image changed 1>1 nginx:1 nginx:2",
            "d/f.yml [-] web.image changed 3>3 nginx:1 nginx:2",
        ];
        assert_eq!(changes(&read_json(&ran.output)), expected);
    }
    let trial = place.run(&["set", "d", "[**].image", "nginx:2", "-n"]);
    let list = "d/f.yml:1  image      nginx:1 -> nginx:2\nd/f.yml:3  web.image  nginx:1 -> nginx:2\n";
    trial.expect(0, list, &["2 values in 1 file would change. Nothing was written.\n"]);
    let ran = place.run(&["set", "d", "[**].image", "nginx:2"]);
    ran.says(0, &["2 values in 1 file changed\n"]);
    assert_eq!(place.read("d/f.yml"), text.replace("nginx:1", "nginx:2"));
}

#[test]
fn a_patch_has_the_real_position_of_every_value() {
    for (operations, expected) in [
        ("{op: add, path: /l/0, value: 3}", vec!["l[0] added"]),
        (
            "{op: add, path: /l/-, value: 3}, {op: add, path: /l/-, value: 4}",
            vec!["l[2] added", "l[3] added"],
        ),
        (
            "{op: add, path: /l/-, value: 3}, {op: remove, path: /l/0}, {op: remove, path: /l/0}",
            vec!["l[0] changed", "l[1] removed"],
        ),
        (
            "{op: add, path: /l/0, value: 3}, {op: replace, path: /l/2, value: 4}, {op: add, path: /l/0, value: 5}",
            vec!["l[1] added", "l[3] changed", "l[0] added"],
        ),
        (
            "{op: remove, path: /l/0}, {op: replace, path: /l/0, value: 9}",
            vec!["l[0] changed", "l[1] removed"],
        ),
        (
            "{op: remove, path: /m/1}, {op: replace, path: /m/2, value: 9}",
            vec!["m.1 removed", "m.2 changed"],
        ),
        ("{op: add, path: /n, value: 1}, {op: remove, path: /n}", vec![]),
        (
            "{op: remove, path: /a~1b}, {op: add, path: /a~1b, value: 2}",
            vec!["a/b changed"],
        ),
        ("{op: remove, path: /a~1b}, {op: add, path: /a~1b, value: 1}", vec![]),
        ("{op: remove, path: /l/0}, {op: add, path: /l/0, value: 1}", vec![]),
        (
            "{op: replace, path: /l/0, value: 5}, {op: remove, path: /m/1}, {op: replace, path: /l, value: []}, {op: remove, path: /m}",
            vec!["l changed", "m removed"],
        ),
        (
            "{op: add, path: /n, value: {}}, {op: add, path: /n/x, value: 1}, {op: replace, path: /n/x, value: 2}",
            vec!["n added", "n.x added"],
        ),
        (
            "{op: replace, path: '', value: {z: 1}}, {op: remove, path: /z}, {op: add, path: /z, value: 1}",
            vec![" changed", "z added"],
        ),
    ] {
        let place = Workplace::new(&[
            ("a.yml", "a/b: 1\nl: [1, 2]\nm: {1: x, 2: y}\n"),
            ("patch.yml", &format!("[{operations}]\n")),
        ]);
        let ran = place.run(&["patch", "a.yml", "patch.yml", "--format", "json"]);
        ran.says(0, &[]);
        let expected: Vec<_> = expected.iter().map(|entry| format!("a.yml [-] {entry} ->-")).collect();
        let report = read_json(&ran.output);
        assert_eq!(changes(&report), expected, "{operations}");
        for change in report.get("changes").list() {
            let (path, what) = (change.get("path").text(), change.get("change").text());
            if what != "removed" && !path.is_empty() {
                place.run(&["get", "a.yml", path]).says(0, &[]);
            }
        }
    }
}

#[test]
fn nothing_to_change_and_a_failure_are_not_the_same() {
    let place = place();
    for arguments in [
        vec!["set", "compose.yml", "services.web.image", "nginx:1.27"],
        vec!["delete", "compose.yml", "services[*].restart"],
    ] {
        let ran = place.run(&[&arguments[..], &["--format", "json"]].concat());
        let nothing = "{\n  \"written\": false,\n  \"changes\": [],\n  \"skipped\": []\n}\n";
        ran.expect(0, nothing, &[]);
    }
    place.write("same.yml", "[{op: replace, path: /b, value: 1}]\n");
    place.write("b.yml", "b: 1\n");
    let same = place.run(&["patch", "b.yml", "same.yml", "--format", "json"]);
    assert_eq!(read_json(&same.output).get("written"), &Json::Boolean(false));
    let before = place.all();
    for (arguments, message) in [
        (
            vec!["set", "compose.yml", "services.web.iamge", "x"],
            "looks like a typo of image",
        ),
        (vec!["set", "-", "a", "1"], "--format json needs --dry-run"),
        (
            vec!["set", "compose.yml", "services.web.image", "x", "--format", "yaml"],
            "--format is text or json",
        ),
    ] {
        let format: &[&str] = if arguments.contains(&"--format") {
            &[]
        } else {
            &["--format", "json"]
        };
        let ran = place.run(&[&arguments[..], format].concat());
        ran.says(2, &[message]);
        if !arguments.contains(&"yaml") {
            let errors = read_json(&ran.output);
            assert!(errors.get("errors").list()[0].get("message").text().contains(message));
        }
    }
    assert_eq!(place.all(), before);
}

#[cfg(unix)]
#[test]
fn files_that_are_left_out_have_a_reason() {
    let place = place();
    std::os::unix::fs::symlink("shop.yml", place.path("k8s/link.yml")).unwrap();
    std::os::unix::fs::symlink("shop.yml", place.path("k8s/readme")).unwrap();
    let ran = place.run(&["delete", "k8s", "spec.replicas", "--format", "json"]);
    ran.says(0, &["k8s/helm.yml is a template"]);
    let report = read_json(&ran.output);
    let skipped = report.get("skipped").list().iter();
    let skipped: Vec<_> = skipped
        .map(|file| (file.get("file").text(), file.get("reason").text()))
        .collect();
    assert_eq!(skipped, [("k8s/link.yml", "link"), ("k8s/helm.yml", "template")]);
}

#[cfg(unix)]
#[test]
fn the_command_of_an_error_is_the_same_one_corrected() {
    let place = || {
        let place = place();
        for (name, text) in [
            ("p.json", "{\"types\": {\"@types/node\": \"1\"}}\n"),
            ("test.yml", "[{op: test, path: /kind, value: x}]\n"),
            (
                "kinds.yml",
                "kind: A\nx: {{ a }}\nl: 1\n---\nkind: B\nx: {{ b }}\nl: 1\n",
            ),
            ("iamge", "image: 1\n"),
            (
                "new.yml",
                "[{op: add, path: /b, value: 1}, {op: test, path: /b, value: 2}]\n",
            ),
        ] {
            place.write(name, text);
        }
        place
    };
    let command_of = |place: &Workplace, arguments: &[&str]| {
        let ran = place.run(&[&arguments[..1], &["--format", "json"], &arguments[1..]].concat());
        assert_ne!(ran.code, 0, "{arguments:?}");
        let errors = read_json(&ran.output);
        errors.get("errors").list()[0].get("command").clone()
    };
    for arguments in [
        vec!["set", "k8s/shop.yml", "spec.paused", "it's \"on\" $HOME"],
        vec!["set", "k8s", "metadata.team", "a b", "--where", "kind=Service"],
        vec!["set", "compose.yml", "services.*.image", "x"],
        vec!["set", "compose.yml", "services[image=postgres:17].image", "x"],
        vec!["set", "compose.yml", "services.web.iamge", "x"],
        vec!["set", "compose.yml", "services.web.image=x y"],
        vec!["set", "compose.yml", "services.web.image=-x"],
        vec!["set", "iamge", "iamge", "2"],
        vec!["set", "iamge", "iamge", "2", "--where", "iamge"],
        vec!["delete", "p.json", "types[\"@types/node\"]"],
        vec!["delete", "compose.yml", "services.web.iamge"],
        vec!["get", "compose.yml", ".services[].image"],
        vec!["get", "iamge", "iamge"],
    ] {
        let place = place();
        let trial = [&arguments[..], &["--dry-run"]].concat();
        if arguments[0] != "get" {
            let command = command_of(&place, &trial);
            assert!(command.text().contains(" --dry-run"), "{command:?}");
        }
        let command = command_of(&place, &arguments);
        let command = command.text();
        assert!(command.starts_with(&format!("confq {} ", arguments[0])), "{command}");
        let program = env!("CARGO_BIN_EXE_confq");
        let ran = std::process::Command::new("sh")
            .args(["-c", &format!("confq() {{ '{program}' \"$@\"; }}; {command}")])
            .current_dir(place.path(""))
            .output()
            .unwrap();
        assert!(
            ran.status.success(),
            "{command}: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }
    // each of these shows something, opens an editor, or writes in spite of a stop
    for arguments in [
        vec!["set", "compose.yml", "services.web.ports[+1]", "5"],
        vec!["set", "compose.yml", "services.web.ports", "@a"],
        vec!["set", "compose.yml", "services.web.image", ""],
        vec!["set", "compose.yml", "services.web.tty", "*x"],
        vec!["set", "compose.yml", "services.web.image[+]", "a"],
        vec!["set", "compose.yml", "services.web.image", "a:1", "--tag"],
        vec!["set", "compose.yml:4", "a:1", "--tag"],
        vec!["set", "k8s/shop.yml", "kind", "a:1", "--tag", "--document", "2"],
        vec!["set", "k8s/shop.yml", "kind", "a:1", "--tag", "--all-documents"],
        vec!["set", "kinds.yml", "x", "1", "--document", "2"],
        vec!["set", "kinds.yml", "l[+]", "1", "--document", "2"],
        vec!["delete", "compose.yml", "services", "--where", "services.web.image=b"],
        vec!["get", "compose.yml", "services.web.ports[-1]"],
        vec!["patch", "k8s", "patch.yml"],
        vec!["patch", "kinds.yml", "test.yml", "--document", "2"],
        vec!["set", "compose.yml", "services.web", "x"],
        vec!["set", "compose.yml:5", "x"],
        vec!["set", "compose.yml", "services.web.x[*].y", "1", "--create"],
        vec!["get", "k8s", "a[0"],
        vec!["set", "k8s/shop.yml", "metadata.name", "x"],
        vec!["set", "k8s", "spec.x", "1", "--create"],
        vec!["set", "k8s", "spec.x", "a:1", "--tag", "--where", "kind=Service"],
        vec![
            "set",
            "k8s/shop.yml",
            "spec.x",
            "a:1",
            "--tag",
            "--where",
            "kind=Service",
        ],
        vec!["set", "compose.yml", "services.web.x", "a:1", "--tag"],
        vec!["set", "compose.yml", "services[image=postgres:17].image", "x", "a", "1"],
        vec![
            "set",
            "compose.yml",
            "services[*].image",
            "x",
            "a",
            "1",
            "--where",
            "ports",
        ],
        vec!["get", "nothing.yml", "a"],
        vec!["patch", "compose.yml", "new.yml"],
        vec!["get", "--", "compose.yml", "services", "--where"],
        vec!["set", "k8s/*.yml", "l[+1]", "1"],
        vec!["set", "compose.yml", "services.web.ports[+1]", "1", "a", "1"],
        vec!["get", "compose.yml", "services[image=a].image", "--where", "[**].x=1"],
    ] {
        assert_eq!(command_of(&place(), &arguments), Json::Null, "{arguments:?}");
    }
}

/// Such as the name of the command, or a VALUE that is equal to a path.
#[test]
fn the_command_corrects_only_the_word_that_is_wrong() {
    let text =
        "delte: 1\nimage: 2\na: 3\ns:\n  x: {image: 1, deploy: {labels: 1}}\n  y: {image: 1, deploy: {labels: 1}}\n";
    let place = Workplace::new(&[("q.yml", text)]);
    let image = "s[*].imgae";
    for (arguments, expected) in [
        (vec!["delete", "q.yml", "delete"], Some("confq delete q.yml delte")),
        (vec!["set", "q.yml", "imgae", "x"], Some("confq set q.yml image x")),
        (vec!["set", "q.yml", "a", "imgae", "imgae", "x"], None),
        (vec!["set", "q.yml", "imgae", "imgae"], None),
        (
            vec!["set", "q.yml", image, "x", "--where", image],
            Some("confq set q.yml 's[*].image' x --where 's[*].image'"),
        ),
        (vec!["set", "q.yml", image, image, "--where", image], None),
        // the first tip asks the same in spite of the stop
        (
            vec!["set", "q.yml", "[**].image", "x", "--without", "[**].labels"],
            Some("confq set q.yml '[**].image' x --without '[**].deploy.labels'"),
        ),
    ] {
        let ran = place.run(&[&arguments[..], &["--format", "json"]].concat());
        assert_eq!(ran.code, 2, "{arguments:?}");
        let errors = read_json(&ran.output);
        let error = errors.get("errors").list().first().unwrap();
        let expected = expected.map_or(Json::Null, |command| Json::Text(format!("{command} --format json")));
        assert_eq!(error.get("command"), &expected, "{arguments:?}");
        if expected == Json::Null {
            assert!(!ran.messages.contains("did you mean confq"), "{}", ran.messages);
        }
    }
    assert_eq!(place.read("q.yml"), text);
}

#[test]
fn equal_items_that_change_places_are_no_change() {
    let place = Workplace::new(&[("l.yml", "l: [1, 1, 1]\nm: [1, 2, 1]\nb: 1\n")]);
    for (operations, expected) in [
        ("{op: move, from: /l/0, path: /l/2}", vec![]),
        (
            "{op: move, from: /l/0, path: /l/2}, {op: replace, path: /b, value: 2}",
            vec!["b changed"],
        ),
        ("{op: move, from: /m/0, path: /m/2}", vec!["m[0] removed", "m[2] added"]),
        ("{op: remove, path: /l/0}", vec!["l[0] removed"]),
    ] {
        let arguments = ["patch", "l.yml", "-", "--format", "json", "-n"];
        let ran = place.run_with(&format!("[{operations}]"), &arguments);
        let report = read_json(&ran.output);
        let changes = report.get("changes").list().iter();
        let changes: Vec<_> = changes
            .map(|one| format!("{} {}", one.get("path").text(), one.get("change").text()))
            .collect();
        assert_eq!(changes, expected, "{operations}");
    }
}

#[test]
fn a_value_that_somebody_else_changed_has_a_code() {
    let place = place();
    place.write("test.yml", "[{op: test, path: /services/web/image, value: a}]\n");
    let (image, old) = ("services.web.image", "services.web.image=nginx:1.26");
    let all = place.all();
    for (arguments, code) in [
        (
            vec!["set", "compose.yml", image, "x", "--where", old],
            Some("other-value"),
        ),
        (
            vec!["delete", "compose.yml", image, "--where", old],
            Some("other-value"),
        ),
        (
            vec![
                "set",
                "compose.yml",
                "services[*].image",
                "x",
                "--where",
                "services[*].image=a",
            ],
            Some("other-value"),
        ),
        (
            vec![
                "set",
                "k8s",
                "spec.replicas",
                "3",
                "--where",
                "kind=Deployment",
                "--where",
                "spec.replicas=2",
            ],
            Some("other-value"),
        ),
        (vec!["patch", "compose.yml", "test.yml"], Some("other-value")),
        // the key is not there, or only in the other document
        (
            vec!["set", "compose.yml", image, "x", "--where", "services.web.restart=a"],
            None,
        ),
        (
            vec![
                "set",
                "k8s/shop.yml",
                "metadata.x",
                "3",
                "--where",
                "kind=Service",
                "--where",
                "spec.replicas=1",
            ],
            None,
        ),
        (vec!["set", "compose.yml", "services.web.iamge", "x"], None),
    ] {
        let ran = place.run(&[&arguments[..], &["--format", "json"]].concat());
        let errors = read_json(&ran.output);
        let found = errors.get("errors").list()[0].get("code").clone();
        let code = code.map_or(Json::Null, |code| Json::Text(code.into()));
        assert_eq!(found, code, "{arguments:?}");
    }
    assert_eq!(place.all(), all);
    let ran = place.run(&["set", "compose.yml", image, "x", "--where", old]);
    ran.expect(
        2,
        "",
        &["compose.yml: services.web.image has another value than nginx:1.26\n"],
    );
    let right = "services.web.image=nginx:1.27";
    place
        .run(&["set", "compose.yml", image, "x", "--where", right])
        .says(0, &["1 line changed"]);
}

/// The field `command` of the only error.
fn corrected(place: &Workplace, arguments: &[&str]) -> Json {
    let ran = place.run(&[arguments, &["--format", "json"]].concat());
    assert_eq!(ran.code, 2, "{arguments:?}\n{}", ran.messages);
    let errors = read_json(&ran.output);
    let error = errors.get("errors").list().first();
    error.map_or(Json::Null, |error| error.get("command").clone())
}

#[test]
fn the_corrected_command_is_complete() {
    let place = place();
    let item = "[{op: add, path: /services/web/ports/0, value: 79}]";
    for (arguments, expected) in [
        (
            vec![
                "set",
                "compose.yml",
                "services.wbe.image",
                "x",
                "services.wbe.tty",
                "true",
            ],
            "confq set compose.yml services.web.image x services.web.tty true".to_string(),
        ),
        (
            vec![
                "set",
                "compose.yml",
                "services.wbe.image",
                "services.wbe.tty",
                "services.wbe.tty",
                "x",
            ],
            "confq set compose.yml services.web.image services.wbe.tty services.wbe.tty x".into(),
        ),
        (
            vec!["delete", "compose.yml", "servcies.web.image", "servcies.db"],
            "confq delete compose.yml services.web.image services.db".into(),
        ),
        (
            vec!["set", "compose.yml", "services.wbe.ports[+]", "82"],
            "confq set compose.yml 'services.web.ports[+]' 82".into(),
        ),
        (
            vec!["set", "compose.yml", "services[*].prots[+]", "82"],
            "confq set compose.yml 'services[*].ports[+]' 82".into(),
        ),
        (
            vec!["set", "k8s", "spec.replicas", "4", "--document", "Deployment/web"],
            "confq set k8s spec.replicas 4 --where kind=Deployment --where metadata.name=web".into(),
        ),
        (
            vec!["get", "k8s", "[**].name", "--document=Service/web"],
            "confq get k8s '[**].name' --where kind=Service --where metadata.name=web".into(),
        ),
        (
            vec!["patch", "compose.yml", item],
            format!("echo '{item}' | confq patch compose.yml -"),
        ),
    ] {
        let command = Json::Text(format!("{expected} --format json"));
        assert_eq!(corrected(&place, &arguments), command, "{arguments:?}");
    }
    assert_eq!(
        corrected(&place, &["set", "k8s", "kind", "x", "--document", "2"]),
        Json::Null
    );
    let ran = place.run(&["delete", "k8s", "--document", "Service/web", "--whole"]);
    let tip = "tip: confq paths k8s --where kind=Service --where metadata.name=web names the file";
    ran.expect(2, "", &["--document is for one file", tip]);
}

#[test]
fn delete_has_the_same_tips_with_json() {
    let place = place();
    for path in ["services.web.iamge", "services.*.image"] {
        let arguments = ["delete", "compose.yml", path];
        let plain = place.run(&arguments).messages;
        let with_json = place.run(&[&arguments[..], &["--format=json"]].concat()).messages;
        assert!(plain.contains("confq delete compose.yml "), "{plain}");
        assert_eq!(with_json.replace(" --format=json", ""), plain);
    }
}

#[test]
fn the_last_format_decides_how_an_error_is_printed() {
    let place = place();
    let run = |formats: &[&str]| place.run(&[&["get", "compose.yml", "nothing"], formats].concat());
    run(&["--format", "json", "--format=text"]).expect(2, "", &["there is nothing at nothing"]);
    let json = run(&["--format=text", "--format", "json"]);
    assert_eq!(read_json(&json.output).get("errors").list().len(), 1);
}

#[test]
fn each_command_that_changes_files_has_errors_in_json() {
    for (command, rest) in [
        ("set", &["a.b.c", "1"][..]),
        ("delete", &["nothing"]),
        ("patch", &["nothing.yml"]),
        ("move", &["nothing", "new"]),
        ("rename", &["nothing", "new"]),
        ("sort", &["nothing"]),
    ] {
        let ran = place().run(&[&[command, "shared.yml"], rest, &["--format", "json"]].concat());
        let errors = read_json(&ran.output);
        let message = errors.get("errors").list()[0].get("message").text().to_string();
        ran.says(2, &[&message]);
    }
}

#[cfg(unix)]
#[test]
fn an_argument_that_is_no_text_is_an_error_in_json_too() {
    use std::os::unix::ffi::OsStrExt;
    let place = place();
    let mut command = place.command(&["get", "compose.yml", "--format", "json"]);
    let ran = command.arg(std::ffi::OsStr::from_bytes(b"a\xff")).output().unwrap();
    assert_eq!(ran.status.code(), Some(2));
    let errors = read_json(&String::from_utf8(ran.stdout).unwrap());
    let message = errors.get("errors").list()[0].get("message").text().to_string();
    assert_eq!(message, "an argument is not UTF-8 text");
}

#[test]
fn every_command_has_errors_in_json_but_not_after_a_list() {
    let place = place();
    place.write("k8s/bad.yml", "a: [1\n");
    place.write("wrong_nothing.yml", "a: 1 # confq: ignore nonsense\n");
    place.write("broken_nothing.yml", "kind: [\n");
    place.write("page_nothing.md", "---\na: 1\n---\n");
    place.write("other.yml", "a: 1\n");
    let other = place.run(&["validate", "other.yml", "--format", "json"]);
    other.says(2, &["no file has a schema"]);
    assert!(other.output.starts_with("{\n  \"errors\": ["), "{}", other.output);
    for words in [
        &["lint", "nothing.yml"][..],
        &["lint", "wrong_nothing.yml"],
        &["validate", "nothing.yml"],
        &["validate", "broken_nothing.yml"],
        &["validate", "page_nothing.md"],
        &["log", "nothing.yml"],
        &["diff", "nothing.yml", "nothing.yml"],
        &["check", "nothing.yml", "k8s"],
    ] {
        let ran = place.run(&[words, &["--format", "json"]].concat());
        assert_eq!(ran.code, 2, "{words:?} {}", ran.messages);
        let errors = read_json(&ran.output);
        let message = errors.get("errors").list()[0].get("message").text().to_string();
        assert!(message.contains("nothing."), "{words:?} {message}");
    }
    let get = place.run(&["get", "k8s", "kind", "--format", "json"]);
    get.says(2, &["bad.yml:1: "]);
    assert_eq!(read_json(&get.output).list().len(), 2);
}

#[test]
fn the_notes_are_the_same_as_without_json_if_nothing_changes() {
    let place = Workplace::new(&[
        ("f.yml", "a: &x 1\nb: \"q\"\nc:\n  e: 1\n\n  # part\n\n  d: 1\nf: *x\n"),
        ("j.json", "{\"a\": 1}\n"),
    ]);
    let before = place.all();
    for (words, note) in [
        (&["sort", "f.yml", "c"][..], "c has 2 parts"),
        (&["set", "f.yml", "b", "\"q\""], "the quotes of \"q\" are read as YAML"),
        (&["set", "f.yml", "a", "&x 1"], "the alias *x gets the new value too"),
        (&["set", "j.json", "a", "0x1"], "0x1 is written as the number 1"),
    ] {
        let plain = place.run(words);
        plain.says(0, &[note, "stays as it is, nothing is different"]);
        let json = place.run(&[words, &["--format", "json"]].concat());
        assert_eq!(json.messages, plain.messages, "{words:?}");
    }
    // the other way through the code without JSON
    let star = place.run(&["sort", "f.yml", "[*]"]);
    star.says(0, &["c has 2 parts"]);
    assert_eq!(place.all(), before);
}
