//! A language server: it gets the text of an editor and answers with the findings of `ymlio lint`.

mod actions;
mod message;
#[cfg(any(test, fuzzing))]
mod wild;

use crate::failure::Answer;
use actions::{Offer, offers};
use message::{Field, Incoming, Places, parse, read};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, channel};
use ymlio_core::json::string;
use ymlio_core::lint::{Finding, Report, Rule, lint_all};
use ymlio_core::{Place, Problem};

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const UNKNOWN_METHOD: i32 = -32601;
const NO_ANSWER: i32 = -32603;
const NOT_STARTED: i32 = -32002;

/// Answers until the editor says goodbye or closes the pipe.
pub(crate) fn serve(ignored: Vec<Rule>) -> Answer {
    hide_the_words_of_panics();
    let (sender, messages) = channel();
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        while let Ok(incoming) = read(&mut input) {
            let is_end = matches!(incoming, Incoming::End);
            if sender.send(incoming).is_err() || is_end {
                return;
            }
        }
    });
    let send = |message: &str| {
        let mut output = std::io::stdout().lock();
        let frame = format!("Content-Length: {}\r\n\r\n{message}", message.len());
        output.write_all(frame.as_bytes()).and_then(|()| output.flush()).is_ok()
    };
    Server::new(ignored).run(&messages, send)
}

/// They could have a part of the file in them, and many editors write standard error into a log.
fn hide_the_words_of_panics() {
    std::panic::set_hook(Box::new(|panic| {
        let place = panic.location().map(ToString::to_string).unwrap_or_default();
        eprintln!("a mistake in ymlio at {place}, please report it");
    }));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    New,
    Running,
    /// After `shutdown`, only `exit` is left.
    Closing,
}

type Check = fn(&[u8], &[Rule]) -> Report;

struct OpenText {
    version: i64,
    text: String,
    /// What an editor asks for again at every move of the cursor.
    report: Option<Report>,
    repairs: Option<Vec<Offer>>,
}

/// One input of the fuzz target: texts with a line of four equal signs between them.
#[cfg(fuzzing)]
pub fn play(input: &[u8]) {
    wild::play_input(input);
}

struct Server {
    ignored: Vec<Rule>,
    check: Check,
    state: State,
    /// True if the editor can apply an edit that is only for one version of a text.
    takes_edits: bool,
    /// `None` if the newest text is not known.
    texts: BTreeMap<String, Option<OpenText>>,
    /// The open texts that were not checked yet, in the order of their changes.
    unchecked: Vec<String>,
}

impl Server {
    fn new(ignored: Vec<Rule>) -> Server {
        Server {
            ignored,
            check: lint_all,
            state: State::New,
            takes_edits: false,
            texts: BTreeMap::new(),
            unchecked: Vec::new(),
        }
    }

    fn run(mut self, messages: &Receiver<Incoming>, mut send: impl FnMut(&str) -> bool) -> Answer {
        loop {
            // a text is only checked when no newer one can be waiting
            let incoming = match messages.try_recv() {
                Ok(incoming) => incoming,
                Err(_) if self.unchecked.is_empty() => match messages.recv() {
                    Ok(incoming) => incoming,
                    Err(_) => return Answer::Different,
                },
                Err(_) => {
                    let uri = self.unchecked.remove(0);
                    let findings = catch_unwind(AssertUnwindSafe(|| self.findings(&uri)));
                    // the old findings would be at wrong places
                    let findings = findings.unwrap_or_else(|_| Some(published(&uri, None, &[])));
                    if findings.is_some_and(|findings| !send(&findings)) {
                        return Answer::Different;
                    }
                    continue;
                }
            };
            let content = match incoming {
                Incoming::Message(content) => content,
                Incoming::Unusable => continue,
                Incoming::End => return Answer::Different,
            };
            let text = std::str::from_utf8(&content).ok();
            let Some(tree) = text.and_then(parse) else {
                if !send(&failure("null", PARSE_ERROR, "this message is no JSON object")) {
                    return Answer::Different;
                }
                continue;
            };
            let Some(message) = Field::of(&tree) else { continue };
            let method = message.get("method").and_then(Field::text).unwrap_or_default();
            if method == "exit" {
                let is_closed = self.state == State::Closing;
                return if is_closed { Answer::Fine } else { Answer::Different };
            }
            let id = message.get("id").map(Field::raw);
            let done = catch_unwind(AssertUnwindSafe(|| match id {
                Some(id) if !method.is_empty() => vec![self.answer(id, &method, message)],
                // the answer to a question that was never asked
                Some(_) => Vec::new(),
                None => self.notice(&method, message),
            }));
            let answers = done.unwrap_or_else(|_| {
                let failed = |id| failure(id, NO_ANSWER, "this did not work because of a mistake in ymlio");
                id.map(failed).into_iter().collect()
            });
            if !answers.iter().all(|answer| send(answer)) {
                return Answer::Different;
            }
        }
    }

    fn answer(&mut self, id: &str, method: &str, message: Field) -> String {
        match (self.state, method) {
            (State::New, "initialize") => {
                self.state = State::Running;
                let version = string(env!("CARGO_PKG_VERSION"));
                let can = |name| message.get(&format!("params.capabilities.{name}"));
                self.takes_edits = can("workspace.workspaceEdit.documentChanges").is_some_and(Field::is_true)
                    && can("textDocument.codeAction.codeActionLiteralSupport").is_some();
                let actions = if self.takes_edits {
                    r#","codeActionProvider":{"codeActionKinds":["quickfix"]}"#
                } else {
                    ""
                };
                let abilities = format!(r#"{{"textDocumentSync":{{"openClose":true,"change":1}}{actions}}}"#);
                let server = format!(r#"{{"name":"ymlio","version":{version}}}"#);
                success(id, &format!(r#"{{"capabilities":{abilities},"serverInfo":{server}}}"#))
            }
            (State::New, _) => failure(id, NOT_STARTED, "initialize comes first"),
            (State::Running, "shutdown") => {
                self.state = State::Closing;
                self.unchecked.clear();
                success(id, "null")
            }
            (State::Running, "textDocument/codeAction") => {
                let actions = self.actions(message).unwrap_or_default();
                success(id, &format!("[{}]", actions.join(",")))
            }
            (State::Closing, _) | (_, "initialize") => failure(id, INVALID_REQUEST, "this comes at the wrong time"),
            _ => failure(id, UNKNOWN_METHOD, "ymlio does not know this method"),
        }
    }

    /// Returns what the editor has to know at once.
    fn notice(&mut self, method: &str, message: Field) -> Vec<String> {
        let document = message.get("params.textDocument");
        let get = |name| document.and_then(|document| document.get(name));
        let Some(uri) = get("uri").and_then(Field::text) else {
            return Vec::new();
        };
        if self.state != State::Running {
            return Vec::new();
        }
        let version = get("version").and_then(Field::number);
        let text = match method {
            "textDocument/didOpen" => get("text").and_then(Field::text),
            "textDocument/didChange" if self.texts.contains_key(&uri) => whole_text(message),
            "textDocument/didClose" => None,
            _ => return Vec::new(),
        };
        self.unchecked.retain(|other| *other != uri);
        if let Some((text, version)) = text.zip(version) {
            let (report, repairs) = (None, None);
            let open = OpenText {
                version,
                text,
                report,
                repairs,
            };
            self.texts.insert(uri.clone(), Some(open));
            self.unchecked.push(uri);
            return Vec::new();
        }
        // without the newest text, every finding could be at a wrong place
        let findings = published(&uri, None, &[]);
        if method == "textDocument/didClose" {
            self.texts.remove(&uri);
        } else {
            self.texts.insert(uri, None);
        }
        vec![findings]
    }

    fn findings(&mut self, uri: &str) -> Option<String> {
        let open = self.texts.get_mut(uri)?.as_mut()?;
        let places = Places::new(&open.text);
        let report = open
            .report
            .get_or_insert_with(|| (self.check)(open.text.as_bytes(), &self.ignored));
        Some(published(uri, Some(open.version), &shown(report, &places)))
    }

    /// The offers for the first selected line. `None` if there can be none.
    fn actions(&mut self, message: Field) -> Option<Vec<String>> {
        // some editors apply what they get while saving, and nobody has looked at it then
        let is_wanted = |kind: Field| kind.text().is_some_and(|kind| kind.is_empty() || kind == "quickfix");
        let only = message.get("params.context.only").map(Field::items);
        if !self.takes_edits || only.is_some_and(|kinds| !kinds.into_iter().any(is_wanted)) {
            return None;
        }
        let uri = message.get("params.textDocument.uri")?.text()?;
        let line = message.get("params.range.start.line")?.number()?;
        let open = self.texts.get_mut(&uri)?.as_mut()?;
        // some editors do not count a \r alone as the end of a line, so the edit would land somewhere else
        if has_lone_return(&open.text) {
            return None;
        }
        let text = &open.text;
        let report = open
            .report
            .get_or_insert_with(|| (self.check)(text.as_bytes(), &self.ignored));
        let findings = &report.findings;
        let is_here = |finding: &&Finding| i64::try_from(finding.place.line).is_ok_and(|here| here == line + 1);
        let here: Vec<&Finding> = findings.iter().filter(is_here).collect();
        let offers = offers(text, &here, &mut open.repairs, !uri.ends_with(".json"));
        let places = Places::new(text);
        let action = |offer: &Offer| offer.action(&uri, open.version, text, &places);
        Some(offers.iter().map(action).collect())
    }
}

fn has_lone_return(text: &str) -> bool {
    let mut after = text.split('\r').skip(1);
    after.any(|rest| !rest.starts_with('\n'))
}

/// The new text of a change. `None` if the change is only about a part.
fn whole_text(message: Field) -> Option<String> {
    let changes = message.get("params.contentChanges")?.items();
    let last = changes.last().filter(|last| last.get("range").is_none())?;
    last.get("text")?.text()
}

fn success(id: &str, result: &str) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#)
}

fn failure(id: &str, code: i32, message: &str) -> String {
    let message = string(message);
    format!(r#"{{"jsonrpc":"2.0","id":{id},"error":{{"code":{code},"message":{message}}}}}"#)
}

fn published(uri: &str, version: Option<i64>, findings: &[String]) -> String {
    let version = version
        .map(|version| format!(r#""version":{version},"#))
        .unwrap_or_default();
    let (uri, findings) = (string(uri), findings.join(","));
    let params = format!(r#"{{"uri":{uri},{version}"diagnostics":[{findings}]}}"#);
    format!(r#"{{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{params}}}"#)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Severity {
    Error = 1,
    Warning = 2,
    Information = 3,
    Hint = 4,
}

/// An editor gets all of them again after each change, and 100,000 are 28 MB.
const MOST_FINDINGS: usize = 1000;

/// If there are too many, the errors come first and a note names the number.
fn shown(report: &Report, places: &Places) -> Vec<String> {
    let mut found = Vec::new();
    if let Some(place) = report.template {
        let message = "This is a template and not checked, because this line only becomes YAML when the template runs.";
        found.push(diagnostic(places, (place, place), Severity::Hint, None, message));
    }
    let count = report.wrong_comments.len() + report.findings.len() + report.notes.len();
    if count > MOST_FINDINGS {
        let message = format!(
            "There are {count} findings, and only {MOST_FINDINGS} of them are shown here. 'ymlio lint' lists all."
        );
        found.push(diagnostic(
            places,
            (START, START),
            Severity::Information,
            None,
            &message,
        ));
    }
    let comments = report
        .wrong_comments
        .iter()
        .map(|problem| wrong_comment(problem, places));
    let with_severity = |wanted: Severity| {
        let severity = |finding: &Finding| {
            if finding.rule.is_error() {
                Severity::Error
            } else {
                Severity::Warning
            }
        };
        let findings = report
            .findings
            .iter()
            .filter(move |finding| severity(finding) == wanted);
        findings.map(move |finding| {
            let message = format!("{} {}", finding.message, finding.fix);
            diagnostic(
                places,
                (finding.place, finding.end),
                wanted,
                Some(finding.rule),
                &message,
            )
        })
    };
    let notes = report.notes.iter().map(|note| {
        let place = note.place.unwrap_or(START);
        diagnostic(places, (place, place), Severity::Information, None, &note.message)
    });
    let findings = with_severity(Severity::Error).chain(with_severity(Severity::Warning));
    found.extend(comments.chain(findings).chain(notes).take(MOST_FINDINGS));
    found
}

/// A comment names a rule that does not exist.
fn wrong_comment(problem: &Problem, places: &Places) -> String {
    let place = problem.place.unwrap_or(START);
    let message = [problem.message.as_str(), &problem.hint].join(", ");
    let message = message.trim_end_matches(", ");
    diagnostic(places, (place, place), Severity::Error, None, message)
}

const START: Place = Place {
    offset: 0,
    line: 1,
    column: 1,
};

fn diagnostic(
    places: &Places,
    (start, end): (Place, Place),
    severity: Severity,
    rule: Option<Rule>,
    message: &str,
) -> String {
    let range = places.range(start.offset..end.offset);
    let code = rule.map(|rule| format!(r#""code":"{rule}","#)).unwrap_or_default();
    let (severity, message) = (severity as i32, string(message));
    format!(r#"{{"range":{range},"severity":{severity},{code}"source":"ymlio","message":{message}}}"#)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn broken(text: &[u8], _: &[Rule]) -> Report {
        panic!("{}", String::from_utf8_lossy(text))
    }

    /// What a server with this check answers after `initialize` and `didOpen`.
    fn answers(check: Check, more: &[&str]) -> (Answer, Vec<String>) {
        let messages = [
            r#"{"id":1,"method":"initialize","params":{"capabilities":{"workspace":{"workspaceEdit":{"documentChanges":true}},
                "textDocument":{"codeAction":{"codeActionLiteralSupport":{}}}}}}"#,
            r#"{"method":"textDocument/didOpen","params":{"textDocument":{"uri":"a","version":1,"text":"secret"}}}"#,
        ];
        let (sender, receiver) = channel();
        for message in messages.iter().chain(more) {
            sender.send(Incoming::Message(message.as_bytes().to_vec())).unwrap();
        }
        drop(sender);
        let mut sent = Vec::new();
        let server = Server {
            check,
            ..Server::new(Vec::new())
        };
        let answer = server.run(&receiver, |message| {
            sent.push(message.to_string());
            true
        });
        (answer, sent)
    }

    #[test]
    fn a_panic_ends_only_one_answer() {
        let (answer, sent) = answers(broken, &[]);
        assert_eq!((answer, sent.len()), (Answer::Different, 2), "{sent:?}");
        assert!(
            sent[1].ends_with(r#""params":{"uri":"a","diagnostics":[]}}"#),
            "{sent:?}"
        );
        let (answer, sent) = answers(
            broken,
            &[
                r#"{"id":2,"method":"textDocument/codeAction","params":{"textDocument":{"uri":"a"},"range":{"start":{"line":0}}}}"#,
                r#"{"id":3,"method":"shutdown"}"#,
                r#"{"method":"exit"}"#,
            ],
        );
        assert_eq!((answer, sent.len()), (Answer::Fine, 3), "{sent:?}");
        assert!(sent[1].contains(r#""id":2,"error":{"code":-32603"#), "{sent:?}");
        assert!(sent[2].contains(r#""id":3,"result":null"#), "{sent:?}");
    }

    #[test]
    fn a_text_is_checked_once() {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let check: Check = |text, ignored| {
            COUNT.fetch_add(1, Ordering::Relaxed);
            lint_all(text, ignored)
        };
        let question = r#"{"id":2,"method":"textDocument/codeAction","params":{"textDocument":{"uri":"a"},"range":{"start":{"line":0}}}}"#;
        let (_, sent) = answers(check, &[question, question]);
        assert_eq!((sent.len(), COUNT.load(Ordering::Relaxed)), (4, 1), "{sent:?}");
    }

    #[test]
    fn nothing_comes_after_the_goodbye() {
        let (_, sent) = answers(lint_all, &[r#"{"id":2,"method":"shutdown"}"#]);
        assert_eq!(sent.len(), 2, "{sent:?}");
    }

    #[test]
    fn the_words_of_a_panic_stay_inside() {
        let name = "server::tests::a_panic_in_a_program_of_its_own";
        let mut program = std::process::Command::new(std::env::current_exe().unwrap());
        let ran = program
            .args(["--exact", name, "--ignored", "--nocapture"])
            .output()
            .unwrap();
        let errors = String::from_utf8(ran.stderr).unwrap();
        assert!(errors.contains("a mistake in ymlio at crates"), "{errors}");
        assert!(!errors.contains("secret"), "{errors}");
    }

    #[test]
    #[ignore = "started by the test above"]
    fn a_panic_in_a_program_of_its_own() {
        hide_the_words_of_panics();
        assert!(catch_unwind(|| broken(b"secret", &[])).is_err());
    }
}
