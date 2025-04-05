//! `ymlio lsp`, seen by a small editor that shares no code with ymlio.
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
    let mut editor = Editor::start(env!("CARGO_BIN_EXE_ymlio"), &arguments);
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
    "# ymlio: ignore boolean-word\na: no\nb: 3.10\n",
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
            assert_eq!(found.source, "ymlio");
        }
    }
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
    assert_eq!(kinds("{{- if x }}\na: no\n{{- end }}\n"), kind(4, ""));
    let wrong = findings("a: 1\nb: no # ymlio: ignore nonsense\n");
    assert_eq!((wrong.len(), wrong[0].severity, wrong[0].line), (1, 1, 1));
    assert!(
        wrong[0].message.starts_with("there is no rule \"nonsense\""),
        "{}",
        wrong[0].message
    );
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
    place
        .run(&["lsp", "--ignore", "nonsense"])
        .says(2, &["there is no rule \"nonsense\""]);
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
    assert_eq!(code(&editor.request("textDocument/hover", json!({}))), -32601);
    editor.notify("$/setTrace", json!({"value": "off"}));
    editor.open(URI, "yaml", "a: no\n");
    assert_eq!(editor.findings(URI).len(), 1);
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
fn requests_at_the_wrong_time_get_an_error() {
    let mut editor = Editor::start(env!("CARGO_BIN_EXE_ymlio"), &["lsp"]);
    let code = |answer: Json| answer.get("error.code").number();
    assert_eq!(code(editor.request("shutdown", Json::Null)), -32002);
    let hello = editor.hello(usual_capabilities());
    assert_eq!(hello.get("serverInfo.name").text(), "ymlio");
    assert_eq!(code(editor.request("initialize", json!({"capabilities": {}}))), -32600);
    editor.shutdown();
    assert_eq!(code(editor.request("shutdown", Json::Null)), -32600);
    assert_eq!(editor.exit().0, Some(0));
}
