//! `confq lsp`, seen by a small editor that shares no code with confq.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "a wrong answer has to stop the test"
)]

#[cfg(test)]
mod editor;
#[cfg(test)]
mod workplace;

use editor::{Editor, Finding, Json, json, usual_capabilities};
use workplace::Workplace;

const URI: &str = "file:///t.yml";

fn start(arguments: &[&str]) -> Editor {
    let arguments: Vec<_> = ["lsp"].iter().chain(arguments).copied().collect();
    let mut editor = Editor::start(env!("CARGO_BIN_EXE_confq"), &arguments);
    editor.hello(usual_capabilities());
    editor
}

fn bye(mut editor: Editor) {
    editor.shutdown();
    assert_eq!(editor.exit(), (Some(0), String::new()));
}

fn findings(text: &str) -> Vec<Finding> {
    let mut editor = start(&[]);
    editor.open(URI, "yaml", text);
    let findings = editor.findings(URI);
    bye(editor);
    findings
}

const DIFFICULT: &[&str] = &[
    "",
    "a: 1\n",
    "a: no\nb: 3.10\nc: 010\nd: 22:22\ne: 1e3\n",
    "\u{feff}a: no # \u{1f389}\r\n\u{1f389}: {\u{e4}: on, b: \"\u{1f389}\", c: off}\r\n",
    "a: no\rb: yes\r",
    "a: 1\na: 2",
    "a: \"x\nb: 1\n",
    "a:\n  - b\n c: 1\n",
    "x: *y\n---\nz: {{ v }}\n",
    "- a\n-b\n",
    "a: \u{85}\u{7f}x\u{fffe}\u{200b}\n",
    "a: x\u{a0}y\u{2028}z\nb: no\n",
    "<<<<<<< a\na: 1\n=======\na: 2\n>>>>>>> b\n",
    "# confq: ignore boolean-word\na: no\nb: 3.10\n",
];

#[test]
fn the_findings_are_the_ones_of_lint() {
    let place = Workplace::new(&[]);
    let mut editor = start(&[]);
    for (number, text) in DIFFICULT.iter().enumerate() {
        place.write("t.yml", text);
        let expected = Json::read(&place.run(&["lint", "--format", "json", "t.yml"]).output);
        let uri = format!("file:///{number}.yml");
        editor.open(&uri, "yaml", text);
        let found = editor.findings(&uri);
        let found: Vec<_> = found.iter().filter(|finding| !finding.code.is_empty()).collect();
        assert_eq!(found.len(), expected.list().len(), "{text:?}");
        for (found, expected) in found.iter().zip(expected.list()) {
            let get = |name: &str| expected.get(name).text();
            assert_eq!(found.code, get("rule"), "{text:?}");
            assert_eq!(found.message, format!("{} {}", get("message"), get("fix")), "{text:?}");
            let line = usize::try_from(expected.get("line").number()).unwrap();
            let column = usize::try_from(expected.get("column").number()).unwrap();
            let shown = text
                .split_inclusive(['\r', '\n'])
                .collect::<String>()
                .replace("\r\n", "\n");
            let shown = shown.split(['\r', '\n']).nth(line - 1).unwrap();
            let mark = usize::from(shown.starts_with('\u{feff}'));
            let units: usize = shown.chars().take(column - 1 + mark).map(char::len_utf16).sum();
            assert_eq!((found.line, found.start), (line - 1, units), "{text:?}");
            assert_eq!(found.source, "confq");
        }
    }
    bye(editor);
}

const DEPLOYMENT: &str = "apiVersion: apps/v1
kind: Deployment
metadata: {name: a}
spec:
  replcias: hunter2
  template:
    metadata: {labels: {a: b}}
    spec: {containers: [{name: a, image: b, ports: [{containerPort: '80'}]}]}
";

/// The address of a file or folder, as VS Code writes it.
fn address(place: &Workplace, name: &str) -> String {
    let path = place.path(name).to_str().unwrap().replace('\\', "/");
    let path = path.trim_end_matches('/').replace(':', "%3A").replace(' ', "%20");
    format!("file:///{}", path.trim_start_matches('/'))
}

fn start_in(place: &Workplace, folder: &str, arguments: &[&str]) -> Editor {
    let arguments: Vec<_> = ["lsp"].iter().chain(arguments).copied().collect();
    let mut editor = Editor::start(env!("CARGO_BIN_EXE_confq"), &arguments);
    editor.hello_in(&[&address(place, folder)], usual_capabilities());
    editor
}

#[test]
fn the_findings_of_validate_are_there_too() {
    let named = "# yaml-language-server: $schema=../my%20schema.json\nport: hunter2\nprot: 1\n";
    let place = Workplace::new(&[
        ("deployment.yml", DEPLOYMENT),
        (
            "compose.yml",
            "services:\n  web:\n    imge: x # confq: ignore unknown-key\n    prots: [80]\n",
        ),
        (
            ".github/workflows/a.yml",
            "on: psh\njobs: {a: {runs-on: x, steps: [{rnu: x}]}}\n",
        ),
        (
            "action.yml",
            "name: a\ndescription: b\nruns: {using: composite, stesp: []}\n",
        ),
        ("a/named.yml", &named.replace("%20", "-")),
        (
            "my-schema.json",
            "{ // ours\n\"properties\": {\"port\": {\"type\": \"integer\"}}, \"additionalProperties\": false,}",
        ),
        ("chart/values.yaml", "port: hunter2\n"),
        (
            "chart/values.schema.json",
            "{\"properties\": {\"port\": {\"type\": \"integer\"}}, \"required\": [\"name\"]}",
        ),
        ("patches/kustomization.yaml", "patches: [{path: web.yml}]\n"),
        ("patches/web.yml", DEPLOYMENT),
        (
            "a b/object.json",
            "{\"apiVersion\": \"v1\", \"kind\": \"Pod\", \"spce\": 1}",
        ),
        ("other.yml", "a: 1\n"),
        ("broken.yml", "apiVersion: v1\nkind: Pod\nspce: \"1\n"),
        (
            "template.yml",
            "{{- if .Values.a }}\napiVersion: v1\nkind: Pod\nspce: {{ .Values.b }}\n{{- end }}\n",
        ),
    ]);
    let mut editor = start_in(&place, "", &[]);
    let mut count = 0;
    for name in place.names().iter().filter(|name| !name.ends_with('/')) {
        let ran = place.run(&["validate", "--format", "json", name]);
        // an error is no finding, such as for a file without a schema or one that cannot be read
        let expected = if ran.code == 2 {
            json!([])
        } else {
            Json::read(&ran.output)
        };
        let uri = address(&place, name);
        editor.open(&uri, "yaml", &place.read(name));
        let found = editor.findings(&uri);
        let rules = confq_core::schema::Rule::ALL.map(confq_core::schema::Rule::name);
        let found: Vec<_> = found
            .iter()
            .filter(|finding| rules.contains(&finding.code.as_str()))
            .collect();
        let shown = |finding: &&Finding| (finding.line + 1, finding.code.clone(), finding.message.clone());
        let found_there = |finding: &Json| {
            let message = format!("{} {}", finding.get("message").text(), finding.get("fix").text());
            let line = usize::try_from(finding.get("line").number()).unwrap();
            (line, finding.get("rule").text().to_string(), message)
        };
        let found: Vec<_> = found.iter().map(shown).collect();
        let expected: Vec<_> = expected.list().iter().map(found_there).collect();
        assert_eq!(found, expected, "{name}");
        count += found.len();
    }
    bye(editor);
    assert_eq!(count, 14);
}

#[test]
fn a_schema_is_only_read_from_an_open_folder() {
    let schema = "{\"properties\": {\"port\": {\"type\": \"integer\"}}}";
    let place = Workplace::new(&[
        ("open/s.json", schema),
        ("closed/s.json", schema),
        ("open/values.yaml", ""),
    ]);
    let about = |folders: &[&str], file: &str, schema: &str| -> Vec<(i64, usize, String)> {
        let mut editor = Editor::start(env!("CARGO_BIN_EXE_confq"), &["lsp"]);
        let folders: Vec<_> = folders.iter().map(|folder| address(&place, folder)).collect();
        let folders: Vec<_> = folders.iter().map(String::as_str).collect();
        editor.hello_in(&folders, usual_capabilities());
        let uri = address(&place, file);
        editor.open(
            &uri,
            "yaml",
            &format!("# hello\n# yaml-language-server: $schema={schema}\nport: x\n"),
        );
        let found = editor.findings(&uri).into_iter();
        let found = found
            .map(|finding| (finding.severity, finding.line, finding.message))
            .collect();
        bye(editor);
        found
    };
    let read = [(
        1,
        2,
        "port is a text, but it has to be a whole number. Look for a wrong indentation or a typing mistake."
            .to_string(),
    )];
    assert_eq!(about(&["open"], "open/a.yml", "s.json"), read);
    assert_eq!(about(&["closed", "open"], "open/a.yml", "s.json"), read);
    assert_eq!(about(&["open"], "open/a.yml", "./../open/s.json"), read);
    let outside = "which is not in a folder that is open here, so it is not read";
    let far = place.path("closed/s.json");
    place.write("open/large.json", &format!("{schema}{}", " ".repeat(5 << 20)));
    for (folders, schema, reason) in [
        (&["open"][..], "../closed/s.json", outside),
        (&["open"], "x/../../closed/s.json", outside),
        (&["open"], far.to_str().unwrap(), outside),
        (&["ope"], "s.json", outside),
        (&[], "s.json", outside),
        (&["open"], "gone.json", "which is not there"),
        (&["open"], "values.yaml", "which cannot be read"),
        (&["open"], "large.json", "which is too large to be read while you type"),
        (
            &["open"],
            "https://x.com/s.json",
            "and confq never goes online: curl -fLO https://x.com/s.json downloads it",
        ),
    ] {
        let found = about(folders, "open/a.yml", schema);
        assert_eq!((found.len(), found[0].0, found[0].1), (1, 3, 1), "{schema}: {found:?}");
        assert!(
            found[0].2.starts_with("This file names ") && found[0].2.ends_with(reason),
            "{schema}: {found:?}"
        );
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(far, place.path("open/link.json")).unwrap();
        assert!(about(&["open"], "open/a.yml", "link.json")[0].2.ends_with(outside));
    }
}

/// What an editor sees in a file that names a schema, with this folder open.
fn with_folder(folder: &str, uri: &str, schema: &str) -> Vec<(i64, String)> {
    let mut editor = Editor::start(env!("CARGO_BIN_EXE_confq"), &["lsp"]);
    editor.hello_in(&[folder], usual_capabilities());
    editor.open(
        uri,
        "yaml",
        &format!("# yaml-language-server: $schema={schema}\nport: x\n"),
    );
    let found = editor.findings(uri).into_iter();
    let found = found.map(|finding| (finding.severity, finding.message)).collect();
    bye(editor);
    found
}

#[test]
fn an_open_folder_is_found_under_each_name_that_an_editor_has_for_it() {
    let schema = "{\"properties\": {\"port\": {\"type\": \"integer\"}}}";
    let place = Workplace::new(&[("Open Folder/s.json", schema)]);
    let (folder, file) = (address(&place, "Open Folder"), address(&place, "Open Folder/a.yml"));
    let is_read = |folder: &str, file: &str| {
        let found = with_folder(folder, file, "s.json");
        found.len() == 1 && found[0].0 == 1
    };
    assert!(is_read(&folder, &file));
    assert!(is_read(&format!("{folder}/"), &file));
    assert!(is_read(&folder.replace("%3A", ":"), &file));
    assert!(is_read(&folder.replace("file:///", "file://localhost/"), &file));
    assert!(!is_read("file://", &file));
    // the disk says if this is the same folder
    let is_same = place.path("open folder").is_dir();
    assert_eq!(is_read(&folder.replace("Open", "open"), &file), is_same);
    assert_eq!(is_read(&folder, &file.replace("Open", "open")), is_same);
    if cfg!(windows) {
        let drive = |address: &str| {
            let (_, path) = address.split_once("file:///").unwrap();
            let mut letters = path.chars();
            let drive = letters.next().unwrap().to_ascii_lowercase();
            format!("file:///{drive}{}", letters.as_str())
        };
        assert!(is_read(&drive(&folder), &file) && is_read(&folder, &drive(&file)));
        assert!(is_read(
            &folder.replace('/', "%5C").replacen("%5C%5C%5C", "///", 1),
            &file
        ));
    }
}

#[test]
fn a_folder_that_is_added_counts_at_once() {
    let schema = "{\"properties\": {\"port\": {\"type\": \"integer\"}}}";
    let place = Workplace::new(&[("one/s.json", schema), ("two/s.json", schema)]);
    let mut editor = Editor::start(env!("CARGO_BIN_EXE_confq"), &["lsp"]);
    let capabilities = json!({"workspace": {"workspaceFolders": true}});
    let answer = editor.hello_in(&[&address(&place, "one")], capabilities);
    let supported = answer.get("capabilities.workspace.workspaceFolders");
    assert_eq!(*supported, json!({"supported": true, "changeNotifications": true}));
    let files = [address(&place, "one/a.yml"), address(&place, "two/a.yml")];
    let open = |editor: &mut Editor, uri: &str| {
        editor.open(uri, "yaml", "# yaml-language-server: $schema=s.json\nport: x\n");
        editor.findings(uri)[0].severity
    };
    assert_eq!((open(&mut editor, &files[0]), open(&mut editor, &files[1])), (1, 3));
    let folder = |name: &str| json!({"uri": (address(&place, name)), "name": "x"});
    let seen = files.each_ref().map(|uri| editor.published(uri));
    let event = json!({"added": [(folder("two"))], "removed": [(folder("one"))]});
    editor.notify("workspace/didChangeWorkspaceFolders", json!({"event": (event)}));
    let kinds = [0, 1].map(|at| editor.last_findings(&files[at], seen[at])[0].severity);
    assert_eq!(kinds, [3, 1]);
    bye(editor);
}

#[test]
fn another_computer_is_never_asked() {
    let place = Workplace::new(&[("a.yml", "")]);
    let (folder, file) = (address(&place, ""), address(&place, "a.yml"));
    let outside = "which is not in a folder that is open here, so it is not read";
    for schema in [
        "//server.invalid/share/s.json",
        r"\\server.invalid\share\s.json",
        r"\\?\UNC\server.invalid\share\s.json",
    ] {
        let start = std::time::Instant::now();
        let found = with_folder(&folder, &file, schema);
        assert_eq!((found.len(), found[0].0), (1, 3), "{schema}: {found:?}");
        // elsewhere, a backslash is a letter of a name in this folder
        let reason = if cfg!(windows) || schema.starts_with('/') {
            outside
        } else {
            "which is not there"
        };
        assert!(
            found[0].1.contains(schema) && found[0].1.ends_with(reason),
            "{schema}: {found:?}"
        );
        assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
    }
}

#[test]
fn a_file_on_a_network_drive_is_compared_by_its_name() {
    let mut editor = start(&[]);
    let uri = "file://server.invalid/share/compose.yml";
    editor.open(uri, "yaml", "servics: {}\n");
    let found = editor.findings(uri);
    assert_eq!(found.len(), 1, "{found:?}");
    bye(editor);
}

#[test]
fn only_the_text_of_the_editor_counts_and_not_the_file() {
    let lines = ["a: no", "services:", "  web: 1", "  db: \"x", "b: on", ""];
    let place = Workplace::new(&[]);
    for (on_disk, in_editor) in [("\n", "\r\n"), ("\r\n", "\n")] {
        place.write("a.yml", &lines.join(on_disk));
        let uri = address(&place, "a.yml");
        let mut editor = start_in(&place, "", &[]);
        let text = lines.join(in_editor);
        editor.open(&uri, "yaml", &text);
        let found = editor.findings(&uri);
        let mistake = found.iter().find(|finding| finding.code == "syntax").unwrap();
        assert_eq!((mistake.line, mistake.start), (3, 6), "{in_editor:?}: {found:?}");
        let offers = editor.actions(&uri, (3, 6), (3, 6), None);
        let repaired = editor.applied(&offers[0]);
        assert_eq!(repaired, text.replace("\"x", "\"x\""), "{in_editor:?}");
        editor.change(&uri, &repaired);
        assert_eq!(editor.findings(&uri).len(), 2);
        for offer in editor.actions(&uri, (0, 3), (0, 3), None) {
            let changed = editor.applied(&offer);
            assert!(
                changed.ends_with(repaired.split_once("services").unwrap().1),
                "{changed:?}"
            );
            let breaks = changed.matches('\n').count();
            let expected = if in_editor == "\n" { 0 } else { breaks };
            assert_eq!(
                (changed.matches("\r\n").count(), changed.matches('\r').count()),
                (expected, expected)
            );
        }
        let place_of_key =
            json!({"textDocument": {"uri": (uri.as_str())}, "position": {"line": 2, "character": 3}, "newName": "api"});
        let answer = editor.request("textDocument/rename", place_of_key);
        assert_eq!(editor.renamed(&answer), repaired.replace("web", "api"), "{in_editor:?}");
        bye(editor);
        assert_eq!(place.read("a.yml"), lines.join(on_disk));
    }
}

#[test]
fn a_schema_of_another_program_can_have_a_mark_and_other_line_ends() {
    let schema = "\u{feff}{\r\n  // ours\r\n  \"properties\": {\"port\": {\"$ref\": \"parts/n.json\"}}\r\n}\r\n";
    let place = Workplace::new(&[
        ("C#/s.json", schema),
        ("C#/parts/n.json", "\u{feff}{\"type\": \"integer\"}\r\n"),
    ]);
    let file = address(&place, "C#/a.yml").replace('#', "%23");
    let found = with_folder(&address(&place, ""), &file, "s.json");
    assert_eq!((found.len(), found[0].0), (1, 1), "{found:?}");
}

#[test]
fn the_notes_of_validate_stand_at_their_lines() {
    let place = Workplace::new(&[]);
    let mut editor = start_in(&place, "", &[]);
    let mut notes = |uri: &str, text: &str| -> Vec<(i64, usize, usize, String)> {
        editor.open(uri, "yaml", text);
        let found = editor.findings(uri).into_iter();
        found
            .map(|note| (note.severity, note.line, note.start, note.message))
            .collect()
    };
    let new = "zebra is a key that this version of confq does not know, so it is not checked";
    let expected = |line, start, message: &str| (3, line, start, message.to_string());
    let text = "on: push\njobs:\n  a:\n    zebra: 1\n    runs-on: x\n    steps:\n      - {run: x, zebra: 1}\n";
    let workflow = "file:///x/.github/workflows/a.yml";
    let found = notes(workflow, text);
    assert_eq!(found, [expected(3, 4, new), expected(6, 17, new)]);
    // nothing is left of the text before
    assert_eq!(
        notes(
            "file:///y/.github/workflows/b.yml",
            &text.replace("zebra: 1", "name: x")
        ),
        []
    );
    let kind = "there is no resource.k8s.io/v1beta1 ResourceClam, did you mean resource.k8s.io/v1beta1 ResourceClaim?";
    let object = "apiVersion: resource.k8s.io/v1beta1\nkind: ResourceClam\n---\n";
    let found = notes("untitled:Untitled-1", &object.repeat(2));
    assert_eq!(found, [expected(1, 6, kind), expected(4, 6, kind)]);
    assert_eq!(notes("file:///shop.yml", "apiVersion: shop.com/v1\nkind: Shop\n"), []);
    bye(editor);
}

#[test]
fn the_kind_of_a_finding_is_its_severity() {
    let kinds = |text: &str| -> Vec<(i64, String)> {
        let found = findings(text).into_iter();
        found.map(|finding| (finding.severity, finding.code)).collect()
    };
    let kind = |severity, code: &str| vec![(severity, code.to_string())];
    assert_eq!(kinds("a: \"x\n"), kind(1, "syntax"));
    assert_eq!(kinds("a: no\n"), kind(2, "boolean-word"));
    assert_eq!(kinds("ports:\n  -\"80:80\"\n"), kind(3, ""));
    assert_eq!(kinds("{{- if x }}\na: 1\n{{- end }}\n"), kind(4, ""));
    let wrong = findings("a: 1\nb: no # confq: ignore nonsense\n");
    assert_eq!((wrong.len(), wrong[0].severity, wrong[0].line), (2, 1, 1));
    assert!(
        wrong[0].message.starts_with("there is no rule \"nonsense\""),
        "{}",
        wrong[0].message
    );
}

#[test]
fn a_template_has_notes() {
    let notes = |text: &str| -> Vec<(i64, usize, String, String)> {
        let found = findings(text).into_iter();
        found
            .map(|note| (note.severity, note.line, note.code, note.message))
            .collect()
    };
    let template =
        "This is a template, so not everything is checked. This line only becomes YAML when the template runs.";
    let expected = |found: &[(i64, usize, &str, &str)]| -> Vec<(i64, usize, String, String)> {
        let found = found
            .iter()
            .map(|(kind, line, code, start)| (*kind, *line, code.to_string(), start.to_string()));
        found.collect()
    };
    let text = "{{- if .Values.a }}\nkind: x\nmetadata:\n  name {{ .Values.b }}\n  labels: y\n{{- end }}\n";
    let found = notes(text);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0], expected(&[(4, 0, "", template)])[0]);
    assert_eq!((found[1].0, found[1].1, found[1].2.as_str()), (3, 3, "syntax"));
    assert!(found[1].3.starts_with("probably a mistake: "), "{found:?}");
    let unread = "confq cannot read this template from this line on, so its values are not checked.";
    let found = notes(&format!("# confq: ignore file syntax\n{text}"));
    assert_eq!(found, expected(&[(4, 1, "", template), (4, 4, "", unread)]));
    // no value in a note
    let text = "a: {{ .Values.a }}\npassword: 0123\nb: no\nb: x # confq: ignore nonsense\n";
    let found = notes(text);
    let kinds: Vec<_> = found
        .iter()
        .map(|(kind, line, code, _)| (*kind, *line, code.as_str()))
        .collect();
    let notes_of_lines = [
        (3, 1, "leading-zero"),
        (3, 2, "boolean-word"),
        (3, 3, "duplicate-key"),
        (3, 3, ""),
    ];
    assert_eq!(kinds[0], (4, 0, ""));
    assert_eq!(kinds[1..], notes_of_lines);
    assert!(found.iter().all(|(.., message)| !message.contains("0123")), "{found:?}");
    let mut editor = start(&["--ignore", "leading-zero,duplicate-key"]);
    editor.open(URI, "helm", text);
    assert_eq!(editor.findings(URI).len(), 3);
    assert!(editor.actions(URI, (2, 0), (2, 0), None).is_empty());
    bye(editor);
}

#[test]
fn a_wrong_rule_name_hides_no_other_finding() {
    let codes = |text: &str| -> Vec<(usize, String)> {
        let found = findings(text).into_iter();
        found.map(|finding| (finding.line, finding.code)).collect()
    };
    let (none, word) = (String::new, || "boolean-word".to_string());
    let text = "a: no\nb: 3.10 # confq: ignore lost-zero, bool\n# confq: ignore\nc: off\n";
    assert_eq!(codes(text), [(1, none()), (2, none()), (0, word()), (3, word())]);
    // as somebody types it
    let comment = "# confq: ignore file boolean-word";
    for end in "# confq: ignore".len()..comment.len() {
        assert_eq!(
            codes(&format!("{}\na: no\n", comment.get(..end).unwrap())).len(),
            2,
            "{end}"
        );
    }
    assert!(codes(&format!("{comment}\na: no\n")).is_empty());
}

#[test]
fn an_editor_gets_the_errors_and_not_too_many_findings() {
    let start = std::time::Instant::now();
    for separator in [",\n", ", "] {
        let text = format!("[{}, *a, *b]\n", ["no"; 100_000].join(separator));
        let found = findings(&text);
        assert_eq!(found.len(), 1001);
        assert_eq!(found.iter().filter(|finding| finding.severity == 1).count(), 2);
        let note = "There are 100002 findings, and only 1000 of them are shown here. 'confq lint' lists all.";
        assert_eq!((found[0].severity, found[0].message.as_str()), (3, note));
    }
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    assert_eq!(findings(&"- no\n".repeat(1000)).len(), 1000);
    assert_eq!(findings(&"- *a\n".repeat(3000)).len(), 1001);
}

#[test]
fn rules_can_be_left_out() {
    let mut editor = start(&["--stdio", "--ignore", "boolean-word,lost-zero"]);
    editor.open(URI, "yaml", "a: no\nb: 3.10\nc: 010\n");
    let found = editor.findings(URI);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].code, "leading-zero");
    bye(editor);
    let place = Workplace::new(&[]);
    let mut editor = start(&["--ignore", "wrong-type,unknown-key"]);
    editor.open(URI, "yaml", DEPLOYMENT);
    let found = editor.findings(URI);
    assert_eq!((found.len(), found[0].code.as_str()), (1, "missing-key"));
    bye(editor);
    place
        .run(&["lsp", "--ignore", "nonsense"])
        .says(2, &["there is no rule \"nonsense\"", "boolean-word", "wrong-type"]);
    place
        .run(&["lsp", "--ignore", "boolean-word,wrong-tpye"])
        .says(2, &["did you mean wrong-type"]);
}

#[test]
fn only_the_newest_text_is_checked() {
    let mut text: String = (0..3000).map(|number| format!("k{number}: 1\n")).collect();
    let mut editor = start(&[]);
    editor.open(URI, "yaml", &text);
    for number in 0..30 {
        text.push_str(&format!("n{number}: no\n"));
        editor.change(URI, &text);
    }
    assert_eq!(editor.findings(URI).len(), 30);
    let lists = editor.published(URI);
    assert!(lists < 30, "{lists}");
    bye(editor);
}

#[test]
fn a_text_that_is_not_known_has_no_findings() {
    let mut editor = start(&[]);
    let whole = json!({"text": "a: no\n"});
    let start = json!({"line": 0, "character": 0});
    let part = json!({"range": {"start": (&start), "end": (&start)}, "text": "b: no\n"});
    let document = |version: Json| json!({"uri": URI, "version": version});
    editor.open(URI, "yaml", "a: no\n");
    for (version, change) in [
        (json!(2), json!(&part)),
        (json!(3), json!({})),
        (json!(4), json!({"text": null})),
        (Json::Null, json!({"text": "a: no\n"})),
    ] {
        let last = editor.published(URI);
        let before = editor.last_findings(URI, last.saturating_sub(1));
        assert_eq!(before.len(), 1);
        let count = editor.published(URI);
        editor.change_raw(json!({"textDocument": (document(version)), "contentChanges": [change]}));
        assert!(editor.last_findings(URI, count).is_empty());
        assert!(editor.actions(URI, (0, 0), (0, 0), None).is_empty());
        // a part of a text that is not known helps nobody
        editor.change_raw(json!({"textDocument": (document(json!(9))), "contentChanges": [(&part)]}));
        assert!(editor.last_findings(URI, count + 1).is_empty());
        editor.change_raw(json!({"textDocument": (document(json!(10))), "contentChanges": [(&part), (&whole)]}));
        assert_eq!(editor.last_findings(URI, count + 2).len(), 1);
    }
    let count = editor.published(URI);
    editor.close(URI);
    assert!(editor.last_findings(URI, count).is_empty());
    // a late change of a closed text
    editor.change_raw(json!({"textDocument": (document(json!(11))), "contentChanges": [(&whole)]}));
    editor.request("nothing", Json::Null);
    assert_eq!(editor.published(URI), count + 1);
    bye(editor);
}

#[test]
fn broken_messages_do_not_stop_the_server() {
    let mut editor = start(&[]);
    let code = |answer: &Json| answer.get("error.code").number();
    for broken in ["\u{1}", "{\"id\": 1", "[]", "7", ""] {
        editor.send_bytes(format!("Content-Length: {}\r\n\r\n{broken}", broken.len()).as_bytes());
        assert_eq!(code(&editor.answer(&Json::Null)), -32700, "{broken:?}");
    }
    editor.send_bytes(b"Content-Length: 2\r\n\r\n\xff\xfe");
    assert_eq!(code(&editor.answer(&Json::Null)), -32700);
    let large = 64 * 1024 * 1024 + 1;
    editor.send_bytes(format!("Content-Length: {large}\r\n\r\n{}", " ".repeat(large)).as_bytes());
    assert_eq!(code(&editor.request("textDocument/definition", json!({}))), -32601);
    editor.notify("$/setTrace", json!({"value": "off"}));
    editor.open(URI, "yaml", "a: no\n");
    assert_eq!(editor.findings(URI).len(), 1);
    bye(editor);
}

#[test]
fn a_change_that_cannot_be_read_leaves_no_old_findings() {
    let document = r#""textDocument":{"uri":"file:///t.yml","version":2}"#;
    let mut editor = start(&[]);
    editor.open("file:///other.yml", "yaml", "a: no\n");
    assert_eq!(editor.findings("file:///other.yml").len(), 1);
    // half of an emoji, and a byte that is no letter
    for text in [&b"x\\ud83c: 1"[..], b"x\\\\\\udf89\\ud83c\\u0020", b"x: \xe4"] {
        editor.open(URI, "yaml", "a: 1\nc: no\n");
        assert_eq!(editor.findings(URI).len(), 1);
        let count = editor.published(URI);
        let start =
            format!(r#"{{"method":"textDocument/didChange","params":{{{document},"contentChanges":[{{"text":""#);
        let content = [start.as_bytes(), text, br#""}]}}"#].concat();
        editor.send_bytes(format!("Content-Length: {}\r\n\r\n", content.len()).as_bytes());
        editor.send_bytes(&content);
        assert_eq!(editor.answer(&Json::Null).get("error.code").number(), -32700);
        assert!(editor.last_findings(URI, count).is_empty());
        assert!(editor.actions(URI, (1, 0), (1, 0), None).is_empty());
        editor.change(URI, "b: no\n");
        assert_eq!(editor.findings(URI).len(), 1);
        editor.close(URI);
    }
    assert_eq!(editor.published("file:///other.yml"), 1);
    let document = r#""textDocument":{"uri":"file:///t.json","languageId":"yaml","version":1,"text":"\ud83c"}"#;
    let content = format!(r#"{{"method":"textDocument/didOpen","params":{{{document}}}}}"#);
    editor.send_bytes(format!("Content-Length: {}\r\n\r\n{content}", content.len()).as_bytes());
    assert_eq!(editor.answer(&Json::Null).get("error.code").number(), -32700);
    let document = json!({"uri": "file:///t.json", "version": 2});
    editor.change_raw(json!({"textDocument": document, "contentChanges": [{"text": "{\"a\": 1, \"a\": 2}"}]}));
    let position = json!({"line": 0, "character": 0});
    let range = json!({"start": (&position), "end": (&position)});
    let params = json!({"textDocument": {"uri": "file:///t.json"}, "range": range, "context": {"diagnostics": []}});
    assert_eq!(
        *editor.request("textDocument/codeAction", params).get("result"),
        json!([])
    );
    bye(editor);
}

/// All settings on the page about editors are for YAML, but an editor can send every file.
#[test]
fn a_markdown_page_has_no_findings() {
    let page = "---\ntitle: no\n---\n\n# Hello: a: b\n";
    let mut editor = start(&[]);
    for (uri, language) in [
        ("file:///a.md", "markdown"),
        ("file:///B.MDX", "yaml"),
        ("untitled:1", "markdown"),
    ] {
        editor.open(uri, language, page);
        editor.change(uri, "a: no\n");
        let position = json!({"line": 0, "character": 0});
        let hover = json!({"textDocument": {"uri": uri}, "position": position});
        assert!(editor.request("textDocument/hover", hover).get("result").is_null());
        let document = format!(r#""uri":"{uri}","languageId":"{language}","version":1,"text":"\ud83c""#);
        let content = format!(r#"{{"method":"textDocument/didOpen","params":{{"textDocument":{{{document}}}}}}}"#);
        editor.send_bytes(format!("Content-Length: {}\r\n\r\n{content}", content.len()).as_bytes());
        assert_eq!(editor.answer(&Json::Null).get("error.code").number(), -32700);
        editor.change(uri, "a: no\n");
        editor.open(URI, "yaml", "a: no\n");
        assert_eq!(editor.findings(URI).len(), 1);
        editor.close(URI);
        assert_eq!(editor.published(uri), 0, "{uri}");
    }
    bye(editor);
}

#[test]
fn a_long_header_does_not_take_the_memory() {
    let mut editor = start(&[]);
    editor.send_bytes(b"Content-Length: 67108864\r\n\r\n{");
    assert_eq!(editor.end_of_input(), (Some(1), String::new()));
    let mut editor = start(&[]);
    editor.send_bytes(b"Content-Length: 99999999999999\r\n\r\n{");
    assert_eq!(editor.end_of_input(), (Some(1), String::new()));
}

#[test]
fn the_exit_code_says_if_the_editor_said_goodbye() {
    bye(start(&[]));
    assert_eq!(start(&[]).exit().0, Some(1));
    assert_eq!(start(&[]).end_of_input().0, Some(1));
    let mut editor = start(&[]);
    editor.shutdown();
    assert_eq!(editor.end_of_input().0, Some(1));
}

#[test]
fn a_goodbye_without_an_id_counts_too() {
    let mut editor = Editor::start(env!("CARGO_BIN_EXE_confq"), &["lsp"]);
    editor.notify("shutdown", Json::Null);
    assert_eq!(editor.exit().0, Some(1));
    let mut editor = start(&[]);
    editor.notify("shutdown", Json::Null);
    assert_eq!(editor.exit().0, Some(0));
}

#[test]
fn requests_at_the_wrong_time_get_an_error() {
    let mut editor = Editor::start(env!("CARGO_BIN_EXE_confq"), &["lsp"]);
    let code = |answer: Json| answer.get("error.code").number();
    assert_eq!(code(editor.request("shutdown", Json::Null)), -32002);
    let hello = editor.hello(usual_capabilities());
    assert_eq!(hello.get("serverInfo.name").text(), "confq");
    assert_eq!(code(editor.request("initialize", json!({"capabilities": {}}))), -32600);
    editor.shutdown();
    assert_eq!(code(editor.request("shutdown", Json::Null)), -32600);
    assert_eq!(editor.exit().0, Some(0));
}

/// The offers at a line, and what the text is after each of them.
fn offers(text: &str, line: usize) -> Vec<(String, String)> {
    let mut editor = start(&[]);
    editor.open(URI, "yaml", text);
    editor.findings(URI);
    let actions = editor.actions(URI, (line, 0), (line, 0), None);
    let offers = actions.iter().map(|action| {
        assert_eq!((action.kind.as_str(), action.is_preferred), ("quickfix", None));
        (action.title.clone(), editor.applied(action))
    });
    let offers = offers.collect();
    bye(editor);
    offers
}

fn titles(text: &str, line: usize) -> Vec<String> {
    offers(text, line).into_iter().map(|(title, _)| title).collect()
}

/// The offers whose title has this in it.
fn offers_with(part: &str, text: &str, line: usize) -> Vec<(String, String)> {
    let mut offers = offers(text, line);
    offers.retain(|(title, _)| title.contains(part));
    offers
}

#[test]
fn quotes_are_the_ones_of_set() {
    let place = Workplace::new(&[]);
    for (text, value, line, column) in [
        ("a: no\n", "no", 1, 4),
        ("a: no", "no", 1, 4),
        ("\u{feff}a: 3.10 # why\r\nb: 1\r\n", "3.10", 1, 4),
        ("# \u{1f389}\r\n\u{1f389}: {\u{e4}: on, b: 1}\r\n", "on", 2, 8),
        ("a:\n  - 22:22\n  - x\n", "22:22", 2, 5),
        ("a: 1\n---\nb: 010\n---\nc: 1\n", "010", 3, 4),
        ("a: {{ x }}\nb: 1\n", "{{ x }}", 1, 4),
        ("[1, off]\n", "off", 1, 5),
    ] {
        place.write("t.yml", text);
        let is_named = !matches!(value, "010" | "{{ x }}");
        let named = if is_named {
            format!("\"{value}\"")
        } else {
            "the value".into()
        };
        let there = format!("t.yml:{line}:{column}");
        assert_eq!(place.run(&["set", &there, value, "--text"]).code, 0, "{text:?}");
        assert_eq!(
            offers_with("in quotes", text, line - 1),
            [(format!("Write {named} in quotes"), place.read("t.yml"))],
            "{text:?}"
        );
    }
}

#[test]
fn every_offer_on_a_line_names_its_place() {
    let quotes = |text: &str| -> Vec<String> {
        let offers = offers_with("in quotes", text, 0).into_iter();
        offers.map(|(title, _)| title).collect()
    };
    let expected = [
        "Write \"no\" in quotes (column 8)",
        "Write \"3.10\" in quotes (column 15)",
    ];
    assert_eq!(quotes("\u{1f389}: {a: no, b: 3.10}\n"), expected);
    let titles = quotes(&format!("a: [{}]\n", ["no"; 30].join(", ")));
    assert_eq!(titles.len(), 10);
    assert_eq!(titles[9], "Write \"no\" in quotes (column 41)");
}

#[test]
fn the_offers_are_the_ones_around_the_cursor() {
    let mut editor = start(&[]);
    editor.open(URI, "yaml", &format!("a: [{}]\n", ["22:22"; 30].join(", ")));
    let mut columns = |character: usize| -> Vec<String> {
        let actions = editor.actions(URI, (0, character), (0, character), None).into_iter();
        let quotes = actions.filter(|action| action.title.contains("in quotes"));
        let column = |title: String| {
            title
                .split("(column ")
                .nth(1)
                .unwrap()
                .trim_end_matches(')')
                .to_string()
        };
        quotes.map(|action| column(action.title)).collect()
    };
    for (character, first, last) in [(0, "5", "68"), (109, "110", "75"), (999, "208", "145"), (4, "5", "68")] {
        let found = columns(character);
        assert_eq!(
            (found.len(), found[0].as_str(), found[9].as_str()),
            (10, first, last),
            "{character}"
        );
    }
    // the first one stays the same, but not the others
    let more = |first: usize| {
        (first..first + 9)
            .map(|number| format!("{number}.10"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let word = "x".repeat(60);
    let text = format!("a: [{}, \"{word}\", no, \"{word}\", {}]\n", more(1), more(11));
    editor.change(URI, &text);
    let at = text.find("no").unwrap();
    for (character, part) in [(at - 9, "9.10"), (at + 9, "11.10")] {
        let titles = editor.actions(URI, (0, character), (0, character), None).into_iter();
        let titles: Vec<_> = titles.map(|action| action.title).collect();
        assert!(titles[0].contains("\"no\"") && titles[2].contains(part), "{titles:?}");
    }
    bye(editor);
}

#[test]
fn a_title_says_that_another_line_changes() {
    let offers = offers_with("Write", "a:\n  no\n", 1);
    let expected = [
        ("Write \"no\" in quotes (2 lines change)", "a: \"no\"\n"),
        (
            "Write false instead of \"no\" if it is a switch (2 lines change)",
            "a: false\n",
        ),
    ];
    assert_eq!(
        offers,
        expected.map(|(title, text)| (title.to_string(), text.to_string()))
    );
    let expected = "Possible repair, line 2: remove it, then line 3: remove this line (2 lines change)";
    assert_eq!(titles("a: [ #fff\n]]\n]\n", 1)[0], expected);
    // with and without an end of the last line
    for end in ["", "\n"] {
        let expected = "Possible repair, line 1: remove the lines 1 to 3 and line 6 (3 lines change)";
        assert_eq!(titles(&format!("Hello\nyou\n\na: 1\n\nBye{end}"), 1)[0], expected);
    }
}

#[test]
fn a_line_break_for_some_programs_leaves_only_repairs() {
    for text in [
        "a: \u{200b}x\nb: \"\u{2028}\"\n",
        "a: no\n# \u{85}\n",
        "a: #fff\n\u{2029}  b: 1\n",
        "a: *x\nb: \u{2028}\n",
    ] {
        assert!(offers(text, 0).is_empty(), "{text:?}");
    }
    assert!(!offers("a: \"x\nb: \u{2028}\n", 0).is_empty());
}

#[test]
fn quotes_keep_a_tag_and_an_anchor() {
    for (text, expected) in [
        ("a: !foo {{ x }} # y\n", "a: !foo \"{{ x }}\" # y\n"),
        ("- &q {{ \"x\" }}\n", "- &q '{{ \"x\" }}'\n"),
        ("a: &q no\n", "a: &q \"no\"\n"),
    ] {
        assert_eq!(offers_with("in quotes", text, 0)[0].1, expected);
    }
    // the alias would change too
    assert!(offers_with("in quotes", "a: &q {{ x }}\nb: *q\n", 0).is_empty());
}

#[test]
fn a_large_text_gets_fewer_offers() {
    let line = format!("- [{}]\n", ["22:22"; 12].join(", "));
    let count = |size: usize| {
        let more = "# a long comment that takes no time to check\n".repeat(size / 45);
        offers_with("in quotes", &format!("{line}{more}"), 0).len()
    };
    assert_eq!((count(1_000), count(700_000), count(3_000_000)), (10, 2, 0));
}

#[test]
fn a_switch_can_become_true_or_false() {
    for (text, line, title, expected) in [
        ("a: no\n", 0, "Write false instead of \"no\"", "a: false\n"),
        (
            "a:\r\n  - On # x\r\n",
            1,
            "Write true instead of \"On\"",
            "a:\r\n  - true # x\r\n",
        ),
        ("{a: &x OFF}\n", 0, "Write false instead of \"OFF\"", "{a: &x false}\n"),
    ] {
        let title = format!("{title} if it is a switch");
        assert_eq!(offers_with("switch", text, line), [(title, expected.to_string())]);
    }
    for text in ["a: 3.10\n", "on: 1\n", "a: &x no\nb: *x\n"] {
        assert!(offers_with("switch", text, 0).is_empty(), "{text}");
    }
}

#[test]
fn colors_and_stars_get_quotes() {
    for (text, line, value, expected) in [
        ("a: #fff \t\n", 0, "#fff", "a: \"#fff\"\n"),
        ("a: *x\"'y\n", 0, "*x\"'y", "a: '*x\"''y'\n"),
        ("a: *x\\n\n", 0, "*x\\n", "a: '*x\\n'\n"),
        ("a: #fff\n", 0, "#fff", "a: \"#fff\"\n"),
        ("a:\r\n  -  #1a2B3c  \r\n", 1, "#1a2B3c", "a:\r\n  -  \"#1a2B3c\"  \r\n"),
        (
            "a: *.example.com # x\n",
            0,
            "*.example.com",
            "a: \"*.example.com\" # x\n",
        ),
        ("a: [*.b, c]\nd: *e\n", 0, "*.b", "a: [\"*.b\", c]\nd: *e\n"),
    ] {
        let what = if value.starts_with('#') { "color" } else { "value" };
        let title = format!("Write the {what} in quotes");
        let expected = [(title, expected.to_string())];
        assert_eq!(offers_with("quotes", text, line), expected, "{text:?}");
    }
    // the alias would change too, only a map can be behind <<, and it would be another key
    for text in ["a: &x #fff\nb: *x\n", "<<: *x\n", "<<: [*x]\n", "*x : 1\n"] {
        assert!(offers_with("Write", text, 0).is_empty(), "{text:?}");
    }
}

#[test]
fn an_invisible_character_can_go() {
    for (text, line, title, expected) in [
        ("a: x\u{200b}y\n", 0, "Delete the invisible character U+200B", "a: xy\n"),
        (
            "a: x\u{200b}y\u{200b}\nb: \u{200b}z\n",
            0,
            "Delete the invisible character U+200B, 2 times",
            "a: xy\nb: \u{200b}z\n",
        ),
        (
            "a: x\u{a0}\n",
            0,
            "Write a normal space instead of the invisible character U+00A0",
            "a: x \n",
        ),
        (
            "a: \"\u{7}\"\nb: \"\u{7}\"\n",
            0,
            "Delete the invisible character U+0007",
            "a: \"\"\nb: \"\u{7}\"\n",
        ),
        (
            "a: |\n  x\u{200b}\n  y\u{200b}\n",
            1,
            "Delete the invisible character U+200B, 2 times (2 lines change)",
            "a: |\n  x\n  y\n",
        ),
        // the joiner of the family stays
        (
            "a: \u{1f468}\u{200d}\u{1f469}x\u{200d}\n",
            0,
            "Delete the invisible character U+200D",
            "a: \u{1f468}\u{200d}\u{1f469}x\n",
        ),
    ] {
        let expected = [(title.to_string(), expected.to_string())];
        assert_eq!(offers_with("character U+", text, line), expected, "{text:?}");
    }
    // the mistake below has nothing to do with it
    let expected = [(
        "Delete the invisible character U+0007".to_string(),
        "a: xy\nb: [\n".to_string(),
    )];
    assert_eq!(offers_with("character U+", "a: x\u{7}y\nb: [\n", 0), expected);
    let expected = [(
        "Delete the invisible character U+001B".to_string(),
        "a: x\u{7}y\n".to_string(),
    )];
    assert_eq!(offers_with("character U+", "a: x\u{1b}\u{7}y\n", 0), expected);
    let many = |count| format!("a: {}\n", "x\u{200b}".repeat(count));
    assert!(offers_with("character U+200B, 20 times", &many(20), 0)[0].1 == format!("a: {}\n", "x".repeat(20)));
    assert!(offers_with("character U+", &many(21), 0).is_empty());
    let list = "ports: [\n  80,\n  \u{feff}#443,\n  8080]\n";
    for more in ["", "c: d: e\n"] {
        assert!(offers_with("character U+", &format!("{list}{more}"), 2).is_empty());
    }
    // the alias on another line would get another value
    assert!(offers_with("character U+", "x: &a 1\ny: &a\u{202e} 2\nz: *a\n", 1).is_empty());
    // each would get another meaning, or nobody can say which one was meant
    for text in [
        "a: no\u{200b}\n",
        "a: x\u{85}y\n",
        "a: \u{200b}# x\n",
        "a: \u{200b}|\n",
        "a: \u{200b}&x y\n",
        "a: \u{200b}!t y\n",
        "a: [x,\u{200b}]\n",
        "a: \u{200b}*x\nb: &x 1\n",
        "a: \u{feff}# x\n",
        "a: x \u{7}# y\nb: 'y\n",
        "a: \u{7}#x: y: z\n",
        "a: b\u{a0}#x: y: z\n",
        "a: x\u{7}y \u{7}#z: b: c\n",
        "\u{feff}  - x\nb: [\u{7}\n",
        "a: \u{7}# x\nb: [\n",
        "\u{feff}  c: 1\nd: 1\n",
        "a\u{200b}: 1\na: 2\na\u{200b}: 1\n",
        "a: x\u{a0}# y\nb: x\u{feff}\n",
        "a: \u{200b}\n\n  b\n",
        "a: \u{200b}# x\nb: x\u{feff}\n",
        "a: [x,\u{feff}]\n",
        "a: \u{feff}*x\n",
        "a: \u{200b}{{ x }}y\n",
        "a: \u{a0}{{ x }} {{ y }}\n",
    ] {
        assert!(offers_with("character U+", text, 0).is_empty(), "{text:?}");
    }
    // the lines below would lose a space too
    assert!(offers_with("character U+", "a: |\n \u{200b} x\n  y\n", 1).is_empty());
    // the invisible one would be a new finding
    assert!(offers_with("in quotes", "a: {{ x\u{200b} }}\n", 0).is_empty());
    assert_eq!(offers_with("character U+", "a: x\u{feff}y\n", 0)[0].1, "a: xy\n");
    assert!(offers_with("character U+202E", "a: \u{202e}*\u{200b}x\n", 0).is_empty());
}

#[test]
fn a_key_gets_another_name() {
    let mut editor = start(&[]);
    let at = |uri: &str, (line, character): (usize, usize)| {
        let position = json!({"line": line, "character": character});
        vec![
            ("textDocument".to_string(), json!({"uri": uri})),
            ("position".to_string(), position),
        ]
    };
    let text = "services:\n  db: 1 # why\n  web:\n    depends_on: [db]\nx: {\"a b\": \u{1f389}, c: db}\n<<: 1\n";
    editor.open(URI, "yaml", text);
    let mut key = |place| {
        let answer = editor.request("textDocument/prepareRename", Json::map(at(URI, place)));
        answer.get("result.placeholder").plain()
    };
    for (place, expected) in [
        ((1, 2), "db"),
        ((1, 4), "db"),
        ((1, 6), ""),
        ((3, 17), ""),
        ((4, 5), "a b"),
        ((4, 15), "c"),
        ((5, 1), ""),
    ] {
        assert_eq!(key(place), expected, "{place:?}");
    }
    let rename = |editor: &mut Editor, uri: &str, place, name: &str| {
        let mut params = at(uri, place);
        params.push(("newName".to_string(), json!(name)));
        let answer = editor.request("textDocument/rename", Json::map(params));
        if answer.has("error") {
            assert_eq!(answer.get("error.code").number(), -32803);
            return answer.get("error.message").plain();
        }
        editor.renamed(&answer)
    };
    assert_eq!(rename(&mut editor, URI, (1, 3), "data"), text.replacen("db", "data", 1));
    assert_eq!(
        rename(&mut editor, URI, (1, 3), "1.10"),
        text.replacen("db", "\"1.10\"", 1)
    );
    assert_eq!(rename(&mut editor, URI, (4, 5), "d"), text.replacen("a b", "d", 1));
    for (place, name, expected) in [
        ((1, 3), "web", "the key web is there already, on line 3"),
        ((1, 3), "", "the new name is empty"),
        ((1, 3), "\"x\"", "without quotes"),
        ((3, 17), "x", "there is no key at the cursor"),
    ] {
        let reason = rename(&mut editor, URI, place, name);
        assert!(reason.contains(expected), "{reason}");
    }
    let json = "{\n  // why\n  \"a\": 1,\n}\n";
    editor.open("file:///tsconfig.json", "json", json);
    let renamed = rename(&mut editor, "file:///tsconfig.json", (2, 4), "b");
    assert_eq!(renamed, json.replace("\"a\"", "\"b\""));
    let note = "confq: line 4: db is also at services.web.depends_on[0]";
    assert!(editor.told()[0].starts_with(note), "{:?}", editor.told());
    editor.change(URI, "a: [\n");
    assert!(rename(&mut editor, URI, (0, 0), "b").contains("there is no key at the cursor"));
    bye(editor);
    for (capabilities, expected) in [
        (json!({}), Json::Null),
        (
            json!({"workspace": {"workspaceEdit": {"documentChanges": true}}}),
            json!(true),
        ),
        (usual_capabilities(), json!({"prepareProvider": true})),
    ] {
        let mut editor = Editor::start(env!("CARGO_BIN_EXE_confq"), &["lsp"]);
        let hello = editor.hello(capabilities);
        assert_eq!(*hello.get("capabilities.renameProvider"), expected);
        bye(editor);
    }
}

#[test]
fn json_with_comments_is_right_and_keeps_them() {
    let mut editor = start(&[]);
    let mut version = 0;
    let mut open = |name: &str, language: &str, text: &str| -> (Vec<String>, Vec<(String, String)>) {
        version += 1;
        let uri = format!("file:///w/{version}/{name}");
        editor.open(&uri, language, text);
        let found = editor.findings(&uri);
        let mut lines: Vec<_> = found.iter().map(|finding| finding.line).collect();
        lines.dedup();
        let mut offers = Vec::new();
        for line in lines {
            for action in editor.actions(&uri, (line, 0), (line, 0), None) {
                let text = editor.applied(&action);
                offers.push((action.title, text));
            }
        }
        (found.into_iter().map(|finding| finding.code).collect(), offers)
    };
    let right = "{\n  // why\n  \"a\": \"http://x\",\n  \"b\": [1, 1e5,], /* no */\n}\n";
    for (name, language) in [
        ("tsconfig.json", "json"),
        ("tsconfig.json", "jsonc"),
        (".vscode/settings.json", "json"),
        ("a.jsonc", "yaml"),
        ("a.json", "jsonc"),
        ("untitled", "jsonc"),
        ("a.json5", "json5"),
    ] {
        assert_eq!(open(name, language, right), (vec![], vec![]), "{name} {language}");
    }
    let expected = |code: &str, offers: &[(&str, &str)]| {
        let offers = offers.iter().map(|(title, text)| (title.to_string(), text.to_string()));
        (vec![code.to_string()], offers.collect::<Vec<_>>())
    };
    let comma = "Possible repair, line 3: write a comma behind the entry above";
    assert_eq!(
        open("tsconfig.json", "json", "{ // x\n  \"a\": 1\n  \"b\": 2 // y\n}\n"),
        expected("syntax", &[(comma, "{ // x\n  \"a\": 1,\n  \"b\": 2 // y\n}\n")])
    );
    assert_eq!(
        open("a.json", "json", "{\"a\": 1,}\n"),
        expected(
            "extra-comma",
            &[("Delete the comma behind the last entry", "{\"a\": 1}\n")]
        )
    );
    assert_eq!(
        open("package.json", "json", "{\"a\": 1} // x\n"),
        expected("comment-in-json", &[])
    );
    // the quote can be missing before or behind the //
    let unclear = "{\n  \"a\": \"x // y,\n  \"b\": 1 // z\n}\n";
    assert_eq!(open("tsconfig.json", "json", unclear), expected("syntax", &[]));
    // YAML, but no JSON
    assert_eq!(open("a.json", "json", "{a: 1, b: no}\n"), expected("syntax", &[]));
    bye(editor);
}

#[test]
fn a_comment_can_allow_a_value() {
    for (text, line, title, expected) in [
        (
            "a: no\r\nb: no\r\n",
            1,
            "it on this line with # confq: ignore boolean-word",
            "a: no\r\nb: no # confq: ignore boolean-word\r\n",
        ),
        (
            "a: [no, on, 3.10] # why  \n",
            0,
            "all 2 on this line with # confq: ignore boolean-word",
            "a: [no, on, 3.10] # why # confq: ignore boolean-word  \n",
        ),
        (
            "a: [no, 3.10] # confq: ignore lost-zero",
            0,
            "it on this line with # confq: ignore lost-zero, boolean-word",
            "a: [no, 3.10] # confq: ignore lost-zero, boolean-word",
        ),
        (
            "a: 1\na: 2\n",
            1,
            "it on this line with # confq: ignore duplicate-key",
            "a: 1\na: 2 # confq: ignore duplicate-key\n",
        ),
    ] {
        let first = offers_with("Allow", text, line).into_iter().next();
        assert_eq!(
            first,
            Some((format!("Allow {title}"), expected.to_string())),
            "{text:?}"
        );
        assert!(
            findings(expected)
                .iter()
                .all(|found| found.line != line || found.code == "lost-zero"),
            "{expected}"
        );
    }
    // also with other findings on the lines around it
    let text = "a: no\nb: {{ x }}\nc: [no, 3.10]\nc: \u{200b}x\n";
    for (line, count) in [(0, 1), (1, 1), (2, 2), (3, 2)] {
        assert_eq!(offers_with("Allow", text, line).len(), count, "{line}");
    }
    // a comment of its own beside one with a wrong name, or for the whole file
    for comment in ["# confq: ignore nonsense", "# confq: ignore file lost-zero"] {
        let text = format!("a: no {comment}\n");
        let first = offers_with("Allow", &text, 0).remove(0).1;
        assert_eq!(first, format!("a: no {comment} # confq: ignore boolean-word\n"));
    }
    // it would be about the line below
    for text in ["# a\u{202e}\nb: x\u{202e}y\n", "a:\n  # x\u{202e}\n  b: 1\u{200b}\n"] {
        let line = text.lines().take_while(|line| !line.contains('#')).count();
        assert!(offers_with("Allow", text, line).is_empty(), "{text:?}");
    }
    // no comment can be there, and an error stays one
    for (text, line) in [("a: *x\n", 0), ("a: \"\n", 0), ("a: {{ \"x\n  y\" }}\n", 0)] {
        assert!(offers_with("Allow", text, line).is_empty(), "{text:?}");
    }
    let mut editor = start(&[]);
    for (uri, language) in [
        ("file:///t.json", "yaml"),
        ("file:///T.JSON", "yaml"),
        ("untitled:1", "json"),
        ("untitled:2", "jsonl"),
    ] {
        editor.open(uri, language, "{\"a\": 1, \"a\": 2}\n");
        assert_eq!(editor.findings(uri).len(), 1);
        assert!(editor.actions(uri, (0, 0), (0, 0), None).is_empty(), "{uri}");
    }
    editor.close("untitled:1");
    editor.open("untitled:1", "yaml", "a: 1\na: 2\n");
    assert_eq!(editor.findings("untitled:1").len(), 1);
    assert_eq!(editor.actions("untitled:1", (1, 0), (1, 0), None).len(), 1);
    bye(editor);
}

#[test]
fn an_offer_names_its_findings() {
    let mut editor = start(&[]);
    editor.open(URI, "yaml", "a: [no, 3.10, on]\n");
    let found: Vec<Json> = editor.findings(URI).into_iter().map(|finding| finding.raw).collect();
    let actions = editor.actions(URI, (0, 0), (0, 0), None);
    let solved = |part: &str| -> Vec<Json> {
        let mut with = actions.iter().filter(|action| action.title.contains(part));
        with.next().unwrap().diagnostics.clone()
    };
    assert_eq!(solved("\"3.10\" in quotes"), found[1..2]);
    assert_eq!(solved("true instead"), found[2..]);
    assert_eq!(solved("ignore boolean-word"), [found[0].clone(), found[2].clone()]);
    editor.change(URI, "a: \"x\nb: no\n");
    let found = editor.findings(URI);
    let actions = editor.actions(URI, (0, 0), (0, 0), None);
    assert_eq!(actions[0].diagnostics, [found[0].raw.clone()]);
    bye(editor);
}

#[test]
fn a_finding_leads_to_its_rule() {
    let link = |can: bool| {
        let mut editor = Editor::start(env!("CARGO_BIN_EXE_confq"), &["lsp"]);
        editor.hello(json!({"textDocument": {"publishDiagnostics": {"codeDescriptionSupport": can}}}));
        editor.open(URI, "yaml", "a: no\n");
        let found = editor.findings(URI).remove(0).raw;
        bye(editor);
        found
            .has("codeDescription")
            .then(|| found.get("codeDescription.href").text().to_string())
    };
    let page = "https://confq.dev/docs/lint/#boolean-word";
    assert_eq!((link(true).as_deref(), link(false)), (Some(page), None));
    let mut editor = Editor::start(env!("CARGO_BIN_EXE_confq"), &["lsp"]);
    editor.hello(json!({"textDocument": {"publishDiagnostics": {"codeDescriptionSupport": true}}}));
    editor.open("file:///compose.yml", "yaml", "servics: {}\n");
    let found = editor.findings("file:///compose.yml").remove(0).raw;
    bye(editor);
    let page = "https://confq.dev/docs/commands/validate";
    assert_eq!(found.get("codeDescription.href").text(), page);
}

#[test]
fn a_key_leads_to_its_first_place() {
    let related = |can: bool, text: &str| {
        let mut editor = Editor::start(env!("CARGO_BIN_EXE_confq"), &["lsp"]);
        editor.hello(json!({"textDocument": {"publishDiagnostics": {"relatedInformation": can}}}));
        editor.open(URI, "yaml", text);
        let found = editor.findings(URI).into_iter();
        let found: Vec<_> = found
            .map(|finding| finding.raw.get("relatedInformation").clone())
            .collect();
        bye(editor);
        found
    };
    let text = "\u{1f389}: {b: 1, cd: 2}\n---\nab: 1\nx: {c: no,\n  c: 2}\nab: 2\nab: 3\n";
    let at = |line: usize, start: usize, end: usize| {
        let range = json!({"start": {"line": line, "character": start}, "end": {"line": line, "character": end}});
        json!([{"location": {"uri": URI, "range": range}, "message": "The first one is here."}])
    };
    let expected = [Json::Null, at(3, 4, 5), at(2, 0, 2), at(2, 0, 2)];
    assert_eq!(related(true, text), expected);
    assert_eq!(related(true, "on: 1\non: 2\n"), [Json::Null, Json::Null, at(0, 0, 2)]);
    assert_eq!(related(false, text), [Json::Null, Json::Null, Json::Null, Json::Null]);
}

#[test]
fn hover_says_what_why_says() {
    let place = Workplace::new(&[]);
    let text = "\u{feff}x: &a # no\r\n  \u{1f389}: no # why\r\ny:\r\n  <<: *a\r\n  c: [1, 0o17]\r\n";
    place.write("t.yml", text);
    let mut editor = start(&[]);
    editor.open(URI, "yaml", text);
    let mut hover = |line: usize, character: usize| {
        let position = json!({"line": line, "character": character});
        let answer = editor.request(
            "textDocument/hover",
            json!({"textDocument": {"uri": URI}, "position": position}),
        );
        let at = |edge: &str| answer.get(&format!("result.range.{edge}.character")).number();
        let is_there = !answer.get("result").is_null();
        is_there.then(|| {
            (
                answer.get("result.contents.value").text().to_string(),
                at("start"),
                at("end"),
            )
        })
    };
    for (line, character, path, start, end) in [
        (1, 6, "x.\u{1f389}", 6, 8),
        (1, 3, "x.\u{1f389}", 2, 4),
        (0, 1, "x", 1, 2),
        (3, 6, "y.<<", 6, 8),
        (4, 10, "y.c[1]", 9, 13),
    ] {
        let expected = place.run(&["why", "t.yml", path]).output;
        let found = hover(line, character);
        assert_eq!(found, Some((expected.trim_end().to_string(), start, end)), "{path}");
    }
    for (line, character) in [(0, 8), (1, 12), (1, 0), (4, 5), (5, 0), (9, 0)] {
        assert_eq!(hover(line, character), None, "{line}:{character}");
    }
    editor.change(URI, "a: 1\nb: {c: no, c: 2}\na: 3 # x\n");
    let mut hover = |line: usize, character: usize| {
        let position = json!({"line": line, "character": character});
        let params = json!({"textDocument": {"uri": URI}, "position": position});
        let answer = editor.request("textDocument/hover", params);
        let value = answer.get("result.contents.value");
        (!value.is_null()).then(|| value.text().to_string())
    };
    let twice = |key: &str, place: &str| {
        Some(format!(
            "The key \"{key}\" is also {place}. Remove one of them or rename it."
        ))
    };
    for (line, character, place) in [(0, 0, 3), (0, 3, 3), (2, 0, 1), (2, 3, 1)] {
        assert_eq!(
            hover(line, character),
            twice("a", &format!("on line {place}")),
            "{line}:{character}"
        );
    }
    assert_eq!(hover(1, 7), twice("c", "in column 12 of this line"));
    assert_eq!(hover(1, 11), twice("c", "in column 5 of this line"));
    assert_eq!((hover(2, 6), hover(1, 0).is_some()), (None, true));
    editor.change(URI, &format!("{}1: x\n\"1\": y\n", "a: 1\n".repeat(8)));
    let mut hover = |line: usize| {
        let params = json!({"textDocument": {"uri": URI}, "position": {"line": line, "character": 0}});
        let answer = editor.request("textDocument/hover", params);
        let value = answer.get("result.contents.value");
        (!value.is_null()).then(|| value.text().to_string())
    };
    let places = "on line 1, on line 2, on line 4, on line 5, on line 6 and at 2 more places";
    assert_eq!(hover(2), twice("a", places));
    // two different keys
    assert_eq!((hover(8), hover(9)), (None, None));
    bye(editor);
    for text in [
        "a: \"x\n",
        "a: 1\n{{- if x }}\nb: no\n{{- end }}\n",
        "a: no\rb: 1\r",
        "",
    ] {
        let mut editor = start(&[]);
        editor.open(URI, "yaml", text);
        let params = json!({"textDocument": {"uri": URI}, "position": {"line": 0, "character": 3}});
        assert_eq!(
            *editor.request("textDocument/hover", params).get("result"),
            Json::Null,
            "{text:?}"
        );
        bye(editor);
    }
}

#[test]
fn hover_has_a_form_that_the_editor_can_show() {
    let hover = |forms: Json| {
        let mut editor = Editor::start(env!("CARGO_BIN_EXE_confq"), &["lsp"]);
        editor.hello(json!({"textDocument": {"hover": {"contentFormat": forms}}}));
        editor.open(URI, "yaml", "a: x ```` y\n");
        let params = json!({"textDocument": {"uri": URI}, "position": {"line": 0, "character": 3}});
        let answer = editor.request("textDocument/hover", params);
        bye(editor);
        let get = |name: &str| answer.get(&format!("result.contents.{name}")).text().to_string();
        (get("kind"), get("value"))
    };
    let (kind, plain) = hover(json!(["markdown", "plaintext"]));
    assert_eq!((kind.as_str(), &plain), ("plaintext", &hover(Json::Null).1));
    let markdown = format!("`````text\n{plain}\n`````");
    assert_eq!(hover(json!(["markdown"])), ("markdown".to_string(), markdown));
}

#[test]
fn a_repair_names_its_line_and_changes_nothing_else() {
    let place = Workplace::new(&[]);
    for (text, line, title) in [
        (
            "a: \"x\r\nb: 1\r\n",
            0,
            "Possible repair, line 1: write \" at the end of the value",
        ),
        (
            "trigger:\n  platform: x\n  - platform: y\n",
            2,
            "Possible repair, line 2: write - and a space before it",
        ),
        (
            "a: 1 # \u{1f389}\nb\nc: 3\n",
            1,
            "Possible repair, line 2: write a colon at the end of this line",
        ),
    ] {
        let offers = offers(text, line);
        assert_eq!(offers.first().map(|offer| offer.0.as_str()), Some(title), "{text:?}");
        for (title, repaired) in offers {
            let result = place.run_with(&repaired, &["lint", "--format", "json", "-"]).output;
            assert!(!result.contains("\"syntax\""), "{title}: {repaired:?}");
            let kept = repaired
                .split_inclusive('\n')
                .filter(|line| text.contains(line))
                .count();
            assert!(kept + 1 >= text.lines().count(), "{title}: {repaired:?}");
        }
    }
    let text = "a: {b: 1}\nc: Error: no\nd: {b: 1}\n";
    assert_eq!(
        titles(text, 1)[0],
        "Possible repair, line 2: put quotes around the whole value"
    );
    let text = "a: x: 1\nc: Error: no\nd: {b: 1}\n";
    let expected = "Possible repair, line 1: put quotes around the whole value (2 lines change)";
    assert_eq!(titles(text, 0)[0], expected);
    let expected = [
        "Possible repair, line 2: write 2 spaces and no tab",
        "Possible repair, line 2: write spaces and no tab",
    ];
    assert_eq!(titles("r:\n\tl: 1\na: 1\n", 1), expected);
}

#[test]
fn the_first_repair_is_the_one_of_lint() {
    let place = Workplace::new(&[]);
    for (name, text) in [
        ("a.yml", "a: \"x\nb: 1\n"),
        ("a.yml", "a: b: c\nd:\n\te: 1\n"),
        ("a.yml", "a: [{]}\n  b: ?x\n c\n- d: ]\n"),
        ("a.yml", "{{- if x }}\nname {{ .b }}\n{{- end }}\n"),
        ("a.json", "{\n  \"a\": 1 // one\n  \"b\": 2\n}\n"),
        ("a.json", "{\n  b\": \"{{ x }}\",\n  \"c\" \"d\"\n}\n"),
        ("a.json", "{\n  \"a\": \"x, // two\n  \"b\": 1 // three\n}\n"),
        ("a.json", "a: 1\n"),
        ("tsconfig.json", "{\"a\": 1 \"b\": 2,}\n"),
    ] {
        place.write(name, text);
        let _ = place.run(&["lint", name, "--repair"]);
        let uri = format!("file:///{name}");
        let mut editor = start(&[]);
        editor.open(&uri, "yaml", text);
        let found = editor.findings(&uri).into_iter();
        let mut found = found.filter(|finding| finding.code == "syntax");
        let offers = found.next().map(|finding| {
            let at = (finding.line, finding.start);
            editor.actions(&uri, at, at, None)
        });
        let offers = offers.unwrap_or_default();
        let first = offers.iter().find(|offer| offer.title.starts_with("Possible repair"));
        let offered = first.map_or(text.to_string(), |offer| editor.applied(offer));
        assert_eq!(place.read(name), offered, "{text}");
        bye(editor);
    }
}

/// The offers for a line of a file, each with the text after it.
fn offers_in(uri: &str, text: &str, line: usize) -> Vec<(String, String)> {
    let mut editor = start(&[]);
    editor.open(uri, "yaml", text);
    let found = editor.actions(uri, (line, 0), (line, 0), None);
    let found = found.iter().map(|offer| (offer.title.clone(), editor.applied(offer)));
    let found = found.collect();
    bye(editor);
    found
}

const COMPOSE: &str = "file:///compose.yml";
const WORKFLOW: &str = "file:///x/.github/workflows/a.yml";

#[test]
fn the_first_example_for_editors_shows_what_the_page_says() {
    let page = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/editors.md");
    let page = std::fs::read_to_string(page).unwrap().replace("\r\n", "\n");
    let (_, example) = page.split_once("   ```yaml\n").unwrap();
    let (example, after) = example.split_once("   ```\n").unwrap();
    let lines = example.lines().map(|line| line.strip_prefix("   ").unwrap());
    let example: String = lines.map(|line| format!("{line}\n")).collect();
    let mut editor = start(&[]);
    editor.open(COMPOSE, "yaml", &example);
    let found = editor.findings(COMPOSE);
    bye(editor);
    let mut marked: Vec<_> = found.iter().map(|finding| finding.line).collect();
    marked.sort_unstable();
    let marked: Vec<_> = marked
        .iter()
        .map(|line| example.lines().nth(*line).unwrap().trim())
        .collect();
    assert_eq!(marked, ["prots: [\"80:80\"]", "restart: no"], "{found:?}");
    let first = &offers_in(COMPOSE, &example, 3)[0].0;
    assert!(after.contains(&format!("\"{first}\" is the first offer")), "{first}");
}

#[test]
fn the_name_that_was_probably_meant_is_offered() {
    for (uri, text, line, title, old, new) in [
        (
            URI,
            DEPLOYMENT,
            4,
            "Write replicas instead of replcias",
            "replcias",
            "replicas",
        ),
        (
            URI,
            "apiVersion: apps/v1\nkind: Deploymnt # why\nmetadata: {name: x}\n",
            1,
            "Write Deployment here",
            "Deploymnt",
            "Deployment",
        ),
        (
            URI,
            "apiVesion: v1\r\nkind: Pod\r\nmetadata: {}\r\n",
            0,
            "Write apiVersion instead of apiVesion",
            "apiVesion",
            "apiVersion",
        ),
        (
            "file:///a.json",
            "{\"apiVersion\": \"v1\", \"kind\": \"Pod\", \"spce\": {}}",
            0,
            "Write spec instead of spce",
            "spce",
            "spec",
        ),
        (
            COMPOSE,
            "services:\n  web:\n    depends_on:\n      db: {condition: 'service_healty'}\n  db: {}\n",
            3,
            "Write service_healthy here",
            "service_healty",
            "service_healthy",
        ),
        (
            COMPOSE,
            "services:\n  web:\n    depends_on: [dbb]\n  db1: {image: x}\n",
            2,
            "Write db1 here",
            "dbb",
            "db1",
        ),
        (
            COMPOSE,
            "services:\n  web:\n    depends_on:\n      dbb: {condition: service_started}\n  db1: {image: x}\n",
            3,
            "Write db1 instead of dbb",
            "dbb",
            "db1",
        ),
        (
            COMPOSE,
            "services:\n  web:\n    volumes:\n      - \"daat:/hunter2\"\nvolumes: {data: }\n",
            3,
            "Write data here",
            "daat",
            "data",
        ),
        (
            WORKFLOW,
            "on: push\njobs:\n  build: {runs-on: x, steps: [{run: x}]}\n  test:\n    runs-on: x\n    needs: biuld\n    steps: [{run: x}]\n",
            5,
            "Write build here",
            "biuld",
            "build",
        ),
        (
            URI,
            "apiVersion: v1\nkind: Serviec\nmetadata:\n  name: {{ .x }}\n{{- if .y }}\n  labels: {}\n{{- end }}\n",
            1,
            "Write Service here",
            "Serviec",
            "Service",
        ),
    ] {
        let offers = offers_in(uri, text, line);
        let expected = (title.to_string(), text.replace(old, new));
        assert_eq!(offers.first(), Some(&expected), "{text}");
        assert!(offers.iter().all(|(title, _)| !title.contains("hunter2")), "{offers:?}");
    }
    let text = "services:\n  web: {imgae: x, prots: [80]}\n";
    let offers: Vec<_> = offers_in(COMPOSE, text, 1).into_iter().map(|offer| offer.0).collect();
    let expected = [
        "Write image instead of imgae (column 9)",
        "Write ports instead of prots (column 19)",
    ];
    assert_eq!(offers.get(..2).unwrap(), expected);
}

#[test]
fn a_wrong_name_is_not_offered_if_more_would_change() {
    for (uri, text, line) in [
        // nobody can say what was meant
        (COMPOSE, "services:\n  web:\n    zebra: 1\n", 2),
        // the other service would get the new value too
        (
            COMPOSE,
            "services:\n  web: {restart: &x alwyas}\n  db: {restart: *x}\n",
            1,
        ),
        // the template writes a part of it
        (
            URI,
            "{{- if .x }}\napiVersion: v1\nkind: Pod\nsp{{ .y }}ce: 1\n{{- end }}\n",
            3,
        ),
    ] {
        let offers = offers_in(uri, text, line);
        assert!(
            offers.iter().all(|(title, _)| title.starts_with("Allow ")),
            "{offers:?}"
        );
    }
}

#[test]
fn a_missing_key_is_added_and_its_value_only_if_there_is_one() {
    let place = Workplace::new(&[(
        "schema.json",
        "{\"required\": [\"type\", \"port\"], \"properties\": {\"type\": {\"const\": \"3\"}, \"port\": {\"enum\": [80]},
        \"sub\": {\"required\": [\"on\", \"x\", \"y\"], \"properties\": {\"on\": {\"$ref\": \"#/$defs/on\"}}}},
        \"$defs\": {\"on\": {\"const\": true}}}",
    )]);
    let own = "# yaml-language-server: $schema=schema.json\n";
    for (name, text, line, title, expected) in [
        (
            ".github/workflows/a.yml",
            "on: push\njobs:\n  a: # why\n    steps:\n      - run: x\n  # the end\n".to_string(),
            2,
            "Add runs-on, its value is still missing",
            "on: push\njobs:\n  a: # why\n    steps:\n      - run: x\n    runs-on:\n  # the end\n".to_string(),
        ),
        (
            "pod.yml",
            "apiVersion: v1\r\nkind: Pod\r\nspec: {containers: [{image: x}]}\r\n".into(),
            2,
            "Add name, its value is still missing",
            "apiVersion: v1\r\nkind: Pod\r\nspec: {containers: [{image: x, name: }]}\r\n".into(),
        ),
        (
            "own.yml",
            format!("{own}a: 1\n"),
            1,
            "Add type: 3 and port: 80",
            format!("{own}a: 1\ntype: \"3\"\nport: 80\n"),
        ),
        (
            "own.yml",
            format!("{own}type: \"3\"\nport: 80\nsub:\n  a: 1\n"),
            3,
            "Add on: true, x and y, the values of x and y are still missing",
            format!("{own}type: \"3\"\nport: 80\nsub:\n  a: 1\n  \"on\": true\n  x:\n  \"y\":\n"),
        ),
    ] {
        let mut editor = start_in(&place, "", &[]);
        let uri = address(&place, name);
        editor.open(&uri, "yaml", &text);
        let offers = editor.actions(&uri, (line, 0), (line, 0), None);
        assert_eq!(offers[0].title, title);
        assert_eq!(editor.applied(&offers[0]), expected, "{title}");
        // there is nothing more to add now
        editor.change(&uri, &expected);
        let offers = editor.actions(&uri, (line, 0), (line, 0), None);
        assert!(
            !offers.iter().any(|offer| offer.title.starts_with("Add ")),
            "{offers:?}"
        );
        bye(editor);
    }
}

#[test]
fn a_missing_key_gets_the_default_of_the_schema() {
    let place = Workplace::new(&[(
        "schema.json",
        "{\"required\": [\"port\"], \"properties\": {\"port\": {\"type\": \"integer\", \"default\": 80},
        \"sub\": {\"required\": [\"kind\", \"tag\", \"x\"], \"properties\": {\"kind\": {\"const\": \"a\"},
        \"tag\": {\"type\": \"string\", \"default\": \"3.10\"}}},
        \"wrong\": {\"required\": [\"a\"], \"properties\": {\"a\": {\"type\": \"integer\", \"default\": \"many\"}}},
        \"long\": {\"required\": [\"a\"], \"properties\": {\"a\": {\"default\": \"0123456789012345678901234567890\"}}},
        \"list\": {\"required\": [\"a\", \"b\"], \"properties\": {\"a\": {\"default\": []}, \"b\": {\"default\": null}}},
        \"two\": {\"required\": [\"a\"], \"properties\": {\"a\": {\"default\": 1, \"allOf\": [{\"default\": 2}]}}}}}",
    )]);
    let own = "# yaml-language-server: $schema=schema.json\n";
    for (text, title, new) in [
        ("a: 1\n", "Add port: 80 (the default)", "a: 1\nport: 80\n"),
        (
            "port: 1\nsub:\n  a: 1\n",
            "Add kind: a, tag: 3.10 (the default) and x, the value of x is still missing",
            "port: 1\nsub:\n  a: 1\n  kind: a\n  tag: \"3.10\"\n  x:\n",
        ),
        (
            "port: 1\nwrong:\n  b: 1\n",
            "Add a, its value is still missing",
            "port: 1\nwrong:\n  b: 1\n  a:\n",
        ),
        (
            "port: 1\nlong:\n  b: 1\n",
            "Add a, its value is still missing",
            "port: 1\nlong:\n  b: 1\n  a:\n",
        ),
        (
            "port: 1\nlist:\n  c: 1\n",
            "Add a and b, their values are still missing",
            "port: 1\nlist:\n  c: 1\n  a:\n  b:\n",
        ),
        (
            "port: 1\ntwo:\n  b: 1\n",
            "Add a, its value is still missing",
            "port: 1\ntwo:\n  b: 1\n  a:\n",
        ),
    ] {
        let mut editor = start_in(&place, "", &[]);
        let uri = address(&place, "own.yml");
        editor.open(&uri, "yaml", &format!("{own}{text}"));
        let line = text.lines().count().min(2);
        let offers = editor.actions(&uri, (line, 0), (line, 0), None);
        assert_eq!(offers[0].title, title);
        assert_eq!(editor.applied(&offers[0]), format!("{own}{new}"), "{title}");
        bye(editor);
    }
}

#[test]
fn an_editor_can_jump_to_the_empty_place() {
    let kinds = json!({"codeActionKind": {"valueSet": ["quickfix"]}});
    let literals = json!({"codeAction": {"codeActionLiteralSupport": kinds}});
    let edits = json!({"workspaceEdit": {"documentChanges": true, "snippetEditSupport": true}});
    let mut editor = Editor::start(env!("CARGO_BIN_EXE_confq"), &["lsp"]);
    editor.hello(json!({"workspace": edits, "textDocument": literals}));
    let pod = "apiVersion: v1\nkind: Pod\nspec:\n  containers:\n    - image: x\n      env: [{value: \"$1}\"}]\n";
    editor.open("file:///pod.yml", "yaml", pod);
    let snippet = |editor: &mut Editor, line: usize| {
        let place = json!({"line": line, "character": 0});
        let answer = editor.request(
            "textDocument/codeAction",
            json!({
                "textDocument": {"uri": "file:///pod.yml"}, "range": {"start": (&place), "end": (&place)},
                "context": {"diagnostics": []}
            }),
        );
        let edit = answer.get("result").list()[0].get("edit.documentChanges").list()[0]
            .get("edits")
            .list()[0]
            .clone();
        assert!(!edit.has("newText"), "{edit}");
        assert_eq!(edit.get("snippet.kind").text(), "snippet");
        edit.get("snippet.value").text().to_string()
    };
    assert_eq!(snippet(&mut editor, 4), "      name: $1\n");
    assert_eq!(snippet(&mut editor, 5), ", name: $1");
    bye(editor);
}

#[test]
fn a_key_moves_to_the_map_that_it_belongs_to() {
    for (uri, text, line, title, expected) in [
        (
            COMPOSE,
            "services:\n  web:\n    build:\n      context: .\n      # why\n      restart: always\n\n      labels:\n        a: |\n          x\n  db: {image: y}\n",
            5,
            "Write 4 spaces before restart and tty instead of 6, so they belong to services.web (3 lines change)",
            "services:\n  web:\n    build:\n      context: .\n    # why\n    restart: always\n\n    tty: true\n  db: {image: y}\n",
        ),
        (
            COMPOSE,
            "services:\r\n  web:\r\n    build:\r\n      tty: true # why\r\n      context: .\r\n  db: {image: y}\r\n",
            3,
            "Move tty to services.web (2 lines change)",
            "services:\r\n  web:\r\n    build:\r\n      context: .\r\n    tty: true # why\r\n  db: {image: y}\r\n",
        ),
        (
            WORKFLOW,
            "on: push\njobs:\n  a:\n    runs-on: x\n    steps:\n    - run: |\n        a\n\n        b\n      needs: b\n  b: {runs-on: x, steps: [{run: y}]}\n",
            9,
            "Write 4 spaces before needs instead of 6, so it belongs to jobs.a",
            "on: push\njobs:\n  a:\n    runs-on: x\n    steps:\n    - run: |\n        a\n\n        b\n    needs: b\n  b: {runs-on: x, steps: [{run: y}]}\n",
        ),
        (
            COMPOSE,
            "services:\n  web:\n  image: nginx # why\n  command: |\n    a\n\n      b\n  db:\n    image: y\n",
            1,
            "Write 4 spaces before image and command instead of 2, so they belong to services.web (4 lines change)",
            "services:\n  web:\n    image: nginx # why\n    command: |\n      a\n\n        b\n  db:\n    image: y\n",
        ),
        (
            COMPOSE,
            "services:\nweb:\n    image: nginx\nvolumes: {}\n",
            0,
            "Write 2 spaces before web instead of 0, so it belongs to services (2 lines change)",
            "services:\n  web:\n      image: nginx\nvolumes: {}\n",
        ),
    ] {
        let text = text.replace("labels:\n        a: |\n          x\n", "tty: true\n");
        let offers = offers_in(uri, &text, line);
        let offers: Vec<_> = offers
            .iter()
            .filter(|(title, _)| !title.starts_with("Allow "))
            .collect();
        assert_eq!(offers, [&(title.to_string(), expected.to_string())]);
    }
}

#[test]
fn a_key_stays_if_something_else_would_be_wrong_then() {
    for (uri, text, line) in [
        // the key is there already
        (
            COMPOSE,
            "services:\n  web:\n    build:\n      context: .\n      tty: true\n    tty: true\n",
            4,
        ),
        // nobody knows the key above either
        (COMPOSE, "services: {}\nshop:\nweb: 1\n", 2),
        // a template writes its own spaces
        (
            COMPOSE,
            "services:\n  web:\n    build:\n      context: .\n      labels:\n        {{- x | nindent 8 }}\n      tty: true\n",
            6,
        ),
        // the map has brackets
        (COMPOSE, "services:\n  web:\n  image: {a: 1}\n", 1),
        // JSON has no empty value
        (
            "file:///pod.yml",
            "{\"apiVersion\": \"v1\", \"kind\": \"Pod\", \"spec\": {\"containers\": [{\"image\": \"x\"}]}}\n",
            0,
        ),
        (
            "file:///pod.json",
            "{\"apiVersion\": \"v1\", \"kind\": \"Pod\", \"spec\": {\"containers\": [{\"image\": \"x\"}]}}\n",
            0,
        ),
    ] {
        let offers = offers_in(uri, text, line);
        assert!(
            offers.iter().all(|(title, _)| title.starts_with("Allow ")),
            "{offers:?}"
        );
    }
}

#[test]
fn a_comment_can_allow_what_is_in_a_text_over_several_lines() {
    let place = Workplace::new(&[]);
    for (name, text, line, title, expected) in [
        (
            "a.yml",
            "a: |\n  x\u{200b}\n  y\u{202e}\nb: no\n",
            2,
            "Allow all 2 in this text with # confq: ignore invisible-character",
            "a: | # confq: ignore invisible-character\n  x\u{200b}\n  y\u{202e}\nb: no\n",
        ),
        (
            "a.yml",
            "a:\r\n  - b: x\r\n      y\u{200b}\r\n    c: no\r\n",
            2,
            "Allow it in this text with # confq: ignore invisible-character above it",
            "a:\r\n  # confq: ignore invisible-character\r\n  - b: x\r\n      y\u{200b}\r\n    c: no\r\n",
        ),
        (
            "a.yml",
            "- a\n  - b\n",
            1,
            "Allow it in this text with # confq: ignore list-in-text above it",
            "# confq: ignore list-in-text\n- a\n  - b\n",
        ),
        (
            "tsconfig.json",
            "{\n  \"a\": 1.10,\n  \"b\": 1\n}\n",
            1,
            "Allow it on this line with // confq: ignore lost-zero",
            "{\n  \"a\": 1.10, // confq: ignore lost-zero\n  \"b\": 1\n}\n",
        ),
        (
            "a.json",
            "{\n  // why\n  \"a\": 1.10 // confq: ignore rounded-number\n}\n",
            2,
            "Allow it on this line with // confq: ignore rounded-number, lost-zero",
            "{\n  // why\n  \"a\": 1.10 // confq: ignore rounded-number, lost-zero\n}\n",
        ),
    ] {
        let offers = offers_in(&format!("file:///{name}"), text, line);
        let offers: Vec<_> = offers.iter().filter(|(title, _)| title.starts_with("Allow ")).collect();
        assert_eq!(offers, [&(title.to_string(), expected.to_string())]);
        place.write(name, expected);
        let rule = title.rsplit([' ', ',']).find(|word| word.contains('-')).unwrap();
        let left = place.run(&["lint", name]).output;
        assert!(!left.contains(rule), "{left}");
    }
    for name in ["a.json", "package.json"] {
        let offers = offers_in(&format!("file:///{name}"), "{\n  \"a\": 1.10\n}\n", 1);
        assert!(
            !offers.iter().any(|(title, _)| title.starts_with("Allow ")),
            "{offers:?}"
        );
    }
}

#[test]
fn a_comment_can_allow_a_finding_of_validate() {
    let place = Workplace::new(&[]);
    let line = "    zebra: 1";
    for (comment, title, expected) in [
        (
            "",
            "Allow it on this line with # confq: ignore unknown-key",
            " # confq: ignore unknown-key",
        ),
        (
            " # why",
            "Allow it on this line with # confq: ignore unknown-key",
            " # why # confq: ignore unknown-key",
        ),
        (
            " # confq: ignore boolean-word",
            "Allow it on this line with # confq: ignore boolean-word, unknown-key",
            " # confq: ignore boolean-word, unknown-key",
        ),
        (
            " # confq: ignore missing-key",
            "Allow it on this line with # confq: ignore missing-key, unknown-key",
            " # confq: ignore missing-key, unknown-key",
        ),
    ] {
        let text = |comment: &str| format!("services:\n  web:\n{line}{comment}\n    image: x\n");
        let offers = offers_in(COMPOSE, &text(comment), 2);
        assert_eq!(offers, [(title.to_string(), text(expected))]);
        place.write("compose.yml", &text(expected));
        place.run(&["validate", "compose.yml"]).expect(0, "", &["no findings"]);
        place.run(&["lint", "compose.yml"]).expect(0, "", &["no findings"]);
    }
    // a finding of each kind on one line
    let text = "services:\n  web: {zebra: no, tiger: 1}\n";
    let titles: Vec<_> = offers_in(COMPOSE, text, 1).into_iter().map(|offer| offer.0).collect();
    let expected = [
        "Allow it on this line with # confq: ignore boolean-word",
        "Allow all 2 on this line with # confq: ignore unknown-key",
    ];
    assert_eq!(titles.get(titles.len() - 2..).unwrap(), expected);
    let json = "{\"apiVersion\": \"v1\", \"kind\": \"Pod\", \"zebra\": 1}";
    assert_eq!(offers_in("file:///a.json", json, 0), []);
}

#[test]
fn there_is_no_offer_that_could_do_harm() {
    let titles = |text: &str, line| offers_with("Write", text, line);
    // some editors do not see the end of a line there
    assert!(titles("a: no\rb: 1\r", 0).is_empty());
    assert_eq!(titles("a: 22:22\r\nb: 1\r\n", 0).len(), 1);
    // the alias would change too
    assert!(titles("a: &x no\nb: *x\n", 0).is_empty());
    assert_eq!(titles("a: &x 22:22\nb: 1\n", 0).len(), 1);
    // it would be another key
    assert!(titles("on: 1\n", 0).is_empty());
    // the wrong alias would be gone too
    assert!(titles("a: {{ *y }}\n", 0).is_empty());
    // it would become block text
    assert!(titles("a: {{ \"x\n  y\" }}\n", 0).is_empty());
    // nobody can say what is meant
    assert!(titles("a: 1\na: 2\n", 1).is_empty());
    assert!(titles("{{- if x }}\na: no\n{{- end }}\n", 1).is_empty());
}

#[test]
fn only_what_was_asked_for_is_offered() {
    let mut editor = start(&[]);
    editor.open(URI, "yaml", "a: no\nb: on\nc: 1\n");
    let mut titles = |from, to, only: Option<&[&str]>| -> Vec<String> {
        let actions = editor.actions(URI, from, to, only).into_iter();
        actions.map(|action| action.title).take(1).collect()
    };
    let first = ["Write \"no\" in quotes"];
    assert_eq!(titles((0, 0), (0, 0), None), first);
    assert_eq!(titles((0, 0), (2, 1), None), first);
    assert_eq!(titles((0, 0), (0, 5), Some(&["quickfix"])), first);
    assert_eq!(titles((0, 0), (0, 5), Some(&["refactor", ""])), first);
    for only in [&["source.fixAll"][..], &["source"], &["refactor", "quickfix.x"], &[]] {
        assert!(titles((0, 0), (0, 5), Some(only)).is_empty(), "{only:?}");
    }
    assert!(titles((2, 0), (2, 0), None).is_empty());
    bye(editor);
}

#[test]
fn an_editor_that_cannot_check_the_version_gets_no_offers() {
    let kinds = json!({"codeActionKind": {"valueSet": ["quickfix"]}});
    let literals = json!({"codeAction": {"codeActionLiteralSupport": kinds}});
    let edits = |can: bool| json!({"workspaceEdit": {"documentChanges": can}});
    for (capabilities, has_offers) in [
        (json!({"workspace": (edits(true)), "textDocument": (&literals)}), true),
        (json!({"workspace": (edits(false)), "textDocument": (&literals)}), false),
        (json!({"textDocument": (&literals)}), false),
        (json!({"workspace": (edits(true))}), false),
        (json!({}), false),
    ] {
        let mut editor = Editor::start(env!("CARGO_BIN_EXE_confq"), &["lsp"]);
        let hello = editor.hello(capabilities);
        assert_eq!(hello.get("capabilities").has("codeActionProvider"), has_offers);
        editor.open(URI, "yaml", "a: no\n");
        assert_eq!(editor.findings(URI).len(), 1);
        assert_eq!(editor.actions(URI, (0, 0), (0, 0), None).is_empty(), !has_offers);
        bye(editor);
    }
}

#[test]
fn many_aliases_on_one_line_take_no_longer_than_on_many() {
    let start = std::time::Instant::now();
    let text = format!("a: &a no\nz: [{}]\n", ["*a"; 20_000].join(", "));
    assert!(offers_with("Write", &text, 0).is_empty());
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

#[test]
fn the_same_question_again_is_answered_at_once() {
    let mut editor = start(&[]);
    editor.open(URI, "yaml", &"- {a: no, b: 1}\n".repeat(1_500));
    editor.findings(URI);
    let first = std::time::Instant::now();
    let actions = editor.actions(URI, (7, 0), (7, 0), None).len();
    let first = first.elapsed();
    let more = std::time::Instant::now();
    for character in 0..10 {
        assert_eq!(editor.actions(URI, (7, character), (7, character), None).len(), actions);
    }
    assert!(more.elapsed() < first * 5, "{first:?} {:?}", more.elapsed());
    assert_ne!(
        editor.actions(URI, (8, 0), (8, 0), None)[0].raw,
        editor.actions(URI, (7, 0), (7, 0), None)[0].raw
    );
    // the comments are the same for each value of a line
    let line = "- [22:22, no, 3.10, 010, 1e3]\n";
    editor.change(URI, &format!("{line}{}", "- {a: 1, b: 1}\n".repeat(20_000)));
    let first = std::time::Instant::now();
    editor.actions(URI, (0, 3), (0, 3), None);
    let first = first.elapsed();
    let second = std::time::Instant::now();
    editor.actions(URI, (0, 26), (0, 26), None);
    assert!(second.elapsed() < first * 3 / 4, "{first:?} {:?}", second.elapsed());
    bye(editor);
}

#[test]
fn an_offer_is_for_the_newest_text() {
    let mut editor = start(&[]);
    editor.open(URI, "yaml", "a: no\n");
    editor.change(URI, "x: 1\na: no\n");
    let actions = editor.actions(URI, (1, 0), (1, 0), None);
    assert_eq!(editor.applied(&actions[0]), "x: 1\na: \"no\"\n");
    bye(editor);
}

#[test]
fn toml_has_its_findings_and_new_names_but_no_offers() {
    let place = Workplace::new(&[]);
    let mut editor = start(&[]);
    let cargo = "[package]\nname = \"a\"\nrust-version = 1.80\n\n[dependencies.log]\nversion = \"1\"\n\n[features]\nall = [\"dep:log\"]\n";
    let texts = [
        cargo,
        "",
        "a = 1\na = 2\n",
        "a = \"x\nb = 1\n",
        "[a\nb = 010\n",
        "a = \"\u{200b}x\"\n",
        "a = 1.10 # confq: ignore lost-zero\n",
        "apiVersion: v1\nkind: Pod\nspec:\n  hostNetwork: no\n",
    ];
    for (number, text) in texts.iter().enumerate() {
        place.write("Cargo.toml", text);
        let expected = Json::read(&place.run(&["lint", "--format", "json", "Cargo.toml"]).output);
        let expected = expected.list().iter();
        let expected: Vec<_> = expected
            .map(|finding| (finding.get("rule").plain(), finding.get("line").number()))
            .collect();
        let uri = format!("file:///{number}/Cargo.toml");
        editor.open(&uri, "toml", text);
        let found = editor.findings(&uri).into_iter();
        let found: Vec<_> = found
            .map(|finding| (finding.code, i64::try_from(finding.line).unwrap() + 1))
            .collect();
        assert_eq!(found, expected, "{text:?}");
        for (line, content) in text.lines().enumerate() {
            assert!(editor.actions(&uri, (line, 0), (line, 0), None).is_empty(), "{text:?}");
            for character in 0..=content.encode_utf16().count() {
                let position = json!({"line": line, "character": character});
                let params = json!({"textDocument": {"uri": (uri.as_str())}, "position": position});
                let offers = editor.request("textDocument/completion", params.clone());
                assert!(offers.get("result").list().is_empty(), "{text:?}");
                let about = editor.request("textDocument/hover", params);
                assert!(about.get("result").is_null(), "{text:?}");
            }
        }
    }
    // the language counts for a file with another name
    editor.open("file:///Cargo.lock", "toml", "[[package]]\nname = \"a\"\n");
    assert!(editor.findings("file:///Cargo.lock").is_empty());
    let mut rename = |place: (usize, usize), name: &str| {
        let position = json!({"line": (place.0), "character": (place.1)});
        let params = json!({"textDocument": {"uri": "file:///0/Cargo.toml"}, "position": (position.clone())});
        let key = editor.request("textDocument/prepareRename", params);
        let params = json!({"textDocument": {"uri": "file:///0/Cargo.toml"}, "position": position, "newName": name});
        let answer = editor.request("textDocument/rename", params);
        (key.get("result.placeholder").plain(), editor.renamed(&answer))
    };
    let renamed = cargo.replace("s.log]", "s.\"the log\"]");
    assert_eq!(rename((4, 15), "the log"), ("log".to_string(), renamed));
    let renamed = cargo.replace("[dependencies", "[dev-dependencies");
    assert_eq!(
        rename((4, 13), "dev-dependencies"),
        ("dependencies".to_string(), renamed)
    );
    let renamed = cargo.replace("version = \"1\"", "path = \"1\"");
    assert_eq!(rename((5, 7), "path"), ("version".to_string(), renamed));
    assert!(
        editor.told()[0].contains("log is also at features.all[0]"),
        "{:?}",
        editor.told()
    );
    bye(editor);
}

#[test]
fn other_languages_have_their_findings_and_no_answer_shows_a_value() {
    let place = Workplace::new(&[]);
    let mut editor = start(&[]);
    for (name, text) in [
        (".env", "PORT=80\nKEY=hunter2\nKEY=hunter3\nhunter4 hunter5\n"),
        ("app.ini", "[server]\nport = 80\nport = 81\n"),
        (".npmrc", "//registry.npmjs.org/:_authToken=hunter2\n"),
        ("main.tf", "a = \"hunter2\"\na = 1.10\nb = 1 +\n"),
        ("x.tfvars", "version = 1.10\nkey = \"hunter2\n"),
        ("one.tf", "a {\n  version = 1.10\n}\n"),
        // YAML with such a name
        ("web.env", "port:\n  - no\n"),
    ] {
        place.write(name, text);
        let expected = Json::read(&place.run(&["lint", "--format", "json", name]).output);
        let expected = expected.list().iter();
        let expected: Vec<_> = expected
            .map(|finding| (finding.get("rule").plain(), finding.get("line").number()))
            .collect();
        let uri = format!("file:///{name}");
        editor.open(&uri, "plaintext", text);
        let found = editor.findings(&uri);
        assert!(!format!("{found:?}").contains("hunter"), "{found:?}");
        let found = found.into_iter();
        let mut found: Vec<_> = found
            .map(|finding| (finding.code, i64::try_from(finding.line).unwrap() + 1))
            .collect();
        // errors come first there
        found.sort_by_key(|(_, line)| *line);
        assert_eq!(found, expected, "{text:?}");
        for (line, content) in text.lines().enumerate() {
            assert!(editor.actions(&uri, (line, 0), (line, 0), None).is_empty(), "{text:?}");
            for character in 0..=content.len() {
                let position = json!({"line": line, "character": character});
                let params = json!({"textDocument": {"uri": (uri.as_str())}, "position": position});
                let offers = editor.request("textDocument/completion", params.clone());
                assert!(offers.get("result").list().is_empty(), "{text:?}");
                let about = editor.request("textDocument/hover", params);
                assert!(about.get("result").is_null(), "{text:?}");
            }
        }
    }
    // no command gives a name of HCL another one
    let params = json!({"textDocument": {"uri": "file:///one.tf"}, "position": {"line": 1, "character": 3}});
    let key = editor.request("textDocument/prepareRename", params);
    assert!(key.get("result").is_null());
    let params = json!({"textDocument": {"uri": "file:///app.ini"}, "position": {"line": 1, "character": 2}, "newName": "ports"});
    let answer = editor.request("textDocument/rename", params);
    assert_eq!(editor.renamed(&answer), "[server]\nports = 80\nport = 81\n");
    bye(editor);
}
