//! `ymlio validate`.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const SCHEMA: &str = r##"{
  "type": "object",
  "additionalProperties": false,
  "properties": {
    "image": {"type": "string"},
    "ports": {"$ref": "parts/ports.json#/definitions/ports"}
  }
}
"##;

const PORTS: &str = r#"{"definitions": {"ports": {"type": "array", "items": {"type": "integer"}}}}"#;

fn place() -> Workplace {
    Workplace::new(&[
        ("schema.json", SCHEMA),
        ("parts/ports.json", PORTS),
        ("a.yml", "image: x\nports: [80]\n"),
        ("conf/b.yml", "---\nimage: x\n---\nimages: hunter2\nports: [hunter2]\n"),
        ("conf/c.yaml", "{{- if .x }}\nimage: {{ .Values.image }}\n{{- end }}\n"),
    ])
}

#[test]
fn files_are_compared_with_a_schema() {
    let place = place();
    place.run(&["validate", "a.yml", "--schema", "schema.json"]).expect(
        0,
        "",
        &["no findings in 1 file, compared with schema.json"],
    );
    let line = "conf/b.yml:4:1: images is no key of this document. Did you mean image? (unknown-key)\n";
    let other = "conf/b.yml:5:9: ports[0] is a text, but it has to be a whole number. Look for a wrong indentation or a \
                 typing mistake. (wrong-type)\n";
    let all = place.run(&["validate", ".", "--schema", "schema.json"]);
    all.expect(
        1,
        &format!("{line}{other}"),
        &[
            "conf/c.yaml: template, only the keys and values that stand there are compared",
            "2 findings in 1 of 3 files, compared with schema.json",
        ],
    );
    let ran = place.run(&[
        "validate",
        "conf",
        "--schema",
        "schema.json",
        "--ignore",
        "unknown-key",
        "--exclude",
        "c.yaml",
    ]);
    ran.expect(1, other, &["1 finding in 1 file"]);
    let ran = place.run(&["validate", "conf", "--schema", "schema.json", "--ignore", "unknown-kye"]);
    ran.expect(2, "", &["there is no rule \"unknown-kye\"", "did you mean unknown-key"]);
    let sarif = place
        .run(&["validate", ".", "--schema", "schema.json", "--format", "sarif"])
        .output;
    assert!(
        sarif.contains("\"ruleId\": \"unknown-key\"") && !sarif.contains("hunter2"),
        "{sarif}"
    );
}

#[test]
fn a_schema_finds_the_files_next_to_it() {
    let own = |id: &str| SCHEMA.replacen('{', &format!("{{\n  \"$id\": \"{id}\","), 1);
    let place = place();
    let input = "ports: [a]\n";
    for (name, schema) in [
        ("dir/schema.json", SCHEMA.to_string()),
        ("dir/own.json", own("https://example.com/v1/own.json")),
    ] {
        place.write(name, &schema);
        place.write("dir/parts/ports.json", PORTS);
        let words = ["validate", "-", "--schema", name];
        place.run_with(input, &words).expect(1, "standard input:1:9: ports[0] is a text, but it has to be a whole number. Look for a wrong indentation or a typing mistake. (wrong-type)\n", &[]);
        std::fs::remove_file(place.path("dir/parts/ports.json")).unwrap();
        let ran = place.run_with(input, &words);
        ran.expect(
            0,
            "",
            &["parts/ports.json is not there, so what the schema says in it is not checked"],
        );
        assert_eq!(ran.messages.matches("is not there").count(), 1, "{}", ran.messages);
    }
}

#[test]
fn a_missing_or_wrong_schema_is_explained() {
    let place = place();
    place.write("broken.json", "{\"type\": \n");
    for (words, expected) in [
        (vec!["a.yml"], "--schema is missing"),
        (vec!["--schema", "schema.json"], "FILE is missing"),
        (
            vec!["a.yml", "--schema", "nothing.json"],
            "there is no file nothing.json",
        ),
        (
            vec!["a.yml", "--schema", "https://example.com/a.json"],
            "ymlio never goes online",
        ),
        (vec!["-", "--schema", "-"], "cannot both be standard input"),
        (vec!["a.yml", "--schema", "broken.json"], "broken.json"),
    ] {
        place.run(&[&["validate"], &*words].concat()).expect(2, "", &[expected]);
    }
}
