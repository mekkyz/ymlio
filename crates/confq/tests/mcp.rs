//! `confq mcp`, seen by a small app that shares no code with confq.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "a wrong answer has to stop the test"
)]

#[cfg(test)]
mod workplace;

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use workplace::json::{Json, read_json};
use workplace::{COMPOSE, Workplace};

const NOW: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}"#;

struct App {
    program: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl App {
    fn start(place: &Workplace, arguments: &[&str]) -> App {
        let mut command = place.command(&[&["mcp", "--folder", "."], arguments].concat());
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut program = command.spawn().unwrap();
        App {
            input: program.stdin.take(),
            output: BufReader::new(program.stdout.take().unwrap()),
            program,
        }
    }

    fn send(&mut self, line: impl AsRef<[u8]>) {
        let input = self.input.as_mut().unwrap();
        input.write_all(line.as_ref()).unwrap();
        input.write_all(b"\n").unwrap();
    }

    fn line(&mut self) -> String {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        assert!(line.ends_with('\n'), "the answer is one line: {line:?}");
        line
    }

    fn answer(&mut self) -> Json {
        read_json(&self.line())
    }

    fn ask(&mut self, method: &str, more: &str) -> Json {
        self.send(format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{{{NOW}{more}}}}}"#
        ));
        self.answer().get("result").clone()
    }

    fn call(&mut self, tool: &str, arguments: &str) -> Called {
        let result = self.ask("tools/call", &format!(r#","name":"{tool}","arguments":{arguments}"#));
        assert_eq!(result.get("resultType").text(), "complete");
        let content = result.get("content").list().iter();
        Called {
            texts: content.map(|part| part.get("text").text().to_string()).collect(),
            is_error: *result.get("isError") == Json::Boolean(true),
        }
    }

    /// The exit code after the app has closed the pipe, and what is on standard error.
    fn bye(mut self) -> (Option<i32>, String) {
        drop(self.input.take());
        let mut errors = String::new();
        self.program.stderr.take().unwrap().read_to_string(&mut errors).unwrap();
        (self.program.wait().unwrap().code(), errors)
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

#[derive(Debug)]
struct Called {
    texts: Vec<String>,
    is_error: bool,
}

impl Called {
    #[track_caller]
    fn json(&self) -> Json {
        assert!(!self.is_error, "{self:?}");
        read_json(&self.texts[0])
    }

    #[track_caller]
    fn fails(&self, words: &str) {
        assert!(self.is_error && self.texts[0].contains(words), "{words}: {self:?}");
    }

    fn all(&self) -> String {
        self.texts.concat()
    }
}

/// The same as a list of changes.
fn set(file: &str, path: &str, value: &str) -> String {
    format!(r#"{{"file":"{file}","changes":[{{"op":"set","path":"{path}","value":{value}}}]}}"#)
}

#[test]
fn a_client_of_today_needs_no_greeting() {
    let place = Workplace::new(&[("compose.yml", COMPOSE)]);
    let mut app = App::start(&place, &[]);
    let found = app.ask("server/discover", "");
    assert_eq!(found.get("supportedVersions").list(), [Json::Text("2026-07-28".into())]);
    let server = found.get("_meta").get("io.modelcontextprotocol/serverInfo");
    assert_eq!(server.get("name").text(), "confq");
    let list = app.ask("tools/list", "");
    assert_eq!(
        (list.get("ttlMs").number(), list.get("cacheScope").text()),
        ("300000", "private")
    );
    let names: Vec<&str> = list
        .get("tools")
        .list()
        .iter()
        .map(|tool| tool.get("name").text())
        .collect();
    assert_eq!(names, ["find", "check", "compare"]);
    assert_eq!(app.bye(), (Some(0), String::new()));
}

#[test]
fn an_older_client_starts_with_a_greeting() {
    let place = Workplace::new(&[("compose.yml", COMPOSE)]);
    for (asked, given) in [
        ("2025-11-25", "2025-11-25"),
        ("2024-11-05", "2024-11-05"),
        ("2026-07-28", "2025-11-25"),
        ("1.0", "2025-11-25"),
    ] {
        let mut app = App::start(&place, &["--write"]);
        let hello =
            format!(r#"{{"protocolVersion":"{asked}","capabilities":{{}},"clientInfo":{{"name":"x","version":"1"}}}}"#);
        app.send(format!(
            r#"{{"jsonrpc":"2.0","id":"a","method":"initialize","params":{hello}}}"#
        ));
        let answer = app.answer();
        assert_eq!(answer.get("id").text(), "a");
        let result = answer.get("result");
        assert_eq!(result.get("protocolVersion").text(), given);
        assert_eq!(result.get("serverInfo").get("name").text(), "confq");
        app.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        app.send(r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#);
        assert_eq!(app.line(), "{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{}}\n");
        app.send(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#);
        assert_eq!(app.answer().get("result").get("tools").list().len(), 4);
        app.send(r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"find","arguments":{"file":"compose.yml"}}}"#);
        assert!(!app.line().contains("resultType"));
        assert_eq!(app.bye(), (Some(0), String::new()));
    }
}

#[test]
fn the_answers_are_the_ones_of_the_commands() {
    let files = [
        ("compose.yml", COMPOSE),
        (
            "k8s/a.yml",
            "kind: Deployment\nspec: {replicas: no}\n---\nkind: Service\nspec: {replicas: 2}\n",
        ),
        ("Cargo.toml", "[package]\nname = \"a\"\n"),
    ];
    let place = Workplace::new(&files);
    let mut app = App::start(&place, &[]);
    for (tool, arguments, command) in [
        ("find", r#"{"file":"compose.yml"}"#, &["paths", "compose.yml"][..]),
        (
            "find",
            r#"{"file":"compose.yml","path":"services.web"}"#,
            &["get", "compose.yml", "services.web"],
        ),
        ("find", r#"{"file":"compose.yml:4"}"#, &["paths", "compose.yml:4"]),
        (
            "find",
            r#"{"file":".","path":"[**].replicas"}"#,
            &["get", ".", "[**].replicas"],
        ),
        ("find", r#"{"file":"**/*.toml"}"#, &["paths", "**/*.toml"]),
        (
            "find",
            r#"{"file":"k8s","path":"spec.replicas","where":["kind=Service"]}"#,
            &["get", "k8s", "spec.replicas", "--where", "kind=Service"],
        ),
        (
            "compare",
            r#"{"old":"compose.yml","new":"k8s/a.yml"}"#,
            &["diff", "compose.yml", "k8s/a.yml"],
        ),
    ] {
        let expected = place.run(&[command, &["--format", "json"]].concat()).output;
        assert_eq!(app.call(tool, arguments).json(), read_json(&expected), "{arguments}");
    }
    let lint = read_json(&place.run(&["lint", ".", "--format", "json"]).output);
    assert_eq!(*app.call("check", "{}").json().get("lint"), lint);
    assert!(!lint.list().is_empty());
}

#[test]
fn several_changes_are_one() {
    let place = Workplace::new(&[("compose.yml", COMPOSE)]);
    let mut app = App::start(&place, &["--write"]);
    let steps = r#"[{"op":"set","path":"services.web.image","value":"nginx:1.27"},
        {"op":"set","path":"services.web.environment.DEBUG","value":true},
        {"op":"rename","path":"services.web.ports","value":"expose"},
        {"op":"delete","path":"services.db"}]"#;
    let steps = steps.replace('\n', "");
    let trial = app.call(
        "change",
        &format!(r#"{{"file":"compose.yml","dry_run":true,"changes":{steps}}}"#),
    );
    assert_eq!(*trial.json().get("written"), Json::Boolean(false));
    assert_eq!(place.read("compose.yml"), COMPOSE);
    let changed = app
        .call("change", &format!(r#"{{"file":"compose.yml","changes":{steps}}}"#))
        .json();
    assert_eq!(*changed.get("written"), Json::Boolean(true));
    assert_eq!(changed.get("changes").list().len(), 5);
    let expected = COMPOSE
        .replace("nginx:1.25", "nginx:1.27")
        .replace("DEBUG: no", "DEBUG: true")
        .replace("ports", "expose")
        .replace("  db:\n    image: postgres\n", "");
    assert_eq!(place.read("compose.yml"), expected);

    // the first step fits, and still nothing changes
    let steps = r#"[{"op":"set","path":"services.web.image","value":"x"},{"op":"delete","path":"services.wbe"}]"#;
    let failed = app.call("change", &format!(r#"{{"file":"compose.yml","changes":{steps}}}"#));
    failed.fails("there is nothing at services.wbe");
    assert_eq!(place.read("compose.yml"), expected);
}

#[test]
fn a_new_value_is_not_deleted_by_a_step_before_it() {
    let place = Workplace::new(&[("a.yml", "a: 1\nb:\n  c: 2\n  d: [3, 4]\n")]);
    let mut app = App::start(&place, &["--write"]);
    let before = place.read("a.yml");
    for (file, deleted, set) in [
        ("a.yml", "a", "a"),
        ("a.yml", "b.c", "b"),
        ("a.yml", "b", "b.c"),
        ("a.yml", "b.d[0]", "b.d[0]"),
        ("*.yml", "a", "a"),
    ] {
        let steps = format!(r#"[{{"op":"delete","path":"{deleted}"}},{{"op":"set","path":"{set}","value":"x"}}]"#);
        let failed = app.call("change", &format!(r#"{{"file":"{file}","changes":{steps}}}"#));
        failed.fails(&format!("{set} is set, and a step before deletes something there"));
        assert!(failed.all().contains("leave out the deletion"), "{failed:?}");
        assert_eq!(place.read("a.yml"), before);
    }
    let steps =
        r#"[{"op":"set","path":"b","value":{"c":5,"e":6}},{"op":"delete","path":"b.c"},{"op":"delete","path":"a"}]"#;
    app.call("change", &format!(r#"{{"file":"a.yml","changes":{steps}}}"#))
        .json();
    assert_eq!(place.read("a.yml"), "b:\n  e: 6\n");
}

#[test]
fn a_value_keeps_the_type_that_is_meant() {
    let yaml = "number: 1\nswitch: yes\ntext: a\nquoted: 'b'\nmap:\n  a: 1\n";
    let toml = "number = 1\ntext = \"a\"\n";
    let place = Workplace::new(&[]);
    let mut app = App::start(&place, &["--write"]);
    for (file, before, path, value, after) in [
        // programs often send a text for a number
        (
            "a.yml",
            yaml,
            "number",
            r#""8080""#,
            yaml.replace("number: 1", "number: 8080"),
        ),
        ("a.yml", yaml, "number", "2", yaml.replace("number: 1", "number: 2")),
        ("a.yml", yaml, "switch", "false", yaml.replace("yes", "false")),
        (
            "a.yml",
            yaml,
            "text",
            r#""1.10""#,
            yaml.replace("text: a", "text: \"1.10\""),
        ),
        (
            "a.yml",
            yaml,
            "text",
            r#""no""#,
            yaml.replace("text: a", "text: \"no\""),
        ),
        ("a.yml", yaml, "text", "5", yaml.replace("text: a", "text: 5")),
        ("a.yml", yaml, "quoted", r#""c d""#, yaml.replace("'b'", "'c d'")),
        ("a.yml", yaml, "text", "null", yaml.replace("text: a", "text: null")),
        ("a.yml", yaml, "new", r#""3.10""#, format!("{yaml}new: \"3.10\"\n")),
        (
            "a.yml",
            yaml,
            "new",
            r#"{"a":[1,"1"]}"#,
            format!("{yaml}new:\n  a:\n    - 1\n    - \"1\"\n"),
        ),
        ("a.yml", "a:\n", "a", r#""3.10""#, "a: \"3.10\"\n".into()),
        ("a.yml", "a: null\n", "a", r#""no""#, "a: \"no\"\n".into()),
        ("a.yml", "a: [1]\n", "a", r#""[2, 3]""#, "a: [2, 3]\n".into()),
        ("a.toml", toml, "number", r#""2""#, toml.replace("= 1", "= 2")),
        ("a.toml", toml, "text", r#""2""#, toml.replace("\"a\"", "\"2\"")),
        ("a.toml", toml, "text", "[1, 2]", toml.replace("\"a\"", "[1, 2]")),
        (".env", "A=1\n", "A", "2", "A=2\n".into()),
        (".env", "A=1\n", "A", r#""x y""#, "A='x y'\n".into()),
        ("a.json", "{\"a\": 1}\n", "a", r#""x""#, "{\"a\": \"x\"}\n".into()),
    ] {
        place.write(file, before);
        let changed = app.call("change", &set(file, path, value));
        assert!(!changed.is_error, "{changed:?}");
        assert_eq!(place.read(file), after, "{path} {value}");
    }
    for (file, path, value, words) in [
        ("a.yml", "map", r#""x""#, "map is a map"),
        (".env", "A", r#"{"a": 1}"#, "holds only single texts"),
        (".env", "A", "null", "holds only single texts"),
    ] {
        place.write("a.yml", yaml);
        let before = place.all();
        app.call("change", &set(file, path, value)).fails(words);
        assert_eq!(place.all(), before);
    }
}

#[test]
fn nothing_changes_without_the_flag() {
    let place = Workplace::new(&[("compose.yml", COMPOSE)]);
    let mut app = App::start(&place, &[]);
    let call = set("compose.yml", "services.web.image", "1");
    app.call("change", &call).fails("without --write");
    assert_eq!(place.read("compose.yml"), COMPOSE);
}

const SECRET_FILES: [(&str, &str); 4] = [
    (".env", "HOST=a\nPASSWORD=hunter2\n"),
    ("web/.env.local", "PASSWORD=hunter2\n"),
    (".npmrc", "//r.io/:_authToken=hunter2\n"),
    ("app.ini", "[server]\nport=80\n"),
];

#[test]
fn a_password_is_only_there_for_its_own_path() {
    let place = Workplace::new(&SECRET_FILES);
    let mut app = App::start(&place, &["--write"]);
    let one = app.call("find", r#"{"file":".env","path":"PASSWORD"}"#).json();
    assert_eq!(one.list()[0].get("value").text(), "hunter2");
    for (tool, arguments) in [
        ("find", r#"{"file":".env"}"#),
        ("find", r#"{"file":".env","path":""}"#),
        ("find", r#"{"file":".env","path":"[*]"}"#),
        ("find", r#"{"file":".env","path":"[**]"}"#),
        ("find", r#"{"file":"**/.env*","path":"PASSWORD"}"#),
        ("find", r#"{"file":".env","path":"PASSWORT"}"#),
        ("find", r#"{"file":".npmrc"}"#),
        ("find", r#"{"file":".npmrc","path":"[*]"}"#),
        ("check", r#"{"file":".env"}"#),
        ("check", r#"{"file":"**/.env*"}"#),
        ("compare", r#"{"old":".env","new":"web/.env.local"}"#),
        ("compare", r#"{"old":".env","new":"app.ini"}"#),
        ("compare", r#"{"old":"app.ini","new":".npmrc"}"#),
        (
            "change",
            r#"{"file":".env","dry_run":true,"changes":[{"op":"set","path":"PASSWORD","value":"hunter23"}]}"#,
        ),
        (
            "change",
            r#"{"file":".env","changes":[{"op":"set","path":"PASSWORT","value":"hunter23"}]}"#,
        ),
        (
            "change",
            r#"{"file":".env","changes":[{"op":"set","path":"PASSWORD","value":["hunter23"]}]}"#,
        ),
        (
            "change",
            r#"{"file":".env","changes":[{"op":"rename","path":"PASSWORD","value":"SECRET"}]}"#,
        ),
        (
            "change",
            r#"{"file":".env","changes":[{"op":"set","path":"SECRET","value":"hunter23"}]}"#,
        ),
        (
            "change",
            r#"{"file":".env","changes":[{"op":"delete","path":"SECRET"}]}"#,
        ),
    ] {
        let called = app.call(tool, arguments);
        assert!(!called.all().contains("hunter"), "{arguments}: {called:?}");
        assert!(!called.texts.is_empty(), "{arguments}");
    }
    assert_eq!(app.bye(), (Some(0), String::new()));
}

#[test]
fn a_file_with_passwords_is_quiet_in_yaml_too() {
    let text = "# hunter0 is for the shop\nPASSWORD: hunter2\nPORT: 80\n";
    let place = Workplace::new(&[
        (".env", text),
        ("web.env", "PASSWORD: hunter3\n"),
        ("a.yml", "PORT: 80\n"),
    ]);
    let mut app = App::start(&place, &["--write"]);
    let one = app.call("find", r#"{"file":".env","path":"PASSWORD"}"#);
    assert_eq!(one.json().list()[0].get("value").text(), "hunter2");
    assert!(!one.all().contains("hunter0"), "{one:?}");
    for (tool, arguments) in [
        ("find", r#"{"file":".env"}"#),
        ("find", r#"{"file":"*.env","path":"PASSWORD"}"#),
        (
            "find",
            r#"{"file":".env","path":"PASSWORD","where":["PASSWORD=hunter1"]}"#,
        ),
        ("compare", r#"{"old":".env","new":"web.env"}"#),
        ("compare", r#"{"old":"a.yml","new":".env"}"#),
        (
            "change",
            r#"{"file":".env","dry_run":true,"changes":[{"op":"set","path":"PASSWORD","value":"new"}]}"#,
        ),
        (
            "change",
            r#"{"file":".env","changes":[{"op":"set","path":"PORT","value":81},{"op":"delete","path":"PASSWORD"}]}"#,
        ),
    ] {
        let called = app.call(tool, arguments);
        let said = called.all().replace("PASSWORD=hunter1", "");
        assert!(!said.contains("hunter"), "{arguments}: {called:?}");
        assert!(!called.texts.is_empty(), "{arguments}");
    }
    assert_eq!(place.read(".env"), "# hunter0 is for the shop\nPORT: 81\n");
}

#[test]
fn nothing_outside_of_the_folder_is_there() {
    let place = Workplace::new(&[
        ("in/a.yml", "a: 1\n"),
        ("in/.git/config", "[core]\n\tbare = false\n"),
        (
            "in/named.yml",
            "# yaml-language-server: $schema=../schema.json\na: hunter2\n",
        ),
        ("in/k/kustomization.yml", "resources: [../../out.yml]\n"),
        ("out.yml", "a: hunter2\n"),
        ("schema.json", r#"{"properties": {"a": {"enum": ["hunter3"]}}}"#),
    ]);
    let mut names = vec![
        "../out.yml",
        "../no.yml",
        "..",
        "../*.yml",
        "k/../../out.yml",
        "/",
        "/etc/passwd",
    ];
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink("../out.yml", place.path("in/link.yml")).unwrap();
        symlink("..", place.path("in/up")).unwrap();
        names.extend(["link.yml", "up/out.yml", "up/*.yml", "up"]);
    }
    let whole = place.path("out.yml").to_str().unwrap().replace('\\', "/");
    names.push(&whole);
    let files = ["out.yml", "in/a.yml", "in/named.yml", "in/.git/config"];
    let before = files.map(|name| place.read(name));
    let mut app = App::start(&place, &["--folder", "in", "--write"]);
    for name in names {
        for (tool, arguments) in [
            ("find", format!(r#"{{"file":"{name}"}}"#)),
            ("find", format!(r#"{{"file":"{name}","path":"a"}}"#)),
            ("check", format!(r#"{{"file":"{name}"}}"#)),
            ("compare", format!(r#"{{"old":"a.yml","new":"{name}"}}"#)),
            ("change", set(name, "a", "2")),
        ] {
            app.call(tool, &arguments).fails("outside of the folder");
        }
    }
    // a pattern does not tell either if something is there
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("../none", place.path("in/upper")).unwrap();
        std::fs::create_dir(place.path("in/[x]")).unwrap();
        for start in ["*/../..", "u*", "u*/in/..", "[x]/../..", "?p/in/.."] {
            let mut said = ["out", "none"].map(|name| {
                let called = app.call("find", &format!(r#"{{"file":"{start}/{name}.yml"}}"#));
                called.all().replace(&format!("{name}.yml"), "x.yml")
            });
            assert_eq!(said[0], said[1], "{start}");
            assert!(said[0].contains("outside of the folder"), "{said:?}");
            said = ["p", "pper"].map(|end| {
                let called = app.call("find", &format!(r#"{{"file":"u*{end}/x.yml"}}"#));
                called
                    .all()
                    .replace(&format!("u{end}"), "u")
                    .replace(&format!("u*{end}"), "u")
            });
            assert_eq!(said[0], said[1]);
        }
    }
    // git runs what stands there
    app.call("change", &set(".git/config", "core.bare", "true"))
        .fails("the folder .git");
    for (tool, arguments) in [
        ("find", r#"{"file":"**/*.yml"}"#),
        ("find", r#"{"file":"."}"#),
        ("check", "{}"),
    ] {
        let called = app.call(tool, arguments);
        assert!(!called.is_error && called.all().contains("a.yml"), "{called:?}");
        let allowed = called.all().replace("a: hunter2", "").replace("\"hunter2\"", "");
        assert!(!allowed.contains("hunter3"), "{called:?}");
        assert!(
            called.all().matches("hunter2").count() <= 2,
            "only the one in named.yml: {called:?}"
        );
    }
    let whole = place.path("in/a.yml").to_str().unwrap().replace('\\', "/");
    assert_eq!(
        app.call("find", &format!(r#"{{"file":"{whole}"}}"#))
            .json()
            .list()
            .len(),
        1
    );
    assert_eq!(files.map(|name| place.read(name)), before);
}

#[test]
fn broken_messages_do_not_stop_it() {
    let place = Workplace::new(&[("a.yml", "a: 1\n")]);
    let mut app = App::start(&place, &[]);
    for (message, code, id) in [
        (&b"x"[..], "-32700", None),
        (b"[1]", "-32700", None),
        (b"{\"id\": 7, \"method\": ", "-32700", None),
        (b"{\"id\":7,\"method\":\"x\xff\"}", "-32700", Some("7")),
        (br#"{"id":7,"method":"\ud83c"}"#, "-32700", Some("7")),
        (br#"{"id":{},"method":"tools/list"}"#, "-32600", None),
        (br#"{"id":7,"method":"tools/list"}"#, "-32602", Some("7")),
        (
            br#"{"id":7,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28"}}}"#,
            "-32602",
            Some("7"),
        ),
        (
            br#"{"id":7,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"1900-01-01"}}}"#,
            "-32022",
            Some("7"),
        ),
    ] {
        app.send(message);
        let answer = app.line();
        let json = read_json(&answer);
        assert_eq!(json.get("error").get("code").number(), code, "{answer}");
        assert_eq!(answer.contains("\"id\":"), id.is_some(), "{answer}");
        if let Some(id) = id {
            assert_eq!(json.get("id").number(), id);
        }
    }
    // nothing answers these
    for message in [
        "",
        "\r",
        r#"{"method":"notifications/x"}"#,
        r#"{"id":null,"method":"x"}"#,
        r#"{"id":1,"result":{}}"#,
    ] {
        app.send(message);
    }
    app.send([br#"{"id":8,"x":""#.as_slice(), &vec![b'y'; 20 << 20], b"\"}"].concat());
    assert!(app.line().contains("too large"));
    app.send(format!("{{\"id\":9,\"method\":\"nothing\",\"params\":{{{NOW}}}}}\r"));
    assert_eq!(app.answer().get("error").get("code").number(), "-32601");
    app.send(format!(
        r#"{{"id":10,"method":"tools/call","params":{{{NOW},"name":"rm"}}}}"#
    ));
    assert_eq!(app.answer().get("error").get("code").number(), "-32602");
    for (tool, arguments, words) in [
        ("find", "{}", "file is missing"),
        ("find", "[]", "not a map"),
        ("find", r#"{"file":3}"#, "file has to be a text"),
        ("find", r#"{"file":"-"}"#, "the name of a file"),
        ("find", r#"{"file":"--help"}"#, "there is no file"),
        ("find", r#"{"file":"a.yml","where":"x"}"#, "where has to be a list"),
        ("find", r#"{"name":"a.yml"}"#, "there is no argument name"),
        ("find", r#"{"file":"no.yml"}"#, "there is no file no.yml"),
    ] {
        app.call(tool, arguments).fails(words);
    }
    assert_eq!(app.bye(), (Some(0), String::new()));
}

#[test]
fn wrong_changes_say_what_is_missing() {
    let place = Workplace::new(&[("a.yml", "a: 1\n")]);
    let mut app = App::start(&place, &["--write"]);
    for (changes, words) in [
        ("[]", "nothing to do"),
        ("[3]", "a map with op and path"),
        (r#"[{"op":"set","path":"a"}]"#, "value is missing"),
        (r#"[{"op":"sett","path":"a","value":1}]"#, "set, delete or rename"),
        (r#"[{"op":"delete","path":"a","value":1}]"#, "takes no value"),
        (r#"[{"op":"rename","path":"a","value":1}]"#, "the new name as a text"),
        (r#"[{"op":"set","value":1}]"#, "path is missing"),
        (r#"[{"op":"set","path":"b.c","value":1}]"#, "\"create\": true adds"),
    ] {
        let called = app.call("change", &format!(r#"{{"file":"a.yml","changes":{changes}}}"#));
        called.fails(words);
        assert!(!called.all().contains("--create"), "{called:?}");
    }
    assert_eq!(place.read("a.yml"), "a: 1\n");
}

#[test]
fn an_answer_never_gets_too_large() {
    let long: String = (0..2000)
        .map(|number| format!("k{number}:\n  text: {}\n", "x".repeat(50)))
        .collect();
    let place = Workplace::new(&[("a.yml", &long)]);
    let mut app = App::start(&place, &["--write"]);
    let found = app.call("find", r#"{"file":"a.yml"}"#);
    assert!(found.texts[0].len() <= 50_000, "{}", found.texts[0].len());
    let shown = found.json().list().len();
    assert_eq!(found.json().list()[1].get("path").text(), "k1");
    assert!(
        found.texts[1].contains(&format!("{} more are left out", 2000 - shown)),
        "{}",
        found.texts[1]
    );
    let changed = app.call("change", &set("a.yml", "[*].text", "\"z\""));
    assert!(
        changed.all().contains("2000 values changed") && changed.all().len() < 500,
        "{changed:?}"
    );
    assert_eq!(place.read("a.yml").matches("text: z\n").count(), 2000);
}

#[test]
fn a_cancelled_call_gets_no_answer_and_a_change_comes_to_its_end() {
    let place = Workplace::new(&[("a.yml", "a: 1\n")]);
    let mut app = App::start(&place, &["--write"]);
    let call = |id: usize, tool: &str, arguments: &str| {
        format!(r#"{{"id":{id},"method":"tools/call","params":{{{NOW},"name":"{tool}","arguments":{arguments}}}}}"#)
    };
    let all: Vec<String> = (1..=5).map(|id| call(id, "find", r#"{"file":"a.yml"}"#)).collect();
    let cancel = |id: usize| format!(r#"{{"method":"notifications/cancelled","params":{{"requestId":{id}}}}}"#);
    app.send([all.join("\n"), cancel(3), cancel(5), cancel(99)].join("\n"));
    for id in ["1", "2", "4"] {
        assert_eq!(app.answer().get("id").number(), id);
    }
    app.send(call(6, "change", &set("a.yml", "a", "2")));
    assert_eq!(app.bye(), (Some(0), String::new()));
    assert_eq!(place.read("a.yml"), "a: 2\n");
}

#[test]
fn it_needs_a_folder() {
    let place = Workplace::new(&[("a.yml", "a: 1\n")]);
    place.run(&["mcp"]).says(2, &["--folder is missing"]);
    place
        .run(&["mcp", "--folder", "no"])
        .says(2, &["there is no folder no"]);
    place
        .run(&["mcp", "--folder", "a.yml"])
        .says(2, &["there is no folder a.yml"]);
}
