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
use super::schemas::Fit;
use super::{Server, State};
use confq_core::json::string;
use confq_core::lint::{AnyRule, Finding, lint_all};
use confq_core::text::break_length;
use confq_core::{Json, parse_as};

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
    let mut findings = of_lint(text, json);
    let open = server.texts.get(uri).unwrap().as_ref().unwrap();
    findings.extend(of_validate(open.fit.as_ref().unwrap()));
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
    findings.sort_by_key(|finding| finding.line);
    let mut lines: Vec<_> = findings.iter().map(|finding| finding.line).collect();
    lines.dedup();
    for line in lines.into_iter().take(MOST_LINES) {
        let place = format!(r#"{{"line":{},"character":0}}"#, line - 1);
        let question = format!(
            r#"{{"params":{{"textDocument":{{"uri":"{uri}"}},"range":{{"start":{place},"end":{place}}},"context":{{}}}}}}"#
        );
        let question = parse(&question).unwrap();
        for action in server.actions(Field::of(&question).unwrap()).unwrap_or_default() {
            let compare = |text: &str| of_validate(&server.schemas.check(uri, text, json)).collect();
            check((text, json), version, line, (&findings, &compare), &action);
        }
    }
}

/// A finding of lint or of validate.
struct Found {
    rule: &'static str,
    line: usize,
    offset: usize,
    is_of_lint: bool,
    is_error: bool,
    message: String,
}

/// What validate finds in another text.
type Compare<'c> = &'c dyn Fn(&str) -> Vec<Found>;

impl Found {
    fn of<Rule: AnyRule>(finding: &Finding<Rule>, is_of_lint: bool) -> Found {
        Found {
            rule: finding.rule.name(),
            line: finding.place.line,
            offset: finding.place.offset,
            is_of_lint,
            is_error: finding.rule.is_error(),
            message: finding.message.clone(),
        }
    }
}

fn of_lint(text: &str, json: Json) -> Vec<Found> {
    let findings = lint_all(text.as_bytes(), json, &[]).findings;
    findings.iter().map(|finding| Found::of(finding, true)).collect()
}

fn of_validate(fit: &Fit) -> impl Iterator<Item = Found> {
    fit.findings.iter().map(|finding| Found::of(finding, false))
}

fn check(
    (text, json): (&str, Json),
    version: i64,
    line: usize,
    (findings, compare): (&[Found], Compare),
    action: &str,
) {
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
    let mut after = of_lint(&changed, json);
    if title.starts_with("Possible repair") {
        let is_broken = after.iter().any(|finding| finding.rule == "syntax");
        assert!(!is_broken, "{title}: {text:?} {changed:?}");
        let comments = |text: &str| parse_as(text, json).comments().count();
        assert!(
            json == Json::Never || !parse_as(&changed, json).is_json() || comments(text) <= comments(&changed),
            "{title}: {text:?} {changed:?}"
        );
        return;
    }
    let solved = action.get("diagnostics").unwrap().items();
    let rule = solved.first().and_then(|solved| solved.get("code")?.text()).unwrap();
    let is_of_lint = findings
        .iter()
        .any(|finding| finding.rule == rule && finding.is_of_lint);
    if !is_of_lint {
        after.extend(compare(&changed));
    }
    let lint = |findings: &[Found]| findings.iter().filter(|finding| finding.is_of_lint).count();
    let is_about_keys = ["Add ", "Move "].iter().any(|start| title.starts_with(start)) || title.contains(", so ");
    if is_about_keys && !is_of_lint {
        // an empty value has a finding of its own
        let is_read = parse_as(&changed, json).problems().is_empty();
        assert!(
            is_read && lint(&after) <= lint(findings),
            "{title}: {text:?} {changed:?}"
        );
        return;
    }
    if title.starts_with("Write ") && !is_of_lint {
        // the right name can lead to more findings, because its value is compared now
        let (at, _) = range(text, solved[0].get("range").unwrap());
        let is_same = |finding: &Found| finding.rule == rule && finding.offset == at;
        assert!(
            findings.iter().any(is_same) && !after.iter().any(is_same),
            "{title}: {text:?} {changed:?}"
        );
        assert!(lint(&after) <= lint(findings), "{title}: {text:?} {changed:?}");
        return;
    }
    let (findings, after): (Vec<&Found>, Vec<&Found>) = {
        // another value can fit its schema or not
        let same = |finding: &&Found| finding.is_of_lint == is_of_lint;
        (
            findings.iter().filter(same).collect(),
            after.iter().filter(same).collect(),
        )
    };
    let on_line = |findings: &[&Found]| findings.iter().filter(|finding| finding.line == line).count();
    if title.starts_with("Allow ") {
        let gone = findings.len() - after.len();
        let is_in_a_text = title.contains(" in this text ");
        assert!(
            gone > 0 && (is_in_a_text || on_line(&after) + gone == on_line(&findings)),
            "{title}: {text:?}"
        );
        assert!(
            new.contains("confq") || new.starts_with(','),
            "{title}: {text:?} {changed:?}"
        );
        return;
    }
    let is_about_a_character = title.contains("the invisible character U+");
    let was_broken = findings.iter().any(|finding| {
        // lint can name the character in place of the error
        let is_reason = finding.message.contains("can be the reason for the error");
        finding.rule == "syntax" || is_reason || finding.message.starts_with("The control")
    });
    if is_about_a_character && was_broken {
        // the file could not be read before, so all other findings can be new
        assert!(changed.len() <= text.len(), "{title}: {text:?} {changed:?}");
        return;
    }
    let errors = |findings: &[&Found]| findings.iter().filter(|finding| finding.is_error).count();
    assert!(errors(&after) <= errors(&findings), "{title}: {text:?} {changed:?}");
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
    assert_eq!(after.len() + 1, findings.len(), "{title}: {text:?} {changed:?}");
    assert_eq!(on_line(&after) + 1, on_line(&findings), "{title}: {text:?}");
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
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Each text has a server of its own, so they need not wait for each other.
    fn play_all<Text: Sync>(texts: &[Text], play: impl Fn(&Text) + Sync) {
        let next = AtomicUsize::new(0);
        let work = || {
            while let Some(text) = texts.get(next.fetch_add(1, Ordering::Relaxed)) {
                play(text);
            }
        };
        std::thread::scope(|scope| (0..4).for_each(|_| drop(scope.spawn(work))));
    }

    /// The texts that once broke the library or the server.
    #[test]
    fn offers_help_in_every_difficult_text() {
        let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/found/server");
        let mut folders = vec![tests, Path::new(env!("CARGO_MANIFEST_DIR")).join("../confq-core/tests")];
        let mut texts = Vec::new();
        while let Some(folder) = folders.pop() {
            for file in std::fs::read_dir(folder).unwrap() {
                let path = file.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let content = std::fs::read(&path).unwrap();
                if content.len() < 20_000 && path.extension().is_none_or(|end| end != "rs") {
                    texts.push((path, content));
                }
            }
        }
        play_all(&texts, |(path, content)| {
            println!("{}", path.display());
            play_input(content);
        });
        let count = texts.len();
        assert!(count > 50, "{count}");
    }

    #[test]
    fn offers_help_in_small_texts() {
        let texts = [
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
            "a: no # confq: ignore lost-zero\nb: \"no # confq: ignore lost-zero\"\n",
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
            "services:\n  web: {imgae: x, prots: [80], restart: alwyas, depends_on: [dbb]}\n  db: {image: no}\n",
            "services:\n  web:\n    'imgae' : x # why\n    image: y\n    depends_on:\n      dbb: {condition: service_healty}\n  db: {}\n",
            "services:\r\n  web:\r\n    volumes: [\"daat:/x\", 'daat:/y' , daat:/z]\r\nvolumes: {data: }\r\n",
            "apiVersion: v1\nkind: Pdo\nmetadata: {nmae: x} # confq: ignore lost-zero\n---\napiVesion: v1\nkind: Pod\nmetadata: {}\n",
            "apiVersion: apps/v1\nkind: Deployment\nspec:\n  ? replcias\n  : 1\n  \"tempalte\": &x {spce: 1}\n  z: *x\n",
            "{\"apiVersion\": \"v1\", \"kind\": \"Pod\", \"spce\": {\"containres\": []}, \"x\": 1}\n",
            "services:\n  web:\n    build:\n      context: .\n      restart: x\n      # why\n      tty: true\n  db:\n  image: |\n   y\n  ports: [\n80]\n",
            "services:\r\n  web:\r\n    build: {context: ., restart: no}\r\n    healthcheck:\r\n      restart: no\r\n\r\n      test: x\r\n",
            "on: push\njobs:\n  a:\n    steps:\n    - run: x\n      needs: b\n  b: {}\n",
            "apiVersion: v1\nkind: Pod\nmetadata: {name: x}\nspec: {containers: [{image: x}, {}]}\n",
            "a: \"x\n  \u{200b}\"\nb: >-\n  \u{200b}\n\n  \u{202e}\n- c\n",
            "- a\n  - b\u{200b}\n- c: x\n    y\u{200b}\n  d: 'z\n\n  \u{200b}'\n",
            "{{- if .Values.a }}\napiVersion: v1\nkind: Pod\nspce: {{ .Values.b }}\nspec: {restartPolicy: Alway}\n{{- end }}\n",
        ];
        play_all(&texts, |text| play_input(text.as_bytes()));
    }
}
