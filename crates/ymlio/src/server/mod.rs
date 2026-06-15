//! A language server: it gets the text of an editor and answers with the findings of `ymlio lint` and `ymlio validate`.

mod actions;
mod completion;
mod findings;
mod hover;
mod keys;
mod message;
mod rename;
mod schemas;
mod waiting;
#[cfg(any(test, fuzzing))]
mod wild;

use crate::failure::Answer;
use actions::{Found, Kept, closest};
use findings::{Abilities, Shown};
use message::{Field, Incoming, Places, parse, read, repaired};
pub(crate) use schemas::place_of;
use schemas::{Fit, Schemas};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;
use waiting::Waiting;
use ymlio_core::json::string;
use ymlio_core::lint::{Finding, Report, Rule, lint_all, lint_all_toml};
use ymlio_core::schema;
use ymlio_core::{Json, Tree, is_markdown_name, is_toml_name, reads_as_toml};

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const UNKNOWN_METHOD: i32 = -32601;
const NO_ANSWER: i32 = -32603;
const NOT_STARTED: i32 = -32002;
const REFUSED: i32 = -32803;

/// After a change, many editors ask for completion at once, and that should not have to wait for a check.
const PAUSE: Duration = Duration::from_millis(20);

/// Answers until the editor says goodbye or closes the pipe.
pub(crate) fn serve(ignored: Vec<Rule>, ignored_of_validate: Vec<schema::Rule>) -> Answer {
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
    let mut server = Server::new(ignored);
    server.schemas.ignored = ignored_of_validate;
    server.run(&messages, send)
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

/// How an open text is read.
#[derive(Clone, Copy, Default)]
struct Language {
    json: Json,
    /// Only findings and new names are for TOML, because everything else would write YAML.
    is_toml: bool,
}

/// A name for texts of TOML.
const TOML: &str = "open.toml";

type Check = fn(&[u8], Json, &[Rule]) -> Report;

struct OpenText {
    version: i64,
    text: String,
    /// What an editor asks for again at every move of the cursor.
    report: Option<Report>,
    fit: Option<Fit>,
    offers: Kept,
}

/// One input of the fuzz target: texts with a line of four equal signs between them.
#[cfg(fuzzing)]
pub fn play(input: &[u8]) {
    wild::play_input(input);
}

struct Server {
    ignored: Vec<Rule>,
    check: Check,
    schemas: Schemas,
    state: State,
    abilities: Abilities,
    /// `None` if the newest text is not known.
    texts: BTreeMap<String, Option<OpenText>>,
    languages: BTreeMap<String, Language>,
    /// The open texts that were not checked yet, in the order of their changes.
    unchecked: Vec<String>,
    /// What a person should know after an answer.
    notes: Vec<String>,
    /// How long a check waits for a question after a message.
    pause: Duration,
}

impl Server {
    fn new(ignored: Vec<Rule>) -> Server {
        Server {
            ignored,
            check: lint_all,
            schemas: Schemas::default(),
            state: State::New,
            abilities: Abilities::default(),
            texts: BTreeMap::new(),
            languages: BTreeMap::new(),
            unchecked: Vec::new(),
            notes: Vec::new(),
            pause: PAUSE,
        }
    }

    fn run(mut self, messages: &Receiver<Incoming>, mut send: impl FnMut(&str) -> bool) -> Answer {
        let mut waiting = Waiting::new(messages);
        let mut pause = Duration::ZERO;
        loop {
            // a text is only checked when no newer one can be waiting
            let incoming = match waiting.next(Some(pause)) {
                Some(incoming) => incoming,
                None if self.unchecked.is_empty() => match waiting.next(None) {
                    Some(incoming) => incoming,
                    None => return Answer::Different,
                },
                None => {
                    pause = Duration::ZERO;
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
            pause = self.pause;
            let content = match incoming {
                Incoming::Message(content) => content,
                Incoming::Unusable => continue,
                Incoming::End => return Answer::Different,
            };
            let text = std::str::from_utf8(&content).ok();
            let Some(tree) = text.and_then(parse) else {
                let answer = failure("null", PARSE_ERROR, "this message is no JSON object");
                let answers = [Some(answer), self.lost(&repaired(&content))];
                if !answers.iter().flatten().all(|answer| send(answer)) {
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
                Some(id) if !method.is_empty() => {
                    let answer = self.answer(id, &method, message);
                    let notes = std::mem::take(&mut self.notes);
                    [answer]
                        .into_iter()
                        .chain(notes.iter().map(|note| told(note)))
                        .collect()
                }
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
                self.abilities = Abilities::of(message);
                self.schemas.open_folders(message);
                let actions = if self.abilities.takes_offers {
                    r#","codeActionProvider":{"codeActionKinds":["quickfix"]}"#
                } else {
                    ""
                };
                let rename = match self.abilities {
                    Abilities { takes_edits: false, .. } => "",
                    Abilities { asks_first: true, .. } => r#","renameProvider":{"prepareProvider":true}"#,
                    _ => r#","renameProvider":true"#,
                };
                let folders = if self.abilities.has_folders {
                    r#","workspace":{"workspaceFolders":{"supported":true,"changeNotifications":true}}"#
                } else {
                    ""
                };
                let completion = r#""completionProvider":{"triggerCharacters":[" "]}"#;
                let sync = r#""textDocumentSync":{"openClose":true,"change":1}"#;
                let abilities = format!(r#"{{{sync},"hoverProvider":true,{completion}{actions}{rename}{folders}}}"#);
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
            (State::Running, "textDocument/completion") => {
                let typed = message.get("params.context.triggerCharacter").and_then(Field::text);
                let is_after_blank = typed.is_some_and(|typed| typed == " ");
                let offers = self.with_place(message, |shown, _, at| {
                    completion::offers(shown, at, is_after_blank, &self.schemas)
                });
                success(id, &format!("[{}]", offers.unwrap_or_default().join(",")))
            }
            (State::Running, "textDocument/hover") => success(id, &self.hover(message).unwrap_or("null".into())),
            (State::Running, "textDocument/prepareRename") => {
                let key = self
                    .with_place(message, |shown, _, at| rename::prepare(shown, at))
                    .flatten();
                success(id, &key.unwrap_or("null".into()))
            }
            (State::Running, "textDocument/rename") => {
                let name = message.get("params.newName").and_then(Field::text).unwrap_or_default();
                let renamed = self.with_place(message, |shown, version, at| rename::rename(shown, version, at, &name));
                match renamed.unwrap_or_else(|| Err("ymlio does not know the text at this place".into())) {
                    Ok((edit, notes)) => {
                        self.notes = notes;
                        success(id, &edit)
                    }
                    Err(reason) => failure(id, REFUSED, &reason),
                }
            }
            (State::Closing, _) | (_, "initialize") => failure(id, INVALID_REQUEST, "this comes at the wrong time"),
            _ => failure(id, UNKNOWN_METHOD, "ymlio does not know this method"),
        }
    }

    fn remember_language(&mut self, uri: &str, language: Option<Field>) {
        let language = language.and_then(Field::text).unwrap_or_default();
        let json = json_of(uri, &language);
        let is_toml = is_toml_name(uri) || language == "toml" && !json.is_named();
        self.languages.insert(uri.to_string(), Language { json, is_toml });
    }

    fn language_of(&self, uri: &str) -> Language {
        self.languages.get(uri).copied().unwrap_or_default()
    }

    /// Forgets a text if this was a change of it, because the old findings would be at wrong places.
    fn lost(&mut self, message: &str) -> Option<String> {
        let tree = parse(message)?;
        let message = Field::of(&tree)?;
        let uri = message.get("params.textDocument.uri")?.text()?;
        let is_new = message.get("method")?.text()? == "textDocument/didOpen";
        if message.get("id").is_some() || self.state != State::Running || !is_new && !self.texts.contains_key(&uri) {
            return None;
        }
        if is_page(&uri, message.get("params.textDocument.languageId")) {
            return None;
        }
        if is_new {
            self.remember_language(&uri, message.get("params.textDocument.languageId"));
        }
        self.unchecked.retain(|other| *other != uri);
        let findings = published(&uri, None, &[]);
        self.texts.insert(uri, None);
        Some(findings)
    }

    /// Returns what the editor has to know at once.
    fn notice(&mut self, method: &str, message: Field) -> Vec<String> {
        // Kate sends it without an id
        if method == "shutdown" && self.state == State::Running {
            self.state = State::Closing;
            self.unchecked.clear();
            return Vec::new();
        }
        if method == "workspace/didChangeWorkspaceFolders" && self.state == State::Running {
            self.schemas.change_folders(message);
            self.check_again();
            return Vec::new();
        }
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
        if method == "textDocument/didOpen" {
            if is_page(&uri, get("languageId")) {
                return Vec::new();
            }
            self.remember_language(&uri, get("languageId"));
        }
        self.unchecked.retain(|other| *other != uri);
        if let Some((text, version)) = text.zip(version) {
            let open = OpenText {
                version,
                text,
                report: None,
                fit: None,
                offers: Kept::default(),
            };
            self.texts.insert(uri.clone(), Some(open));
            self.unchecked.push(uri);
            return Vec::new();
        }
        // without the newest text, every finding could be at a wrong place
        let findings = published(&uri, None, &[]);
        if method == "textDocument/didClose" {
            self.texts.remove(&uri);
            self.languages.remove(&uri);
        } else {
            self.texts.insert(uri, None);
        }
        vec![findings]
    }

    /// Compares all open texts again, because other schemas can be read now.
    fn check_again(&mut self) {
        for (uri, open) in &mut self.texts {
            let Some(open) = open else { continue };
            open.fit = None;
            open.offers = Kept::default();
            if !self.unchecked.contains(uri) {
                self.unchecked.push(uri.clone());
            }
        }
    }

    fn findings(&mut self, uri: &str) -> Option<String> {
        let language = self.language_of(uri);
        let open = self.texts.get_mut(uri)?.as_mut()?;
        let places = Places::new(&open.text);
        let text = open.text.as_bytes();
        let report = open.report.get_or_insert_with(|| {
            if language.is_toml && reads_as_toml(TOML, &open.text) {
                lint_all_toml(text, &self.ignored)
            } else {
                (self.check)(text, language.json, &self.ignored)
            }
        });
        let fit = open.fit.get_or_insert_with(|| {
            if language.is_toml {
                Fit::default()
            } else {
                self.schemas.check(uri, &open.text, language.json)
            }
        });
        let shown = Shown::new(uri, (&open.text, language), &places, self.abilities);
        Some(published(uri, Some(open.version), &shown.all(report, fit)))
    }

    fn hover(&self, message: Field) -> Option<String> {
        self.with_place(message, |shown, _, at| {
            if shown.language.is_toml {
                return None;
            }
            let about = |tree: &Tree, value| self.schemas.about(shown.uri, tree, value);
            hover::hover(
                (shown.text, shown.language.json),
                shown.places,
                at,
                self.abilities.hover,
                about,
            )
        })?
    }

    /// What `find` says about the offset of the cursor in an open text and its version.
    fn with_place<T>(&self, message: Field, find: impl Fn(&Shown, i64, usize) -> T) -> Option<T> {
        let uri = message.get("params.textDocument.uri")?.text()?;
        let get = |name| usize::try_from(message.get(name)?.number()?).ok();
        let open = self
            .texts
            .get(&uri)?
            .as_ref()
            .filter(|open| !has_lone_return(&open.text))?;
        let places = Places::new(&open.text);
        let at = places.offset(get("params.position.line")?, get("params.position.character")?)?;
        let shown = Shown::new(&uri, (&open.text, self.language_of(&uri)), &places, self.abilities);
        Some(find(&shown, open.version, at))
    }

    /// The offers for the first selected line. `None` if there can be none.
    fn actions(&mut self, message: Field) -> Option<Vec<String>> {
        // some editors apply what they get while saving, and nobody has looked at it then
        let is_wanted = |kind: Field| kind.text().is_some_and(|kind| kind.is_empty() || kind == "quickfix");
        let only = message.get("params.context.only").map(Field::items);
        if !self.abilities.takes_offers || only.is_some_and(|kinds| !kinds.into_iter().any(is_wanted)) {
            return None;
        }
        let uri = message.get("params.textDocument.uri")?.text()?;
        let get = |name| usize::try_from(message.get(name)?.number()?).ok();
        let line = get("params.range.start.line")?;
        let character = get("params.range.start.character").unwrap_or_default();
        let language = self.language_of(&uri);
        let open = self.texts.get_mut(&uri)?.as_mut()?;
        // some editors do not count a \r alone as the end of a line, so the edit would land somewhere else
        if language.is_toml || has_lone_return(&open.text) {
            return None;
        }
        let text = &open.text;
        let report = open
            .report
            .get_or_insert_with(|| (self.check)(text.as_bytes(), language.json, &self.ignored));
        let fit = open.fit.get_or_insert_with(|| {
            if language.is_toml {
                Fit::default()
            } else {
                self.schemas.check(&uri, text, language.json)
            }
        });
        let of_lint = report.findings.iter().filter(|finding| finding.place.line - 1 == line);
        let of_lint: Vec<&Finding> = of_lint.collect();
        let of_validate = fit.findings.iter().filter(|finding| finding.place.line - 1 == line);
        let here = of_lint.iter().copied().map(Found::Lint);
        let here: Vec<Found> = here.chain(of_validate.map(Found::Schema)).collect();
        let places = Places::new(text);
        let closest = closest(text, &here, places.offset(line, character).unwrap_or_default());
        let shown = Shown::new(&uri, (text, language), &places, self.abilities).with_first_keys(&of_lint);
        let place = (line, open.version);
        Some(open.offers.offers(place, &here, &closest, (&shown, &self.schemas)))
    }
}

/// The text of a Markdown file would be broken YAML.
fn is_page(uri: &str, language: Option<Field>) -> bool {
    let language = language.and_then(Field::text).unwrap_or_default();
    is_markdown_name(uri) || matches!(language.as_str(), "markdown" | "mdx")
}

/// The name of a file says more than its language, because a `tsconfig.json` can have comments.
fn json_of(uri: &str, language: &str) -> Json {
    let named = Json::of_name(uri);
    match language {
        _ if named.is_named() && !(named == Json::Expected && language == "jsonc") => named,
        "jsonc" => Json::WithComments,
        "json5" => Json::Json5,
        "jsonl" | "ndjson" => Json::Lines,
        "json" => Json::Expected,
        _ => Json::Never,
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

/// The editor shows this to the person.
fn told(note: &str) -> String {
    let params = format!(r#"{{"type":3,"message":{}}}"#, string(&format!("ymlio: {note}")));
    format!(r#"{{"jsonrpc":"2.0","method":"window/showMessage","params":{params}}}"#)
}

fn published(uri: &str, version: Option<i64>, findings: &[String]) -> String {
    let version = version
        .map(|version| format!(r#""version":{version},"#))
        .unwrap_or_default();
    let (uri, findings) = (string(uri), findings.join(","));
    let params = format!(r#"{{"uri":{uri},{version}"diagnostics":[{findings}]}}"#);
    format!(r#"{{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{params}}}"#)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn broken(text: &[u8], _: Json, _: &[Rule]) -> Report {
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
        let check: Check = |text, json, ignored| {
            COUNT.fetch_add(1, Ordering::Relaxed);
            lint_all(text, json, ignored)
        };
        let question = r#"{"id":2,"method":"textDocument/codeAction","params":{"textDocument":{"uri":"a"},"range":{"start":{"line":0}}}}"#;
        let (_, sent) = answers(check, &[question, question]);
        assert_eq!((sent.len(), COUNT.load(Ordering::Relaxed)), (4, 1), "{sent:?}");
    }

    #[test]
    fn a_question_after_a_change_comes_before_the_check() {
        let (sender, receiver) = channel();
        let send = |sender: &std::sync::mpsc::Sender<Incoming>, message: &str| {
            sender.send(Incoming::Message(message.as_bytes().to_vec())).unwrap();
        };
        send(&sender, r#"{"id":1,"method":"initialize","params":{}}"#);
        send(
            &sender,
            r#"{"method":"textDocument/didOpen","params":{"textDocument":{"uri":"a","version":1,"text":"a: no"}}}"#,
        );
        let asks = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            send(
                &sender,
                r#"{"id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":"a"},"position":{"line":0,"character":0}}}"#,
            );
        });
        let mut sent = Vec::new();
        let server = Server {
            pause: Duration::from_secs(60),
            ..Server::new(Vec::new())
        };
        server.run(&receiver, |message| {
            sent.push(message.to_string());
            true
        });
        asks.join().unwrap();
        assert_eq!(sent.len(), 3, "{sent:?}");
        assert!(sent[1].contains(r#""id":2,"result":[]"#), "{sent:?}");
    }

    #[test]
    fn nothing_comes_after_the_goodbye() {
        let open =
            r#"{"method":"textDocument/didOpen","params":{"textDocument":{"uri":"b","version":1,"text":"a: no"}}}"#;
        let (_, sent) = answers(lint_all, &[r#"{"id":2,"method":"shutdown"}"#, open]);
        assert_eq!(sent.len(), 2, "{sent:?}");
        let (_, sent) = answers(lint_all, &[r#"{"method":"shutdown"}"#, open]);
        assert_eq!(sent.len(), 1, "{sent:?}");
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
        assert!(catch_unwind(|| broken(b"secret", Json::Never, &[])).is_err());
    }
}
