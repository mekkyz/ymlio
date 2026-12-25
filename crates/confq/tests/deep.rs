//! Files with many more levels than a person writes, and the small stack of Windows.

#[cfg(test)]
mod editor;
#[cfg(test)]
mod workplace;

use editor::{Editor, Json, json, usual_capabilities};
use workplace::{Workplace, with_small_stack};

fn around(start: &str, inside: &str, end: &str, levels: usize) -> String {
    format!("{}{inside}{}", start.repeat(levels), end.repeat(levels))
}

fn workflow(levels: usize) -> String {
    let steps = around("[{parallel: ", "[{run: ls}]", "}]", levels);
    format!("on: push\njobs:\n  a:\n    runs-on: x\n    steps: {steps}\n")
}

#[test]
fn validate_compares_a_very_deep_file() {
    let itself = r##"{"items": {"$ref": "#"}, "additionalProperties": {"anyOf": [{"$ref": "#"}]}}"##;
    for levels in [200, 10_000] {
        let schema = around("{type: object, properties: {a: ", "{type: string}", "}}", levels);
        let definition = format!(
            "apiVersion: apiextensions.k8s.io/v1\nkind: CustomResourceDefinition\nmetadata: {{name: as.x.io}}\nspec:\n  \
             group: x.io\n  names: {{kind: A, plural: as}}\n  scope: Namespaced\n  versions:\n  - name: v1\n    \
             served: true\n    storage: true\n    schema:\n      openAPIV3Schema: {schema}\n"
        );
        let place = Workplace::new(&[
            ("crd.yml", &definition),
            (".github/workflows/w.yml", &workflow(levels)),
            ("list.yml", &around("[", "1", "]", levels)),
            ("map.yml", &around("{a: ", "1", "}", levels)),
            ("itself.json", itself),
            ("deep.json", &around(r#"{"anyOf": ["#, "{}", "]}", levels)),
            ("same.json", r##"{"uniqueItems": true, "items": {"$ref": "#"}}"##),
        ]);
        for arguments in [
            &["crd.yml"][..],
            &[".github/workflows/w.yml"],
            &["list.yml", "map.yml", "--schema", "itself.json"],
            &["list.yml", "--schema", "deep.json"],
            &["list.yml", "--schema", "same.json"],
        ] {
            let arguments = [&["validate"], arguments].concat();
            place.run_with_small_stack("", &arguments).says(0, &["no findings in "]);
        }
    }
}

#[test]
fn the_language_server_reads_a_very_deep_file() {
    let (program, arguments) = with_small_stack(&["lsp"]);
    let mut editor = Editor::start(program, &arguments);
    editor.hello(usual_capabilities());
    let uri = "file:///x/.github/workflows/w.yml";
    editor.open(uri, "yaml", &workflow(200));
    assert!(editor.findings(uri).is_empty());
    let place = json!({"textDocument": {"uri": uri}, "position": {"line": 4, "character": 6}});
    let answer = editor.request("textDocument/hover", place);
    assert!(!answer.has("error"), "{answer}");
    editor.shutdown();
    assert_eq!(editor.exit(), (Some(0), String::new()));
}

#[test]
fn merge_leaves_a_very_deep_file_to_git() {
    let around: String = (0..2000).map(|level| format!("{}a:\n", " ".repeat(level))).collect();
    let version = |b: i32, c: i32| format!("{around}b: {b}\nc: {c}\n");
    let place = Workplace::new(&[
        ("base.yml", &version(1, 1)),
        ("ours.yml", &version(2, 1)),
        ("theirs.yml", &version(1, 2)),
    ]);
    let arguments = ["merge", "base.yml", "ours.yml", "theirs.yml", "-o", "new.yml"];
    place
        .run_with_small_stack("", &arguments)
        .says(1, &["a conflict is left: the files have more than 100 levels"]);
}

#[test]
fn the_open_places_of_a_very_deep_file_need_little_stack() {
    let around: String = (0..2000).map(|level| format!("{}a:\n", " ".repeat(level))).collect();
    let version = |b: i32, c: i32| format!("{around}b: {b}\nc: {c}\n");
    let place = Workplace::new(&[
        ("base.yml", &version(1, 1)),
        ("ours.yml", &version(2, 2)),
        ("theirs.yml", &version(3, 3)),
    ]);
    let arguments = [
        "merge",
        "base.yml",
        "ours.yml",
        "theirs.yml",
        "-o",
        "new.yml",
        "--ours",
        "",
    ];
    place
        .run_with_small_stack("", &arguments)
        .says(1, &["a conflict is left: the files have more than 100 levels"]);
}
