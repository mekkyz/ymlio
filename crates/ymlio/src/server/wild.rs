//! Any texts in any order: every place lies in the text, and what is offered can be applied and helps.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::string_slice,
    clippy::panic,
    reason = "a broken promise has to stop the test"
)]

use super::message::{Field, parse};
use super::{Server, State};
use ymlio_core::json::string;
use ymlio_core::lint::{Finding, Rule, lint_all};
use ymlio_core::text::break_length;
use ymlio_core::{Json, parse_as};

const FILES: [(&str, Json); 6] = [
    ("file:///compose.yml", Json::Never),
    ("file:///t.json", Json::Expected),
    ("file:///tsconfig.json", Json::WithComments),
    ("file:///package.json", Json::Plain),
    ("file:///t.jsonl", Json::Lines),
    ("file:///t.toml", Json::Never),
];
/// Lines with a finding that are asked for offers.
const MOST_LINES: usize = 6;

/// Versions of a text, with a line of four equal signs between them.
pub(super) fn play_input(input: &[u8]) {
    for file in FILES {
        let mut server = Server::new(Vec::new());
        server.state = State::Running;
        server.abilities.takes_offers = true;
        let texts = std::str::from_utf8(input)
            .into_iter()
            .flat_map(|input| input.split("\n====\n"));
        for (version, text) in (1..).zip(texts) {
            play(&mut server, file, version, text);
        }
    }
}

fn play(server: &mut Server, (uri, json): (&str, Json), version: i64, text: &str) {
    let written = string(text);
    let (method, params) = if version == 1 {
        let document = format!(r#"{{"uri":"{uri}","languageId":"yaml","version":1,"text":{written}}}"#);
        ("textDocument/didOpen", format!(r#"{{"textDocument":{document}}}"#))
    } else {
        let document = format!(r#"{{"uri":"{uri}","version":{version}}}"#);
        let params = format!(r#"{{"textDocument":{document},"contentChanges":[{{"text":{written}}}]}}"#);
        ("textDocument/didChange", params)
    };
    let message = format!(r#"{{"params":{params}}}"#);
    let tree = parse(&message).expect("a message can be read");
    let answers = server.notice(method, Field::of(&tree).unwrap());
    assert!(answers.is_empty(), "{text:?}");
    let published = server.findings(uri).unwrap();
    let published = parse(&published).expect("the findings can be read");
    let published = Field::of(&published).unwrap();
    assert_eq!(published.get("params.version").unwrap().number(), Some(version));
    for finding in published.get("params.diagnostics").unwrap().items() {
        let (start, end) = range(text, finding.get("range").unwrap());
        assert!(start <= end, "{text:?}");
    }
    let report = lint_all(text.as_bytes(), json, &[]);
    for (line, content) in text.lines().enumerate().take(MOST_LINES) {
        for character in 0..content.len().min(30) {
            let place = format!(r#"{{"line":{line},"character":{character}}}"#);
            let question = format!(r#"{{"params":{{"textDocument":{{"uri":"{uri}"}},"position":{place}}}}}"#);
            let question = parse(&question).unwrap();
            if let Some(answer) = server.hover(Field::of(&question).unwrap()) {
                let answer = parse(&answer).expect("an answer can be read");
                let (start, end) = range(text, Field::of(&answer).unwrap().get("range").unwrap());
                assert!(start < end, "{text:?}");
            }
            let answer = server.answer("1", "textDocument/completion", Field::of(&question).unwrap());
            let answer = parse(&answer).expect("an answer can be read");
            for offer in Field::of(&answer)
                .unwrap()
                .get("result")
                .unwrap()
                .items()
                .into_iter()
                .take(3)
            {
                let (start, end) = range(text, offer.get("textEdit.range").unwrap());
                assert!(start <= end, "{text:?}");
            }
        }
    }
    let mut lines: Vec<_> = report.findings.iter().map(|finding| finding.place.line).collect();
    lines.dedup();
    for line in lines.into_iter().take(MOST_LINES) {
        let place = format!(r#"{{"line":{},"character":0}}"#, line - 1);
        let question = format!(
            r#"{{"params":{{"textDocument":{{"uri":"{uri}"}},"range":{{"start":{place},"end":{place}}},"context":{{}}}}}}"#
        );
        let question = parse(&question).unwrap();
        for action in server.actions(Field::of(&question).unwrap()).unwrap_or_default() {
            check((text, json), version, line, &report.findings, &action);
        }
    }
}

fn check((text, json): (&str, Json), version: i64, line: usize, findings: &[Finding], action: &str) {
    let action = parse(action).expect("an offer can be read");
    let action = Field::of(&action).unwrap();
    let title = action.get("title").unwrap().text().unwrap();
    let change = action.get("edit.documentChanges").unwrap().items()[0];
    assert_eq!(change.get("textDocument.version").unwrap().number(), Some(version));
    let edit = change.get("edits").unwrap().items()[0];
    let (start, end) = range(text, edit.get("range").unwrap());
    let new = edit.get("newText").unwrap().text().unwrap();
    let mut changed = text.to_string();
    changed.replace_range(start..end, &new);
    assert_ne!(changed, text, "{title}");
    let after = lint_all(changed.as_bytes(), json, &[]);
    if title.starts_with("Possible repair") {
        let is_broken = after.findings.iter().any(|finding| finding.rule == Rule::Syntax);
        assert!(!is_broken, "{title}: {text:?} {changed:?}");
        let comments = |text: &str| parse_as(text, json).comments().count();
        assert!(
            json == Json::Never || !parse_as(&changed, json).is_json() || comments(text) <= comments(&changed),
            "{title}: {text:?} {changed:?}"
        );
        return;
    }
    let on_line = |findings: &[Finding]| findings.iter().filter(|finding| finding.place.line == line).count();
    if title.starts_with("Allow ") {
        let gone = findings.len() - after.findings.len();
        assert!(
            gone > 0 && on_line(&after.findings) + gone == on_line(findings),
            "{title}: {text:?}"
        );
        assert!(
            new.contains("ymlio") || new.starts_with(','),
            "{title}: {text:?} {changed:?}"
        );
        return;
    }
    let is_about_a_character = title.contains("the invisible character U+");
    let first_error = |findings: &[Finding]| {
        let is_error = |finding: &&Finding| finding.rule == Rule::Syntax || finding.message.starts_with("The control");
        findings.iter().find(is_error).map(|finding| finding.place.offset)
    };
    if is_about_a_character && let Some(first) = first_error(findings) {
        let is_further = first_error(&after.findings).is_none_or(|at| at + 4 > first);
        assert!(is_further, "{title}: {text:?} {changed:?}");
        return;
    }
    let errors = |findings: &[Finding]| findings.iter().filter(|finding| finding.rule.is_error()).count();
    assert!(
        errors(&after.findings) <= errors(findings),
        "{title}: {text:?} {changed:?}"
    );
    let is_as_said = if title.contains(" in quotes") {
        new.contains(['"', '\''])
    } else if is_about_a_character {
        changed.len() < text.len()
    } else if title.starts_with("Delete the comma") {
        new.is_empty()
    } else {
        title.starts_with("Write true ") || title.starts_with("Write false ")
    };
    assert!(is_as_said, "{title}: {text:?} {changed:?}");
    // the finding that is gone is the only difference
    assert_eq!(
        after.findings.len() + 1,
        findings.len(),
        "{title}: {text:?} {changed:?}"
    );
    assert_eq!(on_line(&after.findings) + 1, on_line(findings), "{title}: {text:?}");
    let other_lines = |text: &str| -> Vec<String> {
        let lines = text.lines().enumerate();
        lines
            .filter(|(number, _)| number + 1 != line)
            .map(|(_, line)| line.to_string())
            .collect()
    };
    if !title.contains(" lines change") {
        assert_eq!(other_lines(&changed), other_lines(text), "{title}");
    }
}

fn range(text: &str, range: Field) -> (usize, usize) {
    let place = |name: &str| {
        let number =
            |part: &str| usize::try_from(range.get(&format!("{name}.{part}")).unwrap().number().unwrap()).unwrap();
        offset(text, number("line"), number("character"))
    };
    (place("start"), place("end"))
}

/// As an editor finds the place. Fails outside of the text and inside of a letter.
fn offset(text: &str, line: usize, character: usize) -> usize {
    let (mut start, mut at) = (0, 0);
    for _ in 0..line {
        while break_length(text.as_bytes(), at) == 0 {
            assert!(at < text.len(), "there is no line {line} in {text:?}");
            at += 1;
        }
        at += break_length(text.as_bytes(), at);
        start = at;
    }
    let mut units = 0;
    let mut letters = text[start..].chars();
    let mut end = start;
    while units < character {
        let letter = letters.next().filter(|letter| !matches!(letter, '\n' | '\r'));
        let letter = letter.unwrap_or_else(|| panic!("line {line} has no character {character} in {text:?}"));
        units += letter.len_utf16();
        end += letter.len_utf8();
    }
    assert_eq!(units, character, "inside of a letter: {text:?}");
    end
}

#[cfg(test)]
mod tests {
    use super::play_input;
    use std::path::Path;

    /// The texts that once broke the library or the server.
    #[test]
    fn offers_help_in_every_difficult_text() {
        let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/found/server");
        let mut folders = vec![tests, Path::new(env!("CARGO_MANIFEST_DIR")).join("../ymlio-core/tests")];
        let mut count = 0;
        while let Some(folder) = folders.pop() {
            for file in std::fs::read_dir(folder).unwrap() {
                let path = file.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let content = std::fs::read(&path).unwrap();
                if content.len() < 20_000 && path.extension().is_none_or(|end| end != "rs") {
                    println!("{}", path.display());
                    play_input(&content);
                    count += 1;
                }
            }
        }
        assert!(count > 50, "{count}");
    }

    #[test]
    fn offers_help_in_small_texts() {
        for text in [
            "a: no\n",
            "a: \u{202e}*\u{200b}x\nb:\n  no\n",
            "a: \u{200b}# x\nb: [x, \u{200b}]\nc: \u{200b}|\n",
            "a: no",
            "\u{feff}a: no\r\nb: [on, \u{1f389}, 3.10]\r\n",
            "a: {b: no, c: {{ x }}, d: 010}\n---\ne: 1e3 # \u{e4}\n",
            "- no\n- - off\n  - 22:22\n",
            "a: 'x\nb: no\n====\na: 'x'\nb: no\n====\n",
            "a:\n  b\n  c: 1\r\n",
            "- &x no\n- *x\n",
            "on: no\n",
            "a: no # ymlio: ignore lost-zero\nb: \"no # ymlio: ignore lost-zero\"\n",
            "a: [no, 3.10, no] # why  \nb: no\n  or\nc: {d: no,\n  e: no}\n",
            "--- no\n--- !x\na: 1\na: no\n",
            "a: |\n  x\u{200b}\n#\u{202e}\nb: 'no' #no\n",
            "a: no\rb: 1\r",
            "? no\n: off\n",
            "a: !!str no\nb: !x 3.10\n",
            "{\"a\": no}\n",
            "a: #fff\nb: [*.x.y, *x]\n- x: *y\n",
            "a: #fff # why\nb: #ffff\n<<: 1\n",
            "b: [*.x.y, *x]\nc: {<<: *y, d: *'z}\n*z : 1\n",
            "a: \u{a0}x\u{a0}y\u{a0}\nb\u{200b}: \u{200b}no\u{200b}\n",
            "a: \"\u{7}\u{7}\"\nb: \"\u{7}\"\nc: no\n",
            "a:\n\u{a0}\u{a0}b: 1\n",
            "a: \u{1f468}\u{200d}\u{1f469}x\u{200d}\n",
            "a: |\n  x\u{200b}\n  y\u{200b}\n",
            "{\n  // why\n  \"a\": 1,\n  \"b\": [1, 2,], /* no */\n}\n",
            "{\n  \"a\": 1\n  \"b\": \"http://x\" // no\n}\n",
            "{\"a\": \"x // y, \"b\": 12345678901234567890, \"a\": \"\u{200b}\"}\n",
            "{\"a\": 1 /* x, \"b\": 2}\n",
            "[a]\nb = 1.10\nb = \"\u{200b}\u{1f389}\" # x\r\n[a.\"\u{e4}\"]\nc = [no\n",
            "{\"a\": 1}\n{\"a\": 1,}\n{\"a\": 'x'}\n",
        ] {
            play_input(text.as_bytes());
        }
    }
}
