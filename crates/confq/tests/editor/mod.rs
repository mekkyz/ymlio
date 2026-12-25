//! A small editor that talks to a language server over pipes, written from the protocol 3.17 alone.
#![allow(dead_code, reason = "each test program uses only a part of it")]
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test that cannot go on has to stop"
)]
#![allow(
    clippy::indexing_slicing,
    clippy::string_slice,
    reason = "a wrong place in a text has to stop the test"
)]

use std::collections::HashMap;
use std::fmt;
use std::io::{Read, Write};
use std::ops::Range;
use std::process::{self, Child, Command, Stdio};
use std::str;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

/// How long one wait may take.
pub(crate) const LIMIT: Duration = Duration::from_secs(20);

/// A line and a character in it, both from 0, in UTF-16 units.
pub(crate) type Position = (usize, usize);

/// A JSON value; the keys of a map are sorted, so that their order makes no difference.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}

/// Builds a [`Json`]; a value of several tokens needs parentheses: `json!({"line": (at + 1)})`.
macro_rules! json {
    (null) => { Json::Null };
    ([$($item:tt),* $(,)?]) => { Json::List(vec![$(json!($item)),*]) };
    ({$($key:literal: $value:tt),* $(,)?}) => { Json::map(vec![$(($key.to_string(), json!($value))),*]) };
    ($value:expr) => { Json::from($value) };
}
#[allow(unused_imports, reason = "not every test program builds a value")]
pub(crate) use json;

macro_rules! from {
    ($($kind:ty: $value:ident => $json:expr;)*) => {
        $(impl From<$kind> for Json { fn from($value: $kind) -> Json { $json } })*
    };
}

from! {
    bool: value => Json::Bool(value);
    &str: value => Json::Text(value.to_string());
    String: value => Json::Text(value);
    Vec<Json>: value => Json::List(value);
    &Json: value => value.clone();
    i32: value => Json::Number(f64::from(value));
    u32: value => Json::Number(f64::from(value));
    i64: value => Json::from(i32::try_from(value).expect("integers of the protocol have 32 bits"));
    usize: value => Json::from(i32::try_from(value).expect("integers of the protocol have 32 bits"));
}

impl fmt::Display for Json {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Json::Null => write!(out, "null"),
            Json::Bool(value) => write!(out, "{value}"),
            Json::Number(value) => write!(out, "{value}"),
            Json::Text(text) => write!(out, "{}", quoted(text)),
            Json::List(items) => write!(out, "[{}]", joined(items, Json::to_string)),
            Json::Map(entries) => {
                let entries = joined(entries, |(key, value)| format!("{}:{value}", quoted(key)));
                write!(out, "{{{entries}}}")
            }
        }
    }
}

fn joined<T>(items: &[T], write: impl Fn(&T) -> String) -> String {
    items.iter().map(write).collect::<Vec<_>>().join(",")
}

fn quoted(text: &str) -> String {
    let escaped = text.chars().map(|letter| match letter {
        '"' | '\\' => format!("\\{letter}"),
        '\0'..' ' => format!("\\u{:04x}", u32::from(letter)),
        _ => letter.to_string(),
    });
    format!("\"{}\"", escaped.collect::<String>())
}

impl Json {
    /// Reads a whole JSON text and panics if it is not valid.
    pub(crate) fn read(text: &str) -> Json {
        let mut reader = Reader { all: text, rest: text };
        let value = reader.value();
        if !reader.rest.is_empty() {
            reader.fail("more text after the value");
        }
        value
    }

    /// A map with these keys, each of them once.
    pub(crate) fn map(mut entries: Vec<(String, Json)>) -> Json {
        entries.sort_by(|one, two| one.0.cmp(&two.0));
        let twice = entries.windows(2).find(|two| two[0].0 == two[1].0);
        assert!(twice.is_none(), "a key twice: {twice:?}");
        Json::Map(entries)
    }

    /// The value at a path like `a.b.0.c`, or `Null`.
    pub(crate) fn get(&self, path: &str) -> &Json {
        path.split('.').fold(self, |value, step| {
            let found = match value {
                Json::Map(entries) => entries.iter().find(|(key, _)| key == step).map(|(_, value)| value),
                Json::List(items) => step.parse::<usize>().ok().and_then(|at| items.get(at)),
                _ => None,
            };
            found.unwrap_or(&Json::Null)
        })
    }

    /// Whether this is a map with this key; its value may be null.
    pub(crate) fn has(&self, wanted: &str) -> bool {
        matches!(self, Json::Map(entries) if entries.iter().any(|(key, _)| key == wanted))
    }

    #[track_caller]
    pub(crate) fn text(&self) -> &str {
        let Json::Text(text) = self else {
            panic!("not a text: {self}")
        };
        text
    }

    /// Every number of the protocol that a test looks at is a whole one.
    #[track_caller]
    pub(crate) fn number(&self) -> i64 {
        let Some(number) = self.whole() else {
            panic!("not a whole number: {self}")
        };
        number
    }

    #[track_caller]
    pub(crate) fn list(&self) -> &[Json] {
        let Json::List(items) = self else {
            panic!("not a list: {self}")
        };
        items
    }

    pub(crate) fn is_null(&self) -> bool {
        matches!(self, Json::Null)
    }

    fn whole(&self) -> Option<i64> {
        matches!(self, Json::Number(_)).then(|| self.to_string().parse().ok())?
    }

    /// The items of a list that may be missing.
    fn items(&self) -> &[Json] {
        if self.is_null() { &[] } else { self.list() }
    }

    /// A text without its quotes, any other value as JSON, and nothing for null.
    pub(crate) fn plain(&self) -> String {
        match self {
            Json::Null => String::new(),
            Json::Text(text) => text.clone(),
            other => other.to_string(),
        }
    }

    fn kind(&self) -> &str {
        match self {
            Json::Null => "null",
            Json::Bool(_) => "bool",
            Json::Number(_) => self.whole().map_or("number", |_| "whole"),
            Json::Text(_) => "text",
            Json::List(_) => "list",
            Json::Map(_) => "map",
        }
    }

    /// Checks a map against a list of all its keys like `uri: text, version?: whole`.
    fn check(&self, wanted: &str) {
        let Json::Map(entries) = self else {
            panic!("not a map: {self}")
        };
        let mut unknown: Vec<_> = entries.iter().map(|(key, _)| key.as_str()).collect();
        for (name, kinds) in wanted.split(", ").filter_map(|entry| entry.split_once(": ")) {
            let key = name.trim_end_matches('?');
            unknown.retain(|other| *other != key);
            let found = if self.has(key) { self.get(key).kind() } else { "?" };
            let missing = found == "?" && name != key;
            let right = missing || kinds == "any" || kinds.split('|').any(|kind| kind == found);
            assert!(right, "{key} must be {kinds} in {self}");
        }
        assert!(unknown.is_empty(), "the protocol has no {unknown:?} in {self}");
    }
}

struct Reader<'a> {
    all: &'a str,
    rest: &'a str,
}

impl Reader<'_> {
    fn fail(&self, reason: &str) -> ! {
        let at = self.all.len() - self.rest.len();
        panic!("not valid JSON, {reason} at byte {at}: {}", self.all)
    }

    fn space(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\n', '\r']);
    }

    fn take(&mut self, token: &str) -> bool {
        let rest = self.rest.strip_prefix(token);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn need(&mut self, token: &str) {
        self.space();
        if !self.take(token) {
            self.fail(&format!("no {token}"));
        }
    }

    fn letter(&mut self) -> char {
        let mut letters = self.rest.chars();
        let Some(letter) = letters.next() else {
            self.fail("an early end")
        };
        self.rest = letters.as_str();
        letter
    }

    fn value(&mut self) -> Json {
        self.space();
        let value = match self.rest.chars().next() {
            Some('"') => Json::Text(self.string()),
            Some('-' | '0'..='9') => self.number(),
            _ if self.take("[") => Json::List(self.items("]", Reader::value)),
            _ if self.take("{") => Json::map(self.items("}", |reader| {
                let key = reader.string();
                reader.need(":");
                (key, reader.value())
            })),
            _ if self.take("null") => Json::Null,
            _ if self.take("true") => Json::Bool(true),
            _ if self.take("false") => Json::Bool(false),
            _ => self.fail("no value"),
        };
        self.space();
        value
    }

    fn items<T>(&mut self, end: &str, item: fn(&mut Self) -> T) -> Vec<T> {
        let mut items = Vec::new();
        self.space();
        while !self.take(end) {
            if !items.is_empty() {
                self.need(",");
            }
            items.push(item(self));
        }
        items
    }

    fn number(&mut self) -> Json {
        let start = self.rest;
        self.take("-");
        if !self.take("0") {
            self.digits();
        }
        if self.take(".") {
            self.digits();
        }
        if self.take("e") || self.take("E") {
            let _ = self.take("+") || self.take("-");
            self.digits();
        }
        Json::Number(start[..start.len() - self.rest.len()].parse().unwrap())
    }

    fn digits(&mut self) {
        if !self.rest.starts_with(|letter: char| letter.is_ascii_digit()) {
            self.fail("no digit");
        }
        self.rest = self.rest.trim_start_matches(|letter: char| letter.is_ascii_digit());
    }

    fn string(&mut self) -> String {
        self.need("\"");
        let mut text = String::new();
        loop {
            text.push(match self.letter() {
                '"' => return text,
                '\0'..' ' => self.fail("a control character in a string"),
                '\\' => self.escape(),
                letter => letter,
            });
        }
    }

    fn escape(&mut self) -> char {
        match self.letter() {
            letter @ ('"' | '\\' | '/') => letter,
            'b' => '\u{8}',
            'f' => '\u{c}',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'u' => {
                let mut units = vec![self.unit()];
                if matches!(units[0], 0xD800..0xDC00) && self.take("\\u") {
                    units.push(self.unit());
                }
                let Some(Ok(letter)) = char::decode_utf16(units).next() else {
                    self.fail("a lone surrogate")
                };
                letter
            }
            _ => self.fail("an unknown escape"),
        }
    }

    fn unit(&mut self) -> u16 {
        let digits: String = (0..4).map(|_| self.letter()).collect();
        if !digits.chars().all(|digit| digit.is_ascii_hexdigit()) {
            self.fail("no four hex digits");
        }
        u16::from_str_radix(&digits, 16).unwrap()
    }
}

/// A problem that the server has published.
#[derive(Clone, Debug)]
pub(crate) struct Finding {
    pub(crate) line: usize,
    pub(crate) start: usize,
    pub(crate) end_line: usize,
    pub(crate) end: usize,
    /// 1 to 4, or 0 if the server gave none.
    pub(crate) severity: i64,
    /// Empty if the server gave none; a number is written as text.
    pub(crate) code: String,
    pub(crate) source: String,
    pub(crate) message: String,
    pub(crate) raw: Json,
}

impl Finding {
    /// Reads a diagnostic and holds its positions against the lines of the text, if they are known.
    fn read(raw: &Json, uri: &str, lines: Option<&Lines>) -> Finding {
        raw.check(
            "range: map, severity?: whole, code?: whole|text, codeDescription?: map, source?: text, message: text, \
             tags?: list, relatedInformation?: list, data?: any",
        );
        let severity = raw.get("severity").whole().unwrap_or(0);
        let known = !raw.has("severity") || matches!(severity, 1..=4);
        assert!(known, "no such severity: {raw}");
        if let Some(lines) = lines {
            span(lines, raw.get("range"));
            let related = raw.get("relatedInformation").items().iter();
            for other in related.filter(|other| other.get("location.uri").plain() == uri) {
                span(lines, other.get("location.range"));
            }
        }
        let [(line, start), (end_line, end)] = ["range.start", "range.end"].map(|edge| position(raw.get(edge)));
        let [code, source, message] = ["code", "source", "message"].map(|key| raw.get(key).plain());
        Finding {
            line,
            start,
            end_line,
            end,
            severity,
            code,
            source,
            message,
            raw: raw.clone(),
        }
    }
}

/// Something the server offers to do.
#[derive(Clone, Debug)]
pub(crate) struct Action {
    pub(crate) title: String,
    /// Empty if the server gave none.
    pub(crate) kind: String,
    pub(crate) is_preferred: Option<bool>,
    pub(crate) diagnostics: Vec<Json>,
    pub(crate) raw: Json,
}

impl Action {
    fn read(raw: &Json, uri: &str, lines: &Lines) -> Action {
        raw.check(
            "title: text, kind?: text, diagnostics?: list, isPreferred?: bool, disabled?: map, edit?: map, \
             command?: map, data?: any",
        );
        let parts = [
            ("edit", "changes?: map, documentChanges?: list, changeAnnotations?: map"),
            ("command", "title: text, command: text, arguments?: list"),
            ("disabled", "reason: text"),
        ];
        for (key, wanted) in parts.iter().filter(|(key, _)| raw.has(key)) {
            raw.get(key).check(wanted);
        }
        let useful = parts.iter().any(|(key, _)| raw.has(key)) || raw.has("data");
        assert!(useful, "an action without an edit or a command: {raw}");
        let diagnostics = raw.get("diagnostics").items().to_vec();
        for diagnostic in &diagnostics {
            Finding::read(diagnostic, uri, Some(lines));
        }
        let preferred = raw.get("isPreferred");
        let is_preferred = raw.has("isPreferred").then(|| *preferred == json!(true));
        let [title, kind] = ["title", "kind"].map(|key| raw.get(key).plain());
        Action {
            title,
            kind,
            is_preferred,
            diagnostics,
            raw: raw.clone(),
        }
    }
}

/// Where each line starts, and the line without its end.
type Lines<'a> = [(usize, &'a str)];

/// The lines of a text; `\n`, `\r\n` and a lone `\r` end one.
fn lines(text: &str) -> Vec<(usize, &str)> {
    let mut lines = Vec::new();
    let mut start = 0;
    while let Some(length) = text[start..].find(['\n', '\r']) {
        let end = start + length;
        lines.push((start, &text[start..end]));
        start = end + if text[end..].starts_with("\r\n") { 2 } else { 1 };
    }
    lines.push((start, &text[start..]));
    lines
}

fn position(value: &Json) -> Position {
    value.check("line: whole, character: whole");
    let part = |key| usize::try_from(value.get(key).number()).expect("a position is not negative");
    (part("line"), part("character"))
}

/// The byte at a position, which the text must have.
fn offset(lines: &Lines, value: &Json) -> usize {
    let (line, character) = position(value);
    let Some((start, content)) = lines.get(line) else {
        panic!("there is no line {line}, the text has {}", lines.len())
    };
    let (mut letters, mut left) = (content.chars(), character);
    while left > 0 {
        let Some(letter) = letters.next() else {
            panic!("line {line} has no character {character}: {content:?}")
        };
        let whole = left >= letter.len_utf16();
        assert!(whole, "character {character} of line {line} is inside of {letter:?}");
        left -= letter.len_utf16();
    }
    start + content.len() - letters.as_str().len()
}

fn span(lines: &Lines, range: &Json) -> Range<usize> {
    range.check("start: map, end: map");
    let span = offset(lines, range.get("start"))..offset(lines, range.get("end"));
    assert!(span.start <= span.end, "the range ends before it starts: {range}");
    span
}

/// The version and the text of everything that is open, by uri.
type Texts = HashMap<String, (i64, String)>;

/// The text after a workspace edit.
fn edited(texts: &Texts, edit: &Json) -> String {
    edit.check("documentChanges: list");
    let [change] = edit.get("documentChanges").list() else {
        panic!("not an edit of one text: {edit}")
    };
    change.check("textDocument: map, edits: list");
    change.get("textDocument").check("uri: text, version: whole");
    let uri = change.get("textDocument.uri").text();
    let Some((version, text)) = texts.get(uri) else {
        panic!("{uri} is not open: {edit}")
    };
    let about = change.get("textDocument.version").number();
    assert!(about == *version, "an edit for version {about} of {version}: {edit}");
    let lines = lines(text);
    let read = |edit: &Json| {
        edit.check("range: map, newText: text");
        (span(&lines, edit.get("range")), edit.get("newText").plain())
    };
    let mut edits: Vec<_> = change.get("edits").list().iter().map(read).collect();
    // stable, because inserts at one place keep their order
    edits.sort_by_key(|(span, _)| span.start);
    let (mut new, mut done) = (String::new(), 0);
    for (span, insert) in edits {
        assert!(done <= span.start, "two edits overlap at byte {}: {edit}", span.start);
        new = new + &text[done..span.start] + &insert;
        done = span.end;
    }
    new + &text[done..]
}

fn frame(message: &Json) -> Vec<u8> {
    let body = message.to_string();
    format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
}

/// Takes a message off the front of the bytes, or nothing if its end is still missing.
fn take_message(bytes: &mut Vec<u8>) -> Option<Json> {
    let (mut at, mut length) = (0, None);
    loop {
        let rest = &bytes[at..];
        let begins = |wanted: &[u8]| rest.iter().zip(wanted).all(|(one, two)| one == two);
        let start = begins(b"Content-") || begins(b"\r\n");
        assert!(start, "not the start of a message: {:?}", String::from_utf8_lossy(rest));
        let end = rest.iter().position(|byte| *byte == b'\n')?;
        at += end + 1;
        match str::from_utf8(&rest[..=end]).unwrap_or_default() {
            "\r\n" => break,
            "Content-Type: application/vscode-jsonrpc; charset=utf-8\r\n" => {}
            line => {
                let digits = line.trim_end().trim_start_matches("Content-Length: ");
                let number = digits.parse().unwrap_or(0);
                let right = length.is_none() && line == format!("Content-Length: {number}\r\n");
                assert!(right, "a wrong header line: {line:?}");
                length = Some(number);
            }
        }
    }
    let body = bytes.get(at..at + length.expect("a message has a Content-Length"))?;
    let Ok(body) = str::from_utf8(body) else {
        panic!("not UTF-8: {:?}", String::from_utf8_lossy(body))
    };
    let message = Json::read(body);
    let [method, id, result, error] = ["method", "id", "result", "error"].map(|key| message.has(key));
    let complete = (method && !result && !error) || (!method && id && result != error);
    let right = complete && message.get("jsonrpc").plain() == "2.0";
    assert!(right, "not a message of JSON-RPC 2.0: {message}");
    bytes.drain(..at + body.len());
    Some(message)
}

/// The capabilities of a normal editor.
pub(crate) fn usual_capabilities() -> Json {
    let kinds = json!({"codeActionKind": {"valueSet": ["quickfix"]}});
    json!({
        "workspace": {"workspaceEdit": {"documentChanges": true}},
        "textDocument": {
            "publishDiagnostics": {"versionSupport": true},
            "codeAction": {"codeActionLiteralSupport": kinds, "isPreferredSupport": true},
            "rename": {"prepareSupport": true}
        }
    })
}

/// Passes on what a pipe gives, so that nobody has to wait for it.
fn listen(mut pipe: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (sender, receiver) = channel();
    thread::spawn(move || {
        let mut chunk = [0; 4096];
        while let Ok(length @ 1..) = pipe.read(&mut chunk) {
            let _ = sender.send(chunk[..length].to_vec());
        }
    });
    receiver
}

/// A running language server and the texts that are open in it.
pub(crate) struct Editor {
    child: Child,
    input: Option<Sender<Vec<u8>>>,
    output: Receiver<Vec<u8>>,
    errors: Receiver<Vec<u8>>,
    error_text: Vec<u8>,
    /// The start of a message whose end is still missing.
    pending: Vec<u8>,
    received: Vec<Json>,
    /// Which of the received messages are answers that a call has returned.
    taken: Vec<usize>,
    /// Which one is the answer to shutdown.
    over: Option<usize>,
    last_id: i32,
    texts: Texts,
    /// The last versions of closed texts: a text opened again goes on from there, so that no late list fits it.
    closed: HashMap<String, i64>,
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Editor {
    /// Starts the program and sends nothing.
    pub(crate) fn start(program: &str, arguments: &[&str]) -> Editor {
        let mut command = Command::new(program);
        let new = Stdio::piped;
        command.args(arguments).stdin(new()).stdout(new()).stderr(new());
        let mut child = command.spawn().expect("the program starts");
        let (input, queue) = channel::<Vec<u8>>();
        let mut pipe = child.stdin.take().unwrap();
        // in a thread, because a program that does not read would block the test for ever
        thread::spawn(move || queue.iter().all(|bytes| pipe.write_all(&bytes).is_ok()));
        Editor {
            input: Some(input),
            output: listen(child.stdout.take().unwrap()),
            errors: listen(child.stderr.take().unwrap()),
            child,
            error_text: Vec::new(),
            pending: Vec::new(),
            received: Vec::new(),
            taken: Vec::new(),
            over: None,
            // far from the ids that a test picks for messages of its own
            last_id: 1000,
            texts: Texts::new(),
            closed: HashMap::new(),
        }
    }

    /// Sends `initialize` and `initialized`, and returns the result of the first.
    pub(crate) fn hello(&mut self, capabilities: Json) -> Json {
        self.hello_in(&[], capabilities)
    }

    /// Like [`Editor::hello`], with these folders open.
    pub(crate) fn hello_in(&mut self, folders: &[&str], capabilities: Json) -> Json {
        let first = folders.first().map_or(Json::Null, |uri| Json::from(*uri));
        let folders: Vec<Json> = folders.iter().map(|uri| json!({"uri": (*uri), "name": "x"})).collect();
        let folders = if folders.is_empty() {
            Json::Null
        } else {
            Json::from(folders)
        };
        let params = json!({
            "processId": (process::id()),
            "rootUri": first,
            "workspaceFolders": folders,
            "capabilities": capabilities
        });
        let answer = self.request("initialize", params);
        let capabilities = answer.get("result.capabilities");
        assert!(capabilities.kind() == "map", "no capabilities: {answer}");
        let encoding = capabilities.get("positionEncoding").plain();
        let known = encoding.is_empty() || encoding == "utf-16";
        assert!(known, "nobody has offered the encoding {encoding}");
        self.notify("initialized", json!({}));
        answer.get("result").clone()
    }

    pub(crate) fn send(&mut self, message: &Json) {
        self.send_bytes(&frame(message));
    }

    /// Sends bytes as they are, also broken ones.
    pub(crate) fn send_bytes(&mut self, bytes: &[u8]) {
        self.poll();
        if let Some(status) = self.child.try_wait().unwrap() {
            self.fail(&format!("the program has ended too early, {status}"));
        }
        // if this fails, the program has just ended, and the next wait says so
        let _ = self.input.as_ref().expect("the input is open").send(bytes.to_vec());
    }

    /// Sends a request and waits for the whole answer, which can be an error; `Null` means no params.
    pub(crate) fn request(&mut self, method: &str, params: Json) -> Json {
        self.last_id += 1;
        let id = Json::from(self.last_id);
        self.send_method(method, params, Some(id.clone()));
        self.take_answer(&id, &format!("answer to {method}"))
    }

    pub(crate) fn notify(&mut self, method: &str, params: Json) {
        self.send_method(method, params, None);
    }

    fn send_method(&mut self, method: &str, params: Json, id: Option<Json>) {
        let mut message = vec![("jsonrpc".to_string(), json!("2.0"))];
        message.push(("method".to_string(), json!(method)));
        message.extend(id.map(|id| ("id".to_string(), id)));
        message.extend((!params.is_null()).then(|| ("params".to_string(), params)));
        self.send(&Json::map(message));
    }

    /// Waits for an answer to something from `send` or `send_bytes`; each answer is returned once.
    pub(crate) fn answer(&mut self, id: &Json) -> Json {
        self.take_answer(id, &format!("answer with the id {id}"))
    }

    fn take_answer(&mut self, id: &Json, what: &str) -> Json {
        let at = self.wait(what, |editor| {
            let fits = |message: &Json| !message.has("method") && message.get("id") == id;
            (0..editor.received.len()).find(|at| fits(&editor.received[*at]) && !editor.taken.contains(at))
        });
        self.taken.push(at);
        self.received[at].clone()
    }

    /// Every message received so far.
    pub(crate) fn received(&mut self) -> &[Json] {
        self.poll();
        &self.received
    }

    pub(crate) fn open(&mut self, uri: &str, language: &str, text: &str) {
        assert!(!self.texts.contains_key(uri), "{uri} is open already");
        let version = self.closed.get(uri).unwrap_or(&0) + 1;
        self.texts.insert(uri.to_string(), (version, text.to_string()));
        let document = json!({"uri": uri, "languageId": language, "version": version, "text": text});
        self.notify("textDocument/didOpen", json!({"textDocument": document}));
    }

    /// Replaces the whole text.
    pub(crate) fn change(&mut self, uri: &str, text: &str) {
        let document = json!({"uri": uri, "version": (self.version(uri) + 1)});
        self.change_raw(json!({"textDocument": document, "contentChanges": [{"text": text}]}));
    }

    /// Sends a didChange as it is; the text here follows only a newer version that ends with a whole text.
    pub(crate) fn change_raw(&mut self, params: Json) {
        if let Some((version, text)) = self.texts.get_mut(&params.get("textDocument.uri").plain())
            && let Some(next) = params.get("textDocument.version").whole().filter(|next| next > version)
            && let Json::List(changes) = params.get("contentChanges")
            && let Some(last) = changes.last().filter(|last| !last.has("range"))
            && let Json::Text(new) = last.get("text")
        {
            (*version, *text) = (next, new.clone());
        }
        self.notify("textDocument/didChange", params);
    }

    pub(crate) fn close(&mut self, uri: &str) {
        self.closed.insert(uri.to_string(), self.version(uri));
        self.texts.remove(uri);
        self.notify("textDocument/didClose", json!({"textDocument": {"uri": uri}}));
    }

    pub(crate) fn text(&self, uri: &str) -> &str {
        &self.texts.get(uri).expect("the text is open").1
    }

    pub(crate) fn version(&self, uri: &str) -> i64 {
        self.texts.get(uri).expect("the text is open").0
    }

    /// Waits for the findings in the current version of an open text and returns the newest list.
    pub(crate) fn findings(&mut self, uri: &str) -> Vec<Finding> {
        let version = self.version(uri);
        let current = |list: &Json| list.get("version").whole() == Some(version);
        let what = format!("findings for version {version} of {uri}");
        let last = self.wait(&what, |editor| {
            editor.last_list(uri).filter(|_| editor.lists(uri).any(current))
        });
        assert!(current(&last), "after the {what} came another list: {last}");
        self.read_list(&last)
    }

    /// Waits until more than `after` lists were published for a uri and returns the last, whatever its version.
    pub(crate) fn last_findings(&mut self, uri: &str, after: usize) -> Vec<Finding> {
        let what = format!("list number {} for {uri}", after + 1);
        let last = self.wait(&what, |editor| editor.lists(uri).nth(after).and(editor.last_list(uri)));
        self.read_list(&last)
    }

    /// How many lists were published for a uri so far.
    pub(crate) fn published(&mut self, uri: &str) -> usize {
        self.poll();
        self.lists(uri).count()
    }

    fn lists(&self, uri: &str) -> impl Iterator<Item = &Json> {
        let fits = move |message: &&Json| {
            message.get("method").plain() == "textDocument/publishDiagnostics"
                && message.get("params.uri").plain() == uri
        };
        self.received.iter().filter(fits).map(|message| message.get("params"))
    }

    fn last_list(&self, uri: &str) -> Option<Json> {
        self.lists(uri).last().cloned()
    }

    fn read_list(&self, list: &Json) -> Vec<Finding> {
        list.check("uri: text, version?: whole, diagnostics: list");
        let uri = list.get("uri").text();
        // positions in an older version cannot be held against the text of now
        let current = |version| list.get("version").whole() == Some(version);
        let text = self.texts.get(uri).filter(|(version, _)| current(*version));
        let lines = text.map(|(_, text)| lines(text));
        let read = |raw| Finding::read(raw, uri, lines.as_deref());
        list.get("diagnostics").list().iter().map(read).collect()
    }

    /// Asks for the actions in a range of an open text, with the last published findings that touch it.
    pub(crate) fn actions(&mut self, uri: &str, from: Position, to: Position, only: Option<&[&str]>) -> Vec<Action> {
        self.poll();
        let mut known = self.last_list(uri).map_or(Vec::new(), |list| self.read_list(&list));
        known.retain(|finding| (finding.line, finding.start) <= to && from <= (finding.end_line, finding.end));
        let known: Vec<Json> = known.into_iter().map(|finding| finding.raw).collect();
        let only = only.map(|only| only.iter().map(|kind| json!(*kind)).collect::<Vec<_>>());
        let mut context = vec![("diagnostics".to_string(), json!(known))];
        context.extend(only.map(|only| ("only".to_string(), json!(only))));
        let [start, end] = [from, to].map(|(line, character)| json!({"line": line, "character": character}));
        let range = json!({"start": start, "end": end});
        let params = json!({"textDocument": {"uri": uri}, "range": range, "context": (Json::map(context))});
        let answer = self.request("textDocument/codeAction", params);
        assert!(answer.has("result"), "no answer about actions: {answer}");
        let lines = lines(self.text(uri));
        let read = |raw| Action::read(raw, uri, &lines);
        answer.get("result").items().iter().map(read).collect()
    }

    /// The text after the edit of an action; the open text stays as it is.
    pub(crate) fn applied(&self, action: &Action) -> String {
        edited(&self.texts, action.raw.get("edit"))
    }

    /// The text after the edit of an answer to `textDocument/rename`.
    pub(crate) fn renamed(&self, answer: &Json) -> String {
        edited(&self.texts, answer.get("result"))
    }

    /// The messages for the person so far.
    pub(crate) fn told(&mut self) -> Vec<String> {
        self.poll();
        let fits = |message: &&Json| message.get("method").plain() == "window/showMessage";
        let told = self.received.iter().filter(fits);
        told.map(|message| {
            message.get("params").check("type: whole, message: text");
            message.get("params.message").plain()
        })
        .collect()
    }

    pub(crate) fn shutdown(&mut self) {
        let answer = self.request("shutdown", Json::Null);
        let null = answer.has("result") && answer.get("result").is_null();
        assert!(null, "the result must be null: {answer}");
        self.over = self.taken.last().copied();
    }

    /// Sends `exit` and waits for the end of the program; returns its exit code and its standard error.
    pub(crate) fn exit(&mut self) -> (Option<i32>, String) {
        // the input stays open, so that a program that only waits for its end is found
        self.notify("exit", Json::Null);
        self.end()
    }

    /// Closes the input without a word and waits for the end of the program, like `exit`.
    pub(crate) fn end_of_input(&mut self) -> (Option<i32>, String) {
        self.input = None;
        self.end()
    }

    fn end(&mut self) -> (Option<i32>, String) {
        let until = Instant::now() + LIMIT;
        while self.child.try_wait().unwrap().is_none() {
            if Instant::now() > until {
                self.fail(&format!("the program has not ended in {LIMIT:?}"));
            }
            thread::sleep(Duration::from_millis(5));
        }
        while let Ok(chunk) = self.output.recv_timeout(LIMIT) {
            self.take_in(&chunk);
        }
        while let Ok(chunk) = self.errors.recv_timeout(LIMIT) {
            self.error_text.extend(chunk);
        }
        if !self.pending.is_empty() {
            self.fail("standard output ends inside of a message");
        }
        let after = self.over.map_or(self.received.len(), |over| over + 1);
        if (after..self.received.len()).any(|at| !self.taken.contains(&at)) {
            self.fail("there are messages after the answer to shutdown");
        }
        let code = self.child.wait().unwrap().code();
        (code, String::from_utf8_lossy(&self.error_text).into_owned())
    }

    /// Takes in what has arrived, without waiting.
    fn poll(&mut self) {
        while let Ok(chunk) = self.output.try_recv() {
            self.take_in(&chunk);
        }
    }

    fn wait<T>(&mut self, what: &str, find: impl Fn(&Editor) -> Option<T>) -> T {
        let until = Instant::now() + LIMIT;
        self.poll();
        loop {
            if let Some(found) = find(self) {
                return found;
            }
            let left = until.saturating_duration_since(Instant::now());
            match self.output.recv_timeout(left) {
                Ok(chunk) if Instant::now() < until => self.take_in(&chunk),
                Err(RecvTimeoutError::Disconnected) => self.fail(&format!("no {what}, standard output has ended")),
                _ => self.fail(&format!("no {what} in {LIMIT:?}")),
            }
        }
    }

    fn take_in(&mut self, chunk: &[u8]) {
        self.pending.extend(chunk);
        while let Some(message) = take_message(&mut self.pending) {
            if message.has("method") && message.has("id") {
                let id = message.get("id").clone();
                let error = json!({"code": (-32601), "message": "this editor does nothing for a server"});
                let answer = frame(&json!({"jsonrpc": "2.0", "id": id, "error": error}));
                let _ = self.input.as_ref().map(|input| input.send(answer));
            }
            self.received.push(message);
        }
    }

    fn fail(&mut self, reason: &str) -> ! {
        // the last words of a program can arrive a little after its end
        thread::sleep(Duration::from_millis(100));
        self.error_text.extend(self.errors.try_iter().flatten());
        let received = self.received.iter().map(Json::to_string).collect::<Vec<_>>().join("\n");
        let [pending, errors] = [&self.pending, &self.error_text].map(|bytes| String::from_utf8_lossy(bytes));
        panic!("{reason}\nreceived:\n{received}\nnot a whole message: {pending:?}\nstandard error:\n{errors}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[track_caller]
    fn refused<T>(reason: &str, play: impl FnOnce() -> T) {
        let error = catch_unwind(AssertUnwindSafe(play)).err().expect(reason);
        let text = error.downcast_ref::<String>().unwrap();
        assert!(text.contains(reason), "{text:?} does not say {reason:?}");
    }

    #[test]
    fn json_is_read_and_written() {
        let text = r#" {"b": [1, -2.5e1, 0, true, {"c": []}, null], "a": "\"\\\/\b\f\n\r\t\u00e9\ud83D\uDe00😀"} "#;
        let value = Json::read(text);
        let letters = "\"\\/\u{8}\u{c}\n\r\té😀😀";
        assert_eq!(
            value,
            json!({"a": letters, "b": [1, (-25), 0, true, {"c": []}, null,],})
        );
        assert_eq!(Json::read(&value.to_string()), value);
        assert_eq!((value.get("b.1").number(), value.get("a").text()), (-25, letters));
        assert!(value.get("b.4.c").list().is_empty() && value.get("b.5").is_null() && value.get("b.9.c").is_null());
        let value = json!({"a\"": ["\u{1}\n😀", (-1), false]});
        assert_eq!(value.to_string(), r#"{"a\"":["\u0001\u000a😀",-1,false]}"#);
    }

    #[test]
    fn wrong_json_is_refused() {
        let cases = [
            ("no value", "|\u{feff}1|NaN|[1,]|[,1]|nul"),
            ("no ,", "[1 2]|[1|{\"a\":1 \"b\":2}"),
            ("no :", "{\"a\" 1}"),
            ("no \"", "{\"a\":1,}|{a:1}"),
            ("a key twice", "{\"a\":1,\"b\":2,\"a\":3}"),
            ("more text", "1 1|01|nullx|{}]"),
            ("no digit", "1.|-|1e+|-x"),
            ("an early end", "\"a|\"\\|\"\\u12"),
            ("a control character", "\"\n\"|\"\t\""),
            ("an unknown escape", "\"\\x\"|\"\\U0041\""),
            ("no four hex digits", "\"\\u12g4\"|\"\\u+123\""),
            ("a lone surrogate", "\"\\ud83d\"|\"\\ude00\"|\"\\ud83d\\u0041\""),
        ];
        for (reason, texts) in cases {
            texts.split('|').for_each(|text| refused(reason, || Json::read(text)));
        }
    }

    fn range(from: Position, to: Position) -> Json {
        let [start, end] = [from, to].map(|(line, character)| json!({"line": line, "character": character}));
        json!({"start": start, "end": end})
    }

    #[test]
    fn positions_are_counted_like_the_protocol() {
        assert_eq!(lines("a\r\nb\rc\n\n"), [(0, "a"), (3, "b"), (5, "c"), (7, ""), (8, "")]);
        assert_eq!(lines(""), [(0, "")]);
        assert_eq!(lines("a\n\r"), [(0, "a"), (2, ""), (3, "")]);
        let text = "\u{feff}é😀x\r\n\ry";
        let place = |from, to| span(&lines(text), &range(from, to));
        assert_eq!(place((0, 1), (0, 4)), 3..9);
        assert_eq!(place((0, 5), (1, 0)), 10..12);
        assert_eq!(place((2, 0), (2, 1)), 13..14);
        refused("character 3 of line 0 is inside of", || place((0, 0), (0, 3)));
        refused("line 0 has no character 6", || place((0, 6), (1, 0)));
        refused("there is no line 3, the text has 3", || place((2, 1), (3, 0)));
        refused("the range ends before it starts", || place((1, 0), (0, 5)));
        let wrong = |line: Json| position(&json!({"line": line, "character": 0}));
        refused("a position is not negative", || wrong(json!(-1)));
        refused("line must be whole", || wrong(Json::Number(0.5)));
    }

    fn after(text: &str, edits: &[(Position, Position, &str)]) -> String {
        let edit = |(from, to, new): &_| json!({"range": (range(*from, *to)), "newText": (*new)});
        let edits: Vec<_> = edits.iter().map(edit).collect();
        let change = json!({"textDocument": {"uri": "a", "version": 3}, "edits": edits});
        let texts = Texts::from([("a".to_string(), (3, text.to_string()))]);
        edited(&texts, &json!({"documentChanges": [change]}))
    }

    #[test]
    fn edits_are_about_the_old_text() {
        let edits = [((2, 0), (2, 1), "D"), ((0, 1), (0, 2), "long"), ((0, 4), (1, 0), "\n")];
        assert_eq!(after("\u{feff}a😀b\r\nc\rd", &edits), "\u{feff}long😀\nc\rD");
        let [one, two] = [((0, 1), (0, 1), "1"), ((0, 1), (0, 1), "2")];
        let cut = ((0, 1), (0, 3), "");
        assert_eq!(after("abcd", &[((0, 3), (0, 3), "3"), one, two, cut]), "a123d");
        refused("overlap at byte 1", || after("abcd", &[cut, one]));
        refused("overlap at byte 1", || after("abcd", &[cut, ((0, 0), (0, 2), "")]));
        refused("line 0 has no character 2", || after("a\r\nb", &[((0, 2), (1, 0), "")]));
        refused("inside of", || after("😀", &[((0, 1), (0, 2), "")]));
    }

    #[test]
    fn messages_are_framed_in_bytes() {
        let message = json!({"jsonrpc": "2.0", "method": "é😀"});
        let whole = frame(&message);
        assert!(whole.starts_with(b"Content-Length: 35\r\n\r\n{"));
        assert!((0..whole.len()).all(|length| take_message(&mut whole[..length].to_vec()).is_none()));
        let mut bytes = [&whole[..], &whole[..], b"Con"].concat();
        assert_eq!(take_message(&mut bytes), Some(message.clone()));
        assert_eq!(take_message(&mut bytes), Some(message));
        assert_eq!((take_message(&mut bytes), bytes), (None, b"Con".to_vec()));
        let cases = [
            ("not the start of a message", "hello|\nContent-Length: 2\r\n\r\n{}|\rx"),
            (
                "a wrong header line",
                "Content-Length: 2\n\n{}|Content-Length:2\r\n\r\n{}",
            ),
            (
                "a wrong header line",
                "Content-Length: +2\r\n\r\n{}|Content-Type: text\r\n\r\n{}",
            ),
            (
                "a wrong header line",
                "Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}",
            ),
            (
                "not valid JSON",
                "Content-Length: 1\r\n\r\n{}|Content-Length: 3\r\n\r\n{}C",
            ),
            ("not UTF-8", "Content-Length: 2\r\n\r\n\"é\""),
            ("not a message of JSON-RPC 2.0", "Content-Length: 2\r\n\r\n{}"),
        ];
        for (reason, frames) in cases {
            let read = |bytes: &str| take_message(&mut bytes.as_bytes().to_vec());
            frames.split('|').for_each(|bytes| refused(reason, || read(bytes)));
        }
        refused("a message has a Content-Length", || {
            take_message(&mut b"\r\n{}".to_vec())
        });
    }
}
