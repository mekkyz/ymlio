//! The note for a new key that the program behind a file does not know.

#[cfg(test)]
mod workplace;

use workplace::Workplace;
use workplace::json::{Json, read_json};

const SHOP: &str = "apiVersion: apps/v1
kind: Deployment
metadata:
  name: shop
spec:
  selector:
    matchLabels: {app: shop}
  template:
    metadata:
      labels: {app: shop}
    spec:
      containers:
        - name: web
          image: nginx:1.27
";
const SCHEMA: &str = r#"{"properties": {"image": {}, "ports": {}}, "additionalProperties": false}"#;

/// The notes about unknown keys, which come after everything else.
fn notes(messages: &str) -> Vec<&str> {
    let is_ours = |line: &&str| line.contains(" does not know ") || line.contains(" does not allow ");
    let first = messages.lines().position(|line| is_ours(&line));
    let last = messages.lines().skip(first.unwrap_or(usize::MAX));
    last.map(|line| line.strip_prefix("note: ").unwrap_or(line)).collect()
}

#[test]
fn a_typing_mistake_in_a_new_key_gets_a_note_after_everything_else() {
    let place = Workplace::new(&[("k8s.yml", SHOP)]);
    let typo = ["set", "k8s.yml", "spec.replcias", "3"];
    let note = "note: k8s.yml: line 15: Deployment does not know spec.replcias, did you mean replicas\n";
    let first = "note: k8s.yml: spec.replcias is a new key\n";
    let trial = place.run(&[&typo[..], &["--dry-run"]].concat());
    assert_eq!(trial.code, 0);
    assert_eq!(
        trial.messages,
        format!("{first}dry run, nothing was written (1 line added, 14 stay exactly as they are)\n{note}")
    );
    let done = place.run(&typo);
    assert_eq!((done.code, done.output.as_str()), (0, ""));
    assert_eq!(
        done.messages,
        format!("{first}changed k8s.yml (1 line added, 14 stay exactly as they are)\n{note}")
    );
    assert_eq!(place.read("k8s.yml"), format!("{SHOP}  replcias: 3\n"));
    // the key is an old one now
    let again = place.run(&["set", "k8s.yml", "spec.replcias", "4", "spec.replicas", "2", "--create"]);
    assert_eq!((again.code, notes(&again.messages)), (0, vec![]));
    let piped = place.run_with(SHOP, &["set", "-", "spec.replcias", "3"]);
    assert_eq!(piped.output, format!("{SHOP}  replcias: 3\n"));
    assert_eq!(
        notes(&piped.messages),
        ["standard input: line 15: Deployment does not know spec.replcias, did you mean replicas"]
    );
}

#[test]
fn each_file_with_a_schema_has_its_program_in_the_note() {
    let place = Workplace::new(&[
        ("compose.yml", "services:\n  web:\n    image: nginx\n"),
        (
            ".github/workflows/a.yml",
            "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps: [{run: ls}]\n",
        ),
        (
            "action.yml",
            "name: a\ndescription: b\nruns: {using: composite, steps: []}\n",
        ),
        (".github/dependabot.yml", "version: 2\nupdates: []\n"),
        (".gitlab-ci.yml", "test:\n  script: ls\n"),
        ("Chart.yaml", "apiVersion: v2\nname: a\nversion: 1.0.0\n"),
        ("kustomization.yaml", "resources: []\n"),
        (
            "list.yml",
            "apiVersion: v1\nkind: List\nitems:\n  - {apiVersion: v1, kind: Pod, spec: {containers: []}}\n",
        ),
        ("schema.json", SCHEMA),
        ("own.yml", "# yaml-language-server: $schema=schema.json\nimage: x\n"),
        ("values.schema.json", SCHEMA),
        ("values.yaml", "image: x\n"),
        (
            "k8s.json",
            "{\"apiVersion\": \"v1\", \"kind\": \"Service\", \"spec\": {}}\n",
        ),
    ]);
    for (file, path, note) in [
        (
            "compose.yml",
            "services.web.restrat",
            "line 4: Compose does not know services.web.restrat, did you mean restart",
        ),
        (
            ".github/workflows/a.yml",
            "jobs.test.timeout-minuts",
            "line 6: GitHub does not know jobs.test.timeout-minuts, did you mean timeout-minutes",
        ),
        (
            "action.yml",
            "inpts",
            "line 4: GitHub does not know inpts, did you mean inputs",
        ),
        (
            ".github/dependabot.yml",
            "registreis",
            "line 3: Dependabot does not know registreis, did you mean registries",
        ),
        (
            ".gitlab-ci.yml",
            "test.artifcats",
            "line 3: GitLab does not know test.artifcats, did you mean artifacts",
        ),
        (
            "Chart.yaml",
            "descripton",
            "line 4: Helm does not know descripton, did you mean description",
        ),
        (
            "kustomization.yaml",
            "namespce",
            "line 2: Kustomize does not know namespce, did you mean namespace",
        ),
        (
            "list.yml",
            "items[0].spec.hostNetwrok",
            "line 4: Pod does not know items[0].spec.hostNetwrok, did you mean hostNetwork",
        ),
        (
            "own.yml",
            "port",
            "line 3: schema.json does not know port, did you mean ports",
        ),
        (
            "values.yaml",
            "port",
            "line 2: values.schema.json does not know port, did you mean ports",
        ),
        (
            "k8s.json",
            "spec.prots",
            "line 1: Service does not know spec.prots, did you mean ports",
        ),
        // there is no similar key, or it belongs to a map around
        (
            "compose.yml",
            "services.web.zebra",
            "line 4: Compose does not know services.web.zebra",
        ),
        (
            "compose.yml",
            "services.web.volumess",
            "line 4: Compose does not know services.web.volumess, did you mean volumes",
        ),
    ] {
        let ran = place.run(&["set", file, path, "x", "--create", "--dry-run"]);
        assert_eq!(ran.code, 0, "{}", ran.messages);
        assert_eq!(notes(&ran.messages), [format!("{file}: {note}")]);
    }
}

#[test]
fn every_new_key_counts_also_in_a_map_and_above_the_value() {
    let place = Workplace::new(&[
        ("k8s.yml", SHOP),
        (
            "names.json",
            r#"{"properties": {"ports": {"propertyNames": {"pattern": "^[a-z]+$"}}}}"#,
        ),
        (
            "own.yml",
            "# yaml-language-server: $schema=names.json\nports: {web: 80}\n",
        ),
    ]);
    let set = |file: &str, words: &[&str]| {
        let ran = place.run(&[&["set", file], words, &["--create", "--dry-run"]].concat());
        assert_eq!(ran.code, 0, "{}", ran.messages);
        notes(&ran.messages).into_iter().map(String::from).collect::<Vec<_>>()
    };
    let probe = "{httpGet: {prot: 80, path: hunter2}, periodSecond: 3}";
    let web = "Deployment does not know spec.template.spec.containers[0]";
    assert_eq!(
        set(
            "k8s.yml",
            &["spec.template.spec.containers[0].livenessProbe", probe, "--yaml"]
        ),
        [
            format!("k8s.yml: line 15: {web}.livenessProbe.httpGet.prot, did you mean port"),
            format!("k8s.yml: line 15: {web}.livenessProbe.periodSecond, did you mean periodSeconds"),
        ]
    );
    assert_eq!(
        set("k8s.yml", &["spce.replicas", "3"]),
        ["k8s.yml: line 15: Deployment does not know spce"]
    );
    assert_eq!(
        set(
            "k8s.yml",
            &["spec.template.spec.containers[+]", "{name: b, imgae: x}", "--yaml"]
        ),
        ["k8s.yml: line 15: Deployment does not know spec.template.spec.containers[1].imgae, did you mean image",]
    );
    assert_eq!(
        set("k8s.yml", &["spec.template.replicas", "3"]),
        ["k8s.yml: line 15: Deployment does not know spec.template.replicas, did you mean spec.replicas"]
    );
    assert_eq!(
        set("own.yml", &["ports.web-1", "80"]),
        ["own.yml: line 2: names.json does not allow the name ports.web-1"]
    );
}

#[test]
fn rename_and_move_count_only_the_entry_itself() {
    let text = SHOP.replace("image:", "imgae:");
    let place = Workplace::new(&[("k8s.yml", &text)]);
    let run = |words: &[&str]| {
        let ran = place.run(&[words, &["--dry-run"]].concat());
        assert_eq!(ran.code, 0, "{}", ran.messages);
        notes(&ran.messages).into_iter().map(String::from).collect::<Vec<_>>()
    };
    assert_eq!(
        run(&["rename", "k8s.yml", "spec.template", "templte"]),
        ["k8s.yml: line 8: Deployment does not know spec.templte, did you mean template"]
    );
    assert_eq!(
        run(&["move", "k8s.yml", "spec.selector", "metadata.selector"]),
        ["k8s.yml: line 5: Deployment does not know metadata.selector"]
    );
    // what is in the entry was there before
    let broken = text.replace("  template:", "  templte:");
    place.write("k8s.yml", &broken);
    assert_eq!(run(&["rename", "k8s.yml", "spec.templte", "template"]), [""; 0]);
    assert!(place.run(&["rename", "k8s.yml", "spec.templte", "template"]).code == 0);
    assert!(place.run(&["validate", "k8s.yml"]).output.contains("imgae is no key"));
    assert_eq!(
        run(&[
            "move",
            "k8s.yml",
            "spec.template.spec.containers",
            "spec.template.spec.initContainers"
        ]),
        [""; 0]
    );
}

#[test]
fn a_patch_counts_like_the_other_commands() {
    let text = format!("{SHOP}        - name: old\n          imgae: x\n");
    let around = "/spec/template/spec/containers";
    let place = Workplace::new(&[("k8s.yml", &text)]);
    for (patch, expected) in [
        (
            format!(r#"[{{"op": "add", "path": "{around}/0", "value": {{"name": "a", "imgae": "x"}}}}]"#),
            vec!["line 14: Deployment does not know spec.template.spec.containers[0].imgae, did you mean image"],
        ),
        // the old one has another position then
        (
            format!(r#"[{{"op": "add", "path": "{around}/0", "value": {{"name": "a", "image": "x"}}}}]"#),
            vec![],
        ),
        (format!(r#"[{{"op": "remove", "path": "{around}/0"}}]"#), vec![]),
        (
            format!(r#"[{{"op": "move", "from": "{around}/1", "path": "{around}/0"}}]"#),
            vec![],
        ),
        (
            format!(
                r#"[{{"op": "add", "path": "{around}/2", "value": {{"name": "a", "comand": []}}}}, {{"op": "remove", "path": "{around}/0"}}]"#
            ),
            vec!["line 16: Deployment does not know spec.template.spec.containers[1].comand, did you mean command"],
        ),
        (
            r#"[{"op": "add", "path": "/spec/replcias", "value": 1}, {"op": "remove", "path": "/spec/replcias"}]"#
                .into(),
            vec![],
        ),
        (
            r#"[{"op": "copy", "from": "/metadata/name", "path": "/spec/nodeName"}]"#.into(),
            vec!["line 17: Deployment does not know spec.nodeName"],
        ),
    ] {
        place.write("patch.json", &patch);
        let ran = place.run(&["patch", "k8s.yml", "patch.json", "--dry-run"]);
        assert_eq!(ran.code, 0, "{}", ran.messages);
        let expected: Vec<String> = expected.iter().map(|note| format!("k8s.yml: {note}")).collect();
        assert_eq!(notes(&ran.messages), expected, "{patch}");
    }
}

#[test]
fn nothing_is_said_where_validate_is_silent() {
    let ignored = SHOP.replace("spec:\n  sel", "# confq: ignore unknown-key\nspec:\n  sel");
    let place = Workplace::new(&[
        ("plain.yml", "spec: {a: 1}\n"),
        ("app.toml", "[spec]\nkind = \"a\"\n"),
        ("k8s.yml", SHOP),
        ("other.yml", "apiVersion: example.com/v1\nkind: Shop\nspec: {a: 1}\n"),
        ("page.md", &format!("---\n{SHOP}---\n# Shop\n")),
        (
            "far.yml",
            &format!(
                "# yaml-language-server: $schema=https://example.com/a.json\n{}",
                "a: 1\n"
            ),
        ),
        ("base/kustomization.yaml", "patches: [{path: part.yml}]\n"),
        ("base/part.yml", SHOP),
        ("ignored.yml", &ignored),
    ]);
    for (file, path) in [
        ("plain.yml", "spec.replcias"),
        ("app.toml", "spec.replcias"),
        ("k8s.yml", "metadata.labels.replcias"),
        ("k8s.yml", "spec.replicas"),
        ("other.yml", "spec.replcias"),
        ("page.md", "spec.replcias"),
        ("far.yml", "replcias"),
        ("base/part.yml", "spec.zebra"),
    ] {
        let ran = place.run(&["set", file, path, "1", "--create"]);
        assert_eq!(ran.code, 0, "{}", ran.messages);
        assert_eq!(notes(&ran.messages), [""; 0], "{file} {path}");
        let validated = place.run(&["validate", file]).output;
        assert!(!validated.contains("unknown-key"), "{validated}");
    }
    // a comment in the file can allow it
    place.write(
        "line.yml",
        &SHOP.replace(
            "  name: shop\n",
            "  name: shop\n  # confq: ignore unknown-key\n  nmae: a\n",
        ),
    );
    let ran = place.run(&["rename", "line.yml", "metadata.nmae", "naem"]);
    assert_eq!(notes(&ran.messages), [""; 0]);
    assert!(!place.run(&["validate", "line.yml"]).output.contains("unknown-key"));
}

#[test]
fn json_has_the_note_with_a_fixed_code() {
    let place = Workplace::new(&[("k8s.yml", &format!("{SHOP}---\n{}", SHOP.replace("shop", "mail")))]);
    let shop = ["--document", "Deployment/shop", "--format", "json"];
    let ran = place.run(&[&["set", "k8s.yml", "spec.replcias", "3"], &shop[..]].concat());
    let report = read_json(&ran.output);
    let [note] = report.get("notes").list() else {
        panic!("{}", ran.output);
    };
    for (field, expected) in [
        ("code", "unknown-key"),
        ("file", "k8s.yml"),
        ("document", "Deployment/shop"),
        ("path", "spec.replcias"),
        ("meant", "replicas"),
        (
            "message",
            "Deployment does not know spec.replcias, did you mean replicas",
        ),
    ] {
        assert_eq!(note.get(field).text(), expected);
    }
    assert_eq!(note.get("line").number(), "15");
    assert_eq!(notes(&ran.messages).len(), 1);
    // without one, the output is the same as before
    let ran = place.run(&[&["set", "k8s.yml", "metadata.namespace", "a"], &shop[..]].concat());
    let Json::Map(fields) = read_json(&ran.output) else {
        panic!("{}", ran.output);
    };
    let names: Vec<&str> = fields.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["written", "changes", "skipped"]);
    place.write(
        "patch.json",
        r#"[{"op": "add", "path": "/spec/zebra", "value": "hunter2"}]"#,
    );
    let ran = place.run(&[&["patch", "k8s.yml", "patch.json"], &shop[..]].concat());
    let report = read_json(&ran.output);
    assert_eq!(report.get("notes").list()[0].get("meant"), &Json::Null);
    assert!(!format!("{}{}", ran.output, ran.messages).contains("hunter2"));
}

#[test]
fn a_folder_shows_the_first_ones_and_counts_the_others() {
    let names: Vec<String> = (1..=8).map(|number| format!("k8s/{number}.yml")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), SHOP)).collect();
    let place = Workplace::new(&files);
    let words = [
        "set",
        "k8s",
        "spec.replcias",
        "3",
        "--create",
        "--where",
        "kind=Deployment",
    ];
    let listed = place.run(&[&words[..], &["--dry-run", "--format", "json"]].concat());
    assert_eq!(read_json(&listed.output).get("notes").list().len(), 8);
    let ran = place.run(&words);
    let notes = notes(&ran.messages);
    assert_eq!(notes.len(), 6, "{}", ran.messages);
    assert_eq!(
        notes[4],
        "k8s/5.yml: line 15: Deployment does not know spec.replcias, did you mean replicas"
    );
    assert_eq!(notes[5], "3 more new keys like this");
}
