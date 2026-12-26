//! `confq --library`, with which the modules for Python and JavaScript ask the program.

#[cfg(test)]
mod workplace;

use confq_core::json::string;
use confq_core::{Path, parse, parse_only_json};
use workplace::{COMPOSE, Ran, Workplace};

const HELM: &str =
    "{{- if .Values.on }}\nimage: x # page\nport: {{ .Values.port | default \"hunter2\" }}\n{{- end }}\n";
const STREAM: &str = "kind: Deployment\nmetadata: {name: web}\nreplicas: 1\n---\nkind: Service\nmetadata: {name: web}\nport: 80\n\
                      ---\nreplicas: 2\n";
const SHARED: &str = "x: &x\n  image: a # one\n  user: &user me\nweb:\n  <<: *x\n  port: 80\ndb: *x\nowner: *user\n";

/// An answer of the program.
#[derive(Debug)]
struct Json(String);

#[cfg(test)]
impl Json {
    /// A text without its quotes, everything else as it is.
    #[track_caller]
    fn at(&self, path: &str) -> String {
        let tree = parse(&self.0);
        match tree.get(0, &path.parse::<Path>().unwrap()) {
            Ok(shown) => shown.single.unwrap_or(shown.text),
            Err(problem) => panic!("{problem} in {}", self.0),
        }
    }

    fn has(&self, path: &str) -> bool {
        parse(&self.0).find(0, &path.parse::<Path>().unwrap()).is_ok()
    }

    /// The message of the error, or the ones of all notes.
    fn messages(&self) -> Vec<String> {
        if self.has("error") {
            return vec![self.at("error.message")];
        }
        let numbers = (0..).take_while(|number| self.has(&format!("notes[{number}]")));
        numbers
            .map(|number| self.at(&format!("notes[{number}].message")))
            .collect()
    }

    #[track_caller]
    fn fails(&self, message: &str, line: &str, is_missing: bool) {
        assert_eq!(self.at("error.message"), message);
        assert_eq!(self.at("error.line"), line, "{message}");
        assert_eq!(self.at("error.code") == "missing", is_missing, "{message}");
    }
}

fn request(language: &str, fields: &str) -> String {
    let version = env!("CARGO_PKG_VERSION");
    format!("{{\"version\": \"{version}\", \"language\": \"{language}\", {fields}}}")
}

fn send(place: &Workplace, language: &str, fields: &str) -> Ran {
    place.run_with(&request(language, fields), &["--library"])
}

/// The answer is one line of JSON and all that the program says.
#[track_caller]
fn ask_in(language: &str, place: &Workplace, fields: &str) -> Json {
    let ran = send(place, language, fields);
    assert_eq!((ran.code, ran.messages.as_str()), (0, ""), "{fields}");
    assert_eq!(ran.output.matches('\n').count(), 1, "{}", ran.output);
    assert!(parse_only_json(&ran.output).problems().is_empty(), "{}", ran.output);
    Json(ran.output)
}

/// Asks as Python. JavaScript gets the same messages in its own words.
#[track_caller]
fn ask(place: &Workplace, fields: &str) -> Json {
    let answer = ask_in("python", place, fields);
    if !fields.contains("\"do\": \"save\"") {
        let in_javascript = |message: String| {
            let names = [("create", "create"), ("parse", "parse"), ("change_type", "changeType")];
            let words = names.iter().fold(message, |message, (python, javascript)| {
                message.replace(&format!("{python}=True"), &format!("{{ {javascript}: true }}"))
            });
            words
                .replace("such as document=1:", "such as { document: 1 }:")
                .replace("pass True or False", "pass true or false")
                .replace("pass a dict", "pass an object")
                .replace("a list of dicts", "a list of objects")
        };
        let expected: Vec<String> = answer.messages().into_iter().map(in_javascript).collect();
        assert_eq!(ask_in("javascript", place, fields).messages(), expected, "{fields}");
    }
    answer
}

/// A question about a text. The document is JSON.
#[track_caller]
fn question(task: &str, text: &str, document: &str, more: &str) -> Json {
    let text = string(text);
    ask(
        &Workplace::new(&[]),
        &format!("\"do\": \"{task}\", \"file\": \"a.yml\", \"text\": {text}, \"document\": {document}, {more}"),
    )
}

#[track_caller]
fn get(text: &str, path: &str) -> Json {
    question("get", text, "null", &format!("\"path\": {}", string(path)))
}

fn paths(text: &str, path: &str) -> Json {
    question("paths", text, "null", &format!("\"path\": {}", string(path)))
}

/// `arguments` are the ones of Python, such as `parse=True`.
#[track_caller]
fn change_in(document: &str, text: &str, steps: &[String], arguments: &str) -> Json {
    let [creates, parses, changes_type] =
        ["create", "parse", "change_type"].map(|word| arguments.contains(&format!("{word}=True")));
    let steps = steps.join(", ");
    let more =
        format!("\"steps\": [{steps}], \"create\": {creates}, \"parse\": {parses}, \"change_type\": {changes_type}");
    question("change", text, document, &more)
}

#[track_caller]
fn change(text: &str, steps: &[String], arguments: &str) -> Json {
    change_in("null", text, steps, arguments)
}

/// A step with a value in JSON.
fn set(path: &str, value: &str) -> String {
    format!("{{\"set\": {}, \"value\": {value}}}", string(path))
}

fn set_text(path: &str, value: &str) -> String {
    set(path, &string(value))
}

fn delete(path: &str) -> String {
    format!("{{\"delete\": {}}}", string(path))
}

fn save(place: &Workplace, file: &str, before: &str, text: &str) -> Json {
    let (file, before, text) = (string(file), string(before), string(text));
    let fields = format!("\"file\": {file}, \"text\": {text}, \"before\": {before}, \"document\": null");
    ask(place, &format!("\"do\": \"save\", {fields}"))
}

#[test]
fn a_script_changes_values_and_saves_the_file() {
    let steps = [
        set_text("services.web.image", "nginx:1.29"),
        set("services.web.replicas", "4"),
        set_text("services[*].restart", "no"),
        delete("services.web.ports[0]"),
        // each step sees the text after the one before it
        delete("services.web.ports[0]"),
        delete("services.web.environment"),
    ];
    let changed = change(COMPOSE, &steps, "");
    let expected = "# demo\nservices:\n  web:\n    image: 'nginx:1.29' # the page\n    ports: []\n\n    replicas: 4\n    \
                    restart: \"no\"\n  db:\n    image: postgres\n    restart: \"no\"\n";
    assert_eq!(changed.at("text"), expected);
    let place = Workplace::new(&[("compose.yml", COMPOSE)]);
    assert_eq!(save(&place, "compose.yml", COMPOSE, expected).0, "{\"notes\": []}\n");
    assert_eq!(place.read("compose.yml"), expected);
    assert_eq!(place.names(), ["compose.yml"]);
}

#[test]
fn the_program_makes_the_same_changes() {
    let (windows, marked) = (COMPOSE.replace('\n', "\r\n"), format!("\u{feff}{COMPOSE}"));
    let of_compose = [
        "services.web.image",
        "services.web.ports[1]",
        "services[*].image",
        "services.db",
    ];
    let mut count = 0;
    for (text, paths) in [
        (
            COMPOSE,
            vec![
                "services.web.ports[+]",
                "services.new",
                "services.web.imgae",
                "services.a.b",
                "services.web",
            ],
        ),
        (&windows, of_compose.to_vec()),
        (&marked, of_compose.to_vec()),
        (HELM, vec!["image", "port", "new"]),
        (STREAM, vec!["replicas", "port", "kind", "[*].name", "metadata.name"]),
        (
            SHARED,
            vec!["web.image", "web.port", "x.image", "x.user", "db", "owner", "[*].image"],
        ),
        (
            "{\"web\": {\"image\": \"a\", \"port\": 80}}\n",
            vec!["web.image", "web.port", "web.new", "web"],
        ),
        ("# nothing\n", vec!["a", "a.b"]),
    ] {
        let place = Workplace::new(&[]);
        let program = |arguments: &[&str]| {
            let ran = place.run_with(text, arguments);
            (ran.code == 0).then_some(ran.output)
        };
        let mut check = |answer: &Json, arguments: &[&str]| {
            let expected = program(arguments);
            count += usize::from(expected.is_some());
            let found = answer.has("text").then(|| answer.at("text"));
            assert_eq!(found, expected, "{arguments:?} in {text}: {}", answer.0);
        };
        for path in paths {
            check(&change(text, &[delete(path)], ""), &["delete", "-", "--", path]);
            for value in ["no", "3.10", "nginx:1.29", "one\ntwo\n", "{{ x }}", "[1, 2] # c"] {
                for (argument, flag) in [("change_type=True", "--text"), ("parse=True", "--yaml")] {
                    let answer = change(text, &[set_text(path, value)], argument);
                    check(&answer, &["set", "-", flag, "--", path, value]);
                }
            }
            for value in ["7", "null"] {
                let answer = change(text, &[set(path, value)], "create=True, change_type=True");
                check(&answer, &["set", "-", "--yaml", "--create", "--", path, value]);
            }
            let exact: Path = path.parse().unwrap_or_default();
            let pointer = path.replace(['.', '['], "/").replace(']', "");
            // a patch is always for the first document
            if exact.is_empty() || text == STREAM || parse(text).find(0, &exact).is_err() {
                continue;
            }
            for value in [r#"[1, "no", {"a": []}]"#, r#"{"a": {"b": "3.10"}, "c": [[1]]}"#] {
                let patch = format!(r#"[{{"op": "replace", "path": "/{pointer}", "value": {value}}}]"#);
                place.write("patch.json", &patch);
                check(&change(text, &[set(path, value)], ""), &["patch", "-", "patch.json"]);
            }
        }
    }
    assert!(count > 250, "{count} changes");
}

#[test]
fn the_type_of_a_value_decides_how_it_is_written() {
    for (value, expected) in [
        ("\"no\"", "\"no\""),
        ("\"3.10\"", "\"3.10\""),
        ("\"\"", "\"\""),
        ("\"nginx:1.29\"", "nginx:1.29"),
        ("3.5", "3.5"),
        ("true", "true"),
        ("null", "null"),
        ("1e-05", "1.0e-05"),
        ("1e+16", "1.0e+16"),
        ("[]", "[]"),
        (
            "[1e-05, \"on\", {\"a\": 2.5E3}]",
            "\n  - 1.0e-05\n  - \"on\"\n  - a: 2.5e+3",
        ),
    ] {
        let expected = format!("a: 1\nb: {expected}\n").replace("b: \n", "b:\n");
        assert_eq!(change("a: 1\n", &[set("b", value)], "").at("text"), expected);
    }
    let digits = "9".repeat(5000);
    let long = change("a: 1\n", &[set("a", &digits)], "").at("text");
    assert_eq!(long, format!("a: {digits}\n"));
    assert_eq!(get(&long, "a").0, format!("{{\"value\": {digits}}}\n"));
    let in_brackets = change("a: {b: 1, c: 2} # x\n", &[set("a.b", "[1, {\"d\": \"no\"}]")], "");
    assert_eq!(in_brackets.at("text"), "a: {b: [1, {d: \"no\"}], c: 2} # x\n");
    let as_yaml = change("a: 1\n", &[set_text("a", "[x, 2] # c")], "parse=True");
    assert_eq!(as_yaml.at("text"), "a: [x, 2] # c\n");
    change("a: 1\n", &[set("a", "2")], "parse=True").fails(
        "a.yml: parse=True reads a text as YAML, and the new value is no text",
        "null",
        false,
    );
}

#[test]
fn a_path_can_be_a_list_of_keys() {
    let text = "a.b:\n  \"x\\\"y\": [1, {80: p, '*': s, \"\": e, \"it's\": q}]\n";
    for (path, expected) in [
        (r#"["a.b", "x\"y", 0]"#, "1"),
        (r#"["a.b", "x\"y", 1, 80]"#, "p"),
        (r#"["a.b", "x\"y", "1", "80"]"#, "p"),
        (r#"["a.b", "x\"y", 1, "*"]"#, "s"),
        (r#"["a.b", "x\"y", 1, ""]"#, "e"),
        (r#"["a.b", "x\"y", 1, "it's"]"#, "q"),
    ] {
        let answer = question("get", text, "null", &format!("\"path\": {path}"));
        assert_eq!(answer.at("value"), expected, "{path}");
    }
    let whole = question("paths", text, "null", "\"path\": []");
    assert_eq!(whole.at("entries[1].path"), "\"a.b\".\"x\\\"y\"[1].80");
    let steps = [
        r#"{"set": ["a.b", "new.key"], "value": "[*]"}"#.to_string(),
        r#"{"delete": ["a.b", "x\"y"]}"#.to_string(),
    ];
    assert_eq!(change(text, &steps, "").at("text"), "a.b:\n  new.key: \"[*]\"\n");
    let toml = "[target.'cfg(unix)']\nlibc = \"1\"\n";
    let answer = in_toml("get", toml, r#""path": ["target", "cfg(unix)", "libc"]"#);
    assert_eq!(answer.at("value"), "1");
    let missing = question("get", text, "null", r#""path": ["a.b", 7]"#);
    assert!(missing.at("error.message").contains("there is nothing at \"a.b\".7"));
}

#[test]
fn a_note_says_that_a_tag_stays() {
    let text = "pass: !ENV PASS # why\nn: !!str 5\nl: !own [1]\n";
    let answer = change(text, &[set_text("pass", "hunter2"), set_text("n", "6")], "");
    assert_eq!(answer.at("text"), "pass: !ENV hunter2 # why\nn: !!str 6\nl: !own [1]\n");
    let note = "a.yml: the tag in front of the old value stays, set with parse=True writes the new value without it";
    assert_eq!(answer.messages(), [note]);
    assert_eq!(answer.at("notes[0].line"), "1");
    let answer = change(text, &[set_text("pass", "x")], "parse=True");
    assert_eq!(answer.at("text"), text.replace("!ENV PASS", "x"));
    assert!(!answer.messages().contains(&note.to_string()));
}

#[test]
fn a_text_over_several_lines_keeps_them() {
    let text = "a: 1\n";
    let answer = change(text, &[set_text("a", "one\ntwo")], "change_type=True");
    assert_eq!(answer.at("text"), "a: |-\n  one\n  two\n");
    assert!(answer.messages().is_empty());
    // what source gives can go back in
    let answer = change(text, &[set_text("a", "one\ntwo")], "parse=True");
    assert_eq!(answer.at("text"), "a: one\n  two\n");
    let note = "a.yml: YAML joins the lines of the new value, because there is no | in front of them";
    assert_eq!(answer.messages(), [note]);
}

#[test]
fn a_note_names_a_new_key_that_the_program_does_not_know() {
    let text = "kind: Service\napiVersion: v1\nspec:\n  type: ClusterIP\n";
    let steps = [set("spec.prots", "[]"), set("spec.type", "\"NodePort\"")];
    let answer = change(text, &steps, "");
    assert_eq!(
        answer.messages(),
        [
            "a.yml: spec.prots is a new key",
            "a.yml: Service does not know spec.prots, did you mean ports",
        ]
    );
    assert_eq!(answer.at("notes[1].line"), "5");
    // a text can come from a stranger, so the schema that it names is not read
    let place = Workplace::new(&[(
        "schema.json",
        r#"{"properties": {"hunter2": {}}, "additionalProperties": false}"#,
    )]);
    let text = string("# $schema: schema.json\nkind: Service\napiVersion: v1\n");
    let step = set("hunter", "1");
    let more = format!("\"steps\": [{step}], \"create\": true, \"parse\": false, \"change_type\": false");
    let fields = format!("\"do\": \"change\", \"file\": \"a.yml\", \"text\": {text}, \"document\": null, {more}");
    assert_eq!(ask(&place, &fields).messages(), ["a.yml: hunter is a new key"]);
}

#[test]
fn a_markdown_page_has_its_yaml_at_the_top() {
    let page = "---\ntitle: Hello # one\ntags: [a]\n---\n# Hello\n\nport: {\n";
    let on_page = |task: &str, text: &str, more: &str| {
        let text = string(text);
        ask(
            &Workplace::new(&[]),
            &format!("\"do\": \"{task}\", \"file\": \"page.md\", \"text\": {text}, \"document\": null, {more}"),
        )
    };
    let title = on_page("get", page, r#""path": "title""#);
    assert_eq!(title.at("value"), "Hello");
    let steps = [set_text("title", "New"), set_text("tags[+]", "b"), set("draft", "true")].join(", ");
    let steps = format!("\"steps\": [{steps}], \"create\": false, \"parse\": false, \"change_type\": false");
    let changed = on_page("change", page, &steps);
    let expected = "---\ntitle: New # one\ntags: [a, b]\ndraft: true\n---\n# Hello\n\nport: {\n";
    assert_eq!(changed.at("text"), expected);
    let without = on_page("get", "# Hello\n", r#""path": "title""#);
    without.fails("page.md: this Markdown file has no YAML at the top", "null", false);
}

#[test]
fn a_change_of_the_type_or_of_a_whole_map_needs_change_type() {
    let text = "n: 3\nd: 2026-01-02\nw: true\nr: no\ne:\nm: {a: 1, b: 2}\nl:\n  - 1\nf: {}\nx: &x 4\ny: *x\nt: '5'\n";
    let is_a_text = |what: &str| {
        let way_out = match what.rsplit(' ').next() {
            Some("number") => "so pass a number, or a text with change_type=True",
            Some("false") => "so pass True or False, or a text with change_type=True",
            _ => "set with parse=True writes a date, and change_type=True a text",
        };
        format!("{what} and the new value is a text, {way_out}")
    };
    let is_single =
        |what: &str| format!("{what} and a single value would replace all of it, only change_type=True allows that");
    for (path, value, expected) in [
        ("n", "\"3\"", is_a_text("n is a number")),
        ("d", "\"2026-01-03\"", is_a_text("d is a date") + " (line 2)"),
        ("w", "\"false\"", is_a_text("w is true or false") + " (line 3)"),
        ("y", "\"4\"", is_a_text("y is a number") + " (line 11)"),
        ("m", "\"4\"", is_single("m is a map with 2 keys") + " (line 6)"),
        ("m", "null", is_single("m is a map with 2 keys") + " (line 6)"),
        ("l", "7", is_single("l is a list with 1 item") + " (line 7)"),
        ("", "\"x\"", is_single("the document is a map with 11 keys")),
    ] {
        let answer = change(text, &[set(path, value)], "");
        assert_eq!(answer.messages(), [format!("a.yml: {expected}")], "{path}");
        assert_ne!(answer.at("error.code"), "missing");
        let replaced = change(text, &[set(path, value)], "change_type=True");
        assert_eq!(get(&replaced.at("text"), path).0, format!("{{\"value\": {value}}}\n"));
        if value.starts_with('"') {
            let allowed = change(text, &[set(path, value)], "parse=True");
            assert!(allowed.has("text"), "{path}: {}", allowed.0);
        }
    }
    let action = change("a: {{ name }}\n", &[set_text("a", "x")], "");
    assert_eq!(
        action.messages(),
        [format!("a.yml: {}", is_single("a is a template action"))]
    );
    let every = change("a: {p: x}\nb: {p: 1}\n", &[set_text("[*].p", "y")], "");
    assert_eq!(
        every.messages(),
        [format!("a.yml: {}", is_a_text("b.p is a number") + " (line 2)")]
    );
    for (path, value, expected) in [
        ("r", "\"always\"", "r: always\n"),
        ("e", "\"x\"", "e: x\n"),
        ("f", "\"x\"", "f: x\n"),
        ("n", "4.5", "n: 4.5\n"),
        ("w", "null", "w: null\n"),
        ("t", "6", "t: 6\n"),
        ("m", "{\"c\": 1}", "m:\n  c: 1\n"),
        ("l", "[]", "l: []\n"),
    ] {
        let answer = change(text, &[set(path, value)], "");
        assert!(answer.at("text").contains(expected), "{path}: {}", answer.0);
    }
}

#[test]
fn get_gives_values_and_source_gives_the_text() {
    let text = "a: 'x # y'\nb: 010\nc: 1.10\nd: False\ne: ~\nf:\ng: {h: 1} # c\ni:\n  - 1\n  # two\n  - 2\nj: |\n  one\n  two\n\
                k: 2026-01-02\nl: no\nm: !!int '3'\nn: *l\no: &o 0x1F\np: *o\nq: '3'\nr: !!float 3\ns: 1e3\n\
                t: 340282366920938463463374607431768211456\n";
    for (path, value, source) in [
        ("a", "\"x # y\"", "'x # y'"),
        ("b", "10", "010"),
        ("c", "1.1", "1.10"),
        ("d", "false", "False"),
        ("e", "null", "~"),
        ("f", "null", ""),
        ("g", "{\"h\": 1}", "{h: 1}"),
        ("i", "[1, 2]", "- 1\n# two\n- 2\n"),
        ("i[1]", "2", "2"),
        ("j", "\"one\\ntwo\\n\"", "|\n  one\n  two\n"),
        ("k", "\"2026-01-02\"", "2026-01-02"),
        ("l", "\"no\"", "no"),
        ("m", "3", "!!int '3'"),
        ("p", "31", "0x1F"),
        ("q", "\"3\"", "'3'"),
        ("r", "3.0", "!!float 3"),
        ("s", "1000.0", "1e3"),
        (
            "t",
            "340282366920938463463374607431768211456",
            "340282366920938463463374607431768211456",
        ),
    ] {
        assert_eq!(get(text, path).0, format!("{{\"value\": {value}}}\n"), "{path}");
        let path_only = format!("\"path\": {}", string(path));
        assert_eq!(question("source", text, "null", &path_only).at("source"), source);
        // so that a script can copy it
        if !source.is_empty() {
            for start in ["z: 1\n", "z: {}\n"] {
                let copied = change(&format!("{text}{start}"), &[set_text("z", source)], "parse=True").at("text");
                assert_eq!(get(&copied, "z").0, get(text, path).0, "{copied}");
            }
        }
    }
    get(text, "[*]").fails(
        "a.yml: [*] means several values and get gives only one, paths lists all of them",
        "null",
        false,
    );
    get(text, "n").fails("a.yml: n: an alias has no anchor before it", "18", false);
    let odd = "a: [.inf, -.INF, .nan]\n8080: {<<: {x: 1}}\n";
    let fields = format!("\"file\": null, \"text\": {}, \"document\": null", string(odd));
    let ran = send(
        &Workplace::new(&[]),
        "python",
        &format!("\"do\": \"get\", \"path\": \"\", {fields}"),
    );
    assert_eq!(
        ran.output,
        "{\"value\": {\"a\": [Infinity, -Infinity, NaN], \"8080\": {\"x\": 1}}}\n"
    );
    get(text, "g.x").fails("a.yml: there is nothing at g.x: the keys are h (line 7)", "7", true);
    get("{{- define \"x\" }}\nq: hunter2: hunter2\n{{- end }}\n", "a").fails(
        "a.yml: the definition around line 2 cannot be read",
        "2",
        false,
    );
    // the name of the key has the word "line" in it
    let message = "a.yml: pipeline is a number and the new value is a text, so pass a number, or a text with change_type=True (line 2)";
    change("a: 1\npipeline: 1\n", &[set_text("pipeline", "2")], "").fails(message, "2", false);
    get("", "g").fails("a.yml: the file is empty", "null", true);
    get("# nothing\n", "g").fails("a.yml: the file has no keys and no values", "null", true);
}

#[test]
fn a_key_with_a_dot_is_not_missing() {
    let text = "m:\n  a.b/c: 1\n  x: {y: 1}\n";
    let message =
        "a.yml: there is nothing at m.a: there is a key \"a.b/c\", write it in double quotes because of the dot";
    get(text, "m.a.b/c").fails(&format!("{message} (line 2)"), "2", false);
    for arguments in ["", "create=True"] {
        let answer = change(text, &[set("m.a.b/c", "2")], arguments);
        assert!(answer.messages()[0].starts_with(message), "{}", answer.0);
        assert!(!answer.0.contains("create"), "{}", answer.0);
        assert_ne!(answer.at("error.code"), "missing");
    }
    change(text, &[delete("m.a.b/c")], "").fails(&format!("{message} (line 2)"), "2", false);
    for path in ["m.x.a.b", "m.b.c", "m.\"a.b\".c"] {
        assert!(change(text, &[set(path, "2")], "create=True").has("text"), "{path}");
    }
}

#[test]
fn a_template_action_is_no_map() {
    let text = "a: {{ .x }}\nb: [1, {{ .y }}]\nc: 1\nd: {{e: 1}: 2}\n";
    let action = |line: usize| {
        format!(
            "a.yml: a template action on line {line} belongs to this value, so only the template decides what it is"
        )
    };
    for (path, line) in [("a", 1), ("b", 2), ("", 1), ("b[1]", 2)] {
        get(text, path).fails(&action(line), &line.to_string(), false);
    }
    assert_eq!(
        (get(text, "c").at("value"), get(text, "b[0]").at("value")),
        ("1".into(), "1".into())
    );
    assert!(get(text, "d").has("value"));
    let source = question("source", text, "null", "\"path\": \"a\"").at("source");
    assert_eq!(source, "{{ .x }}");
    // one of them does not stop the whole list
    let behind_aliases = "a: &a {{ .x }}\nb: &b {c: {{ .y }}}\nd: *a\ne: *b\nf: 1\n";
    let listed = paths(behind_aliases, "");
    let values = [2, 3, 4].map(|number| listed.at(&format!("entries[{number}].value")));
    assert_eq!(values, ["{{ .x }}", "{c: {{ .y }}}", "1"]);
}

#[test]
fn a_map_has_the_keys_from_its_merge_keys() {
    let text = "a: &a {x: 1, y: 2}\nb: &b {y: 3, z: 4}\nc:\n  y: 5\n  <<: [*a, *b]\n  w: *a\nd: {<<: 7}\ne: {x: 1, \"x\": 2}\nf:\n  <<: *a\n  <<: *b\n";
    assert_eq!(
        get(text, "c").at("value"),
        "{\"x\": 1, \"z\": 4, \"y\": 5, \"w\": {\"x\": 1, \"y\": 2}}"
    );
    get(text, "d").fails("a.yml: a merge key << has no map (line 7)", "7", false);
    get(text, "e").fails("a.yml: the key \"x\" appears twice (line 8)", "8", false);
    // programs read it differently, so the command prints no JSON either
    get(text, "f").fails("a.yml: the merge key << appears twice (line 11)", "11", false);
    // each line doubles the work
    let mut endless = "a0: &a0 {x: 1}\n".to_string();
    for number in 1..60 {
        let before = number - 1;
        endless.push_str(&format!("a{number}: &a{number} {{<<: [*a{before}, *a{before}]}}\n"));
    }
    let start = std::time::Instant::now();
    let answer = get(&endless, "a59").at("error.message");
    assert!(answer.contains("the aliases would become more than 10 MiB"), "{answer}");
    let template = format!("{{{{- if .x }}}}\n{endless}{{{{- end }}}}\n");
    let answer = get(&template, "a59").at("error.message");
    assert!(answer.contains("too large"), "{answer}");
    let deep = format!("a: {}1{}\n", "[".repeat(1000), "]".repeat(1000));
    let answer = get(&deep, "a").at("error.message");
    assert!(answer.contains("too deep"), "{answer}");
    assert!(start.elapsed().as_secs() < 20);
}

#[test]
fn a_very_deep_value_is_refused_also_with_a_small_stack() {
    let place = Workplace::new(&[]);
    let list = |levels: usize| format!("{}1{}", "[".repeat(levels), "]".repeat(levels));
    assert_eq!(get(&list(100), "").at("value"), list(100));
    assert!(get(&list(101), "").at("error.message").contains("too deep to read"));
    let toml = in_toml("get", &format!("a = {}\n", list(51)), "\"path\": \"a\"");
    toml.fails("a.toml: more than 50 tables are in each other (line 1)", "1", false);
    for levels in [1000, 10_000] {
        let around = |start: &str, end: &str| format!("a: {}1{}\n", start.repeat(levels), end.repeat(levels));
        let chain = |link: &str| {
            let lines =
                (1..=300).map(|line| format!("x{line}: &x{line} {}\n", link.replace('0', &(line - 1).to_string())));
            format!("x0: &x0 {{b: 1}}\n{}a: *x300\n", lines.collect::<String>())
        };
        for text in [
            around("[", "]"),
            around("{a: ", "}"),
            chain("[*x0]"),
            chain("{<<: *x0}"),
        ] {
            let fields = format!(
                "\"do\": \"get\", \"file\": null, \"document\": null, \"path\": \"a\", \"text\": {}",
                string(&text)
            );
            let ran = place.run_with_small_stack(&request("python", &fields), &["--library"]);
            ran.says(0, &[]);
            assert!(ran.output.contains("too deep to read"), "{}", ran.output);
        }
    }
}

#[test]
fn a_value_that_is_there_already_changes_nothing() {
    let text = "a: 1.10\nb: 0x1F\nc: 2026-01-02\nd: True\ne:\nf: &f 1.10\ng: *f\nh: yes\n";
    for path in ["a", "b", "c", "d", "e", "f", "g"] {
        let answer = get(text, path).0;
        let value = answer
            .trim_end()
            .strip_prefix("{\"value\": ")
            .unwrap()
            .strip_suffix('}')
            .unwrap();
        let changed = change(text, &[set(path, value)], "");
        assert_eq!(
            (changed.at("text"), changed.at("notes")),
            (text.into(), "[]".into()),
            "{path}"
        );
    }
    for (path, value, line) in [
        ("a", "1.2", "a: 1.2"),
        ("a", "1", "a: 1"),
        ("d", "false", "d: false"),
        ("h", "\"yes\"", "h: \"yes\""),
    ] {
        let changed = change(text, &[set(path, value)], "").at("text");
        assert!(changed.lines().any(|found| found == line), "{changed}");
    }
}

const WEB: &str = "web:\n  image: a:1 # one\n  size: 1.10\n  restart: no\n  env: {A: x, B: y}  # two\n  ports:\n    - 80 # http\n  \
                   pass: !ENV PASS\ne:\nl: [1]\n";

#[track_caller]
fn update(text: &str, path: &str, values: &str, arguments: &str) -> Json {
    change(
        text,
        &[format!("{{\"update\": {path}, \"values\": {values}}}")],
        arguments,
    )
}

#[test]
fn an_update_gives_several_keys_their_values() {
    // what is the same stays as it is written, and new keys go to the end
    let all = r#"{"image": "a:2", "size": 1.1, "restart": "no", "env": {"A": "x", "B": "y"}, "ports": [80], "pass": "PASS",
                  "a.b": {"k": [1, "2"]}, "version": "3.10"}"#;
    let answer = update(WEB, r#""web""#, all, "");
    let new = "PASS\n  a.b:\n    k:\n      - 1\n      - \"2\"\n  version: \"3.10\"\n";
    assert_eq!(answer.at("text"), WEB.replace("a:1", "a:2").replace("PASS\n", new));
    let notes = ["a.yml: web.\"a.b\" is a new key", "a.yml: web.version is a new key"];
    assert_eq!(answer.messages(), notes);
    // a map in it is replaced and not joined
    let answer = update(WEB, r#"["web"]"#, r#"{"env": {"A": "z"}, "pass": "geheim"}"#, "");
    let expected = WEB
        .replace(" {A: x, B: y}  # two", "  # two\n    A: z")
        .replace("PASS", "geheim");
    assert_eq!(answer.at("text"), expected);
    assert!(
        answer
            .at("notes[0].message")
            .contains("the tag in front of the old value stays")
    );
    assert_eq!(
        update(WEB, r#""e""#, r#"{"a": 1}"#, "").at("text"),
        WEB.replace("e:\n", "e:\n  a: 1\n")
    );
    assert_eq!(
        update(WEB, "[]", r#"{"e": 5}"#, "").at("text"),
        WEB.replace("e:\n", "e: 5\n")
    );
    assert_eq!(update(WEB, r#""web""#, "{}", "").at("text"), WEB);
    let answer = update(WEB, r#""new.map""#, r#"{"a": 1, "b": 2}"#, "create=True");
    assert_eq!(answer.at("text"), format!("{WEB}new:\n  map:\n    a: 1\n    b: 2\n"));
    let two = "s:\n  a: {n: 1}\n  b: {n: 2, m: 3}\n";
    let answer = update(two, r#""s[*]""#, r#"{"n": 5, "m": 6}"#, "");
    assert_eq!(answer.at("text"), "s:\n  a: {n: 5, m: 6}\n  b: {n: 5, m: 6}\n");
}

#[test]
fn an_update_does_everything_or_nothing() {
    for (path, values, message, code) in [
        (
            r#""web""#,
            r#"{"image": "x", "size": "5"}"#,
            "web.size is a number and the new value is a text",
            "other-type",
        ),
        (
            r#""web""#,
            r#"{"image": "x", "ports": 5}"#,
            "web.ports is a list with 1 item",
            "other-type",
        ),
        (r#""web""#, r#"{"size": 2, "iamge": "x"}"#, "iamge", "missing"),
        (
            r#""l""#,
            r#"{"0": 5}"#,
            "a.yml: l is a list, and only a map has keys",
            "other-type",
        ),
        (
            r#""web.image""#,
            "{}",
            "a.yml: web.image is a single value, and only a map has keys",
            "other-type",
        ),
        (r#""cache""#, "{}", "there is nothing at cache", "missing"),
        (r#""cache.a""#, r#"{"b": 1}"#, "create=True adds all of it", "missing"),
    ] {
        let answer = update(WEB, path, values, "");
        assert_eq!(answer.at("error.code"), code, "{}", answer.0);
        assert!(answer.at("error.message").contains(message), "{}", answer.0);
    }
    // the words about create and replace are only there if they help
    for (text, path) in [
        ("a: 1\n", "a.b"),
        ("l: [{n: a}]\n", "l[n=x]"),
        ("l: [1]\n", "l[5]"),
        ("l: [1]\n", "l.x"),
    ] {
        let answer = update(text, &string(path), r#"{"v": 1}"#, "");
        assert!(
            answer.at("error.code") == "missing" && !answer.0.contains("create"),
            "{}",
            answer.0
        );
    }
    let merged = "b: &b {n: 5}\nw:\n  <<: *b\n";
    assert_eq!(update(merged, r#""w""#, r#"{"n": "x"}"#, "").at("error.code"), "alias");
    for text in ["", "# only\n"] {
        assert_eq!(
            update(text, "[]", r#"{"e": 1}"#, "").at("text"),
            format!("{text}e: 1\n")
        );
    }
    let answer = update(WEB, r#""web""#, r#"{"size": "5", "ports": 5}"#, "change_type=True");
    assert!(answer.at("text").contains("  size: \"5\"\n") && answer.at("text").contains("  ports: 5"));
}

#[test]
fn an_update_changes_one_map_of_one_document() {
    let values = r#"{"k": 5, "m": 6}"#;
    let two = "a: {k: 1}\n---\na: {m: 2}\n";
    for path in [r#""a""#, r#""""#] {
        let answer = update(two, path, values, "");
        assert_eq!(answer.at("error.code"), "several-places", "{}", answer.0);
    }
    let step = format!("{{\"update\": \"a\", \"values\": {values}}}");
    let answer = change_in("\"2\"", two, &[step], "");
    assert_eq!(answer.at("text"), "a: {k: 1}\n---\na: {m: 6, k: 5}\n");
    // only one of them has the map, and a key of the other one is no reason to change it
    let answer = update("b: 1\n---\na: {m: 2}\n", r#""a""#, values, "");
    assert_eq!(answer.at("text"), "b: 1\n---\na: {m: 6, k: 5}\n");
    let answer = update("- k: 1\n", r#""[+]""#, values, "create=True");
    let message = "a.yml: [+] is in a new item, and set adds it with all its keys at once";
    assert_eq!(
        (answer.at("error.message"), answer.at("error.code")),
        (message.into(), "wrong-path".into())
    );
}

#[test]
fn an_update_finds_its_map_only_once() {
    // the name chooses the item, and changes too
    let text = "c:\n  - name: web # main\n    image: a:1\n  - name: log\n";
    let answer = update(text, r#""c[name=web]""#, r#"{"name": "api", "image": "a:2"}"#, "");
    assert_eq!(answer.at("text"), text.replace("web", "api").replace("a:1", "a:2"));
    let chosen = STREAM.replace("web}", "web, a: 1}");
    let step = r#"{"update": "[**].metadata", "values": {"name": "api", "a": 2}}"#.to_string();
    let answer = change_in("\"Service/web\"", &chosen, &[step], "");
    let expected = chosen.replace(
        "Service\nmetadata: {name: web, a: 1}",
        "Service\nmetadata: {name: api, a: 2}",
    );
    assert_eq!(answer.at("text"), expected);
    // a line in an error is one of the text that the script has
    let answer = update(
        "a:\n  l: [1]\n  b: 1\n  b: 2\n",
        r#""a""#,
        r#"{"l": [1, 2, 3], "b": 3}"#,
        "",
    );
    assert!(
        answer.at("error.message").contains("on line 3 and on line 4"),
        "{}",
        answer.0
    );
    // two new keys are no typo of each other, and the key of a map can have no wrong dot
    let env = r#"{"http_proxy": "x", "https_proxy": "x"}"#;
    assert_eq!(
        update("a: 1\n", "[]", env, "").at("text"),
        "a: 1\nhttp_proxy: x\nhttps_proxy: x\n"
    );
    let labels = "app.kubernetes.io/name: x\n";
    for arguments in ["", "create=True"] {
        assert_eq!(
            update(labels, "[]", r#"{"app": "z"}"#, arguments).at("text"),
            format!("{labels}app: z\n")
        );
    }
    for path in [r#""l[+].e""#, r#""/l/-""#] {
        let answer = update("l: [{x: 1}]\n", path, r#"{"x": 2, "z": 1}"#, "create=True");
        assert_eq!(answer.at("error.code"), "wrong-path", "{}", answer.0);
    }
    let many = (0..30)
        .map(|number| format!("\"k{number}\": {number}"))
        .collect::<Vec<_>>()
        .join(", ");
    let answer = update("a: 1\n", r#""new.map""#, &format!("{{{many}}}"), "create=True");
    let lines: String = (0..30).map(|number| format!("    k{number}: {number}\n")).collect();
    assert_eq!(answer.at("text"), format!("a: 1\nnew:\n  map:\n{lines}"));
}

#[test]
fn an_update_gives_an_alias_its_own_value() {
    let text = "x: &b 1 # one\ny: *b\n";
    assert_eq!(
        update(text, "[]", r#"{"x": 2, "y": 1}"#, "").at("text"),
        "x: &b 2 # one\ny: 1\n"
    );
    assert_eq!(
        update(text, "[]", r#"{"x": 2, "y": 2}"#, "").at("text"),
        "x: &b 2 # one\ny: *b\n"
    );
    let text = "base: &a\n  restart: always\nweb:\n  <<: *a\n  image: x\n";
    let values = r#"{"base": {"restart": "never"}, "web": {"restart": "always", "image": "x"}}"#;
    let answer = update(text, "[]", values, "").at("text");
    assert_eq!(get(&answer, "").at("value"), values);
    // the last one is a key that only << has brought
    for (text, values) in [
        (
            "a:\n  env: &env {A: 1}\nb:\n  env: *env\n",
            r#"{"a": {"env": {"A": 2}}, "b": {"env": {"A": 2}}}"#,
        ),
        (
            "a:\n  env: &env {A: 1}\n  tag: 1\nb:\n  env: *env\n",
            r#"{"a": {"env": {"A": 1}, "tag": 2}, "b": {"env": {"A": 1}}}"#,
        ),
        (
            "a: &x 1\nb: {p: *x, q: &y 5}\nc: *y\n",
            r#"{"a": 2, "b": {"p": 1, "q": 5}, "c": 5}"#,
        ),
        ("c:\n  a: &b {f: 1}\n  <<: *b\n", r#"{"a": {"z": 1}, "f": 1}"#),
    ] {
        let path = if text.starts_with("c:") { r#""c""# } else { "[]" };
        let new = update(text, path, values, "").at("text");
        for key in ["a", "b", "c", "f"] {
            let wanted = question("get", values, "null", &format!("\"path\": \"{key}\""));
            let path = if text.starts_with("c:") {
                format!("c.{key}")
            } else {
                key.into()
            };
            if wanted.has("value") {
                assert_eq!(get(&new, &path).at("value"), wanted.at("value"), "{new}");
            }
        }
        assert_eq!(update(&new, path, values, "").at("text"), new);
    }
}

#[test]
fn an_update_of_all_entries_leaves_equal_values() {
    let text = "s:\n  a:\n    v: 1.10 # c\n    e: {x: 'q'}\n    d: 2026-01-02\n  b:\n    v: 2\n";
    let answer = update(
        text,
        r#""s[*]""#,
        r#"{"v": 1.1, "e": {"x": "q"}, "d": "2026-01-02"}"#,
        "",
    );
    let new = "    v: 1.1\n    e:\n      x: q\n    d: \"2026-01-02\"\n";
    assert_eq!(answer.at("text"), text.replace("    v: 2\n", new));
    let two = "s: {a: 1}\n---\ns: {a: {r: 1}, b: {}}\n";
    let step = r#"{"update": "s[*]", "values": {"r": 5}}"#.to_string();
    let answer = change_in("\"2\"", two, &[step], "");
    assert_eq!(answer.at("text"), "s: {a: 1}\n---\ns: {a: {r: 5}, b: {r: 5}}\n");
    // where the map is missing, and where << brings it
    let text = "a:\n  r: {c: 1}\nb:\n  x: 1\n";
    let answer = update(text, r#""[*].r""#, r#"{"c": 2}"#, "");
    assert_eq!(answer.at("error.code"), "missing");
    assert!(answer.at("error.message").contains("b.r"), "{}", answer.0);
    let answer = update(text, r#""[*].r""#, r#"{"c": 2, "m": 3}"#, "create=True");
    let expected = "a:\n  r: {c: 2, m: 3}\nb:\n  x: 1\n  r:\n    c: 2\n    m: 3\n";
    assert_eq!(answer.at("text"), expected);
    let text = "s:\n  base: &b\n    restart: always\n  web:\n    <<: *b\n    image: x\n";
    let answer = update(text, r#""s[*]""#, r#"{"restart": "never"}"#, "");
    assert_eq!(answer.at("text"), text.replace("always", "never"));
    // a key that one of them has is no typo in another one
    let text = "a: {http_proxy: x, https_proxy: x}\nb: {http_proxy: x}\n";
    let answer = update(text, r#""[*]""#, r#"{"https_proxy": "z"}"#, "");
    let expected = "a: {http_proxy: x, https_proxy: z}\nb: {http_proxy: x, https_proxy: z}\n";
    assert_eq!(answer.at("text"), expected);
    let nested = "spec:\n  n: 1\n  t:\n    spec: {n: 1}\n";
    let answer = update(nested, r#""[**].spec""#, r#"{"t": {"spec": {"n": 2}}}"#, "");
    let message = "a.yml: spec.t.spec is inside of spec, so both cannot get new values";
    assert_eq!(answer.messages(), [message]);
    let answer = update(nested, r#""[**].spec""#, r#"{"n": 2}"#, "");
    assert_eq!(answer.at("text"), nested.replace("n: 1", "n: 2"));
    let deep = "a:\n  r: {c: 1}\nb:\n  r: {m: 1}\n";
    let answer = update(deep, r#""[**].r""#, r#"{"c": 1, "m": 2}"#, "");
    assert_eq!(answer.at("text"), "a:\n  r: {c: 1, m: 2}\nb:\n  r: {m: 2, c: 1}\n");
}

#[test]
fn a_map_of_javascript_has_its_numbers_first() {
    let text = "r:\n  default: 1.10 # why\n  404: x\n  200: y\n";
    let step = r#"{"set": "r", "value": {"200": "y", "404": "x", "default": 1.1}}"#;
    let fields = format!(
        "\"do\": \"change\", \"file\": null, \"text\": {}, \"document\": null, \"steps\": [{step}], \"create\": false, \
         \"parse\": false, \"change_type\": false",
        string(text)
    );
    let place = Workplace::new(&[]);
    assert_eq!(ask_in("javascript", &place, &fields).at("text"), text);
    assert!(ask_in("python", &place, &fields).at("text") != text);
}

#[test]
fn a_note_shows_no_comment() {
    for (file, text) in [
        ("a.json", "{\"a\": {\n  // geheim\n  \"b\": 1 /* geheim */\n}}\n"),
        ("a.yml", "a:\n  # geheim\n\n  b: 1 # geheim\n  c: 2 # geheim\n"),
        ("a.toml", "a = [\n  1, # geheim\n  2,\n]\n"),
    ] {
        let fields = format!(
            "\"do\": \"change\", \"file\": \"{file}\", \"text\": {}, \"document\": null, \"steps\": [{}], \"create\": false, \
             \"parse\": false, \"change_type\": false",
            string(text),
            set("a", "[2]")
        );
        let answer = ask(&Workplace::new(&[]), &fields);
        assert!(answer.has("notes[0]"), "{}", answer.0);
        assert!(!answer.messages().concat().contains("geheim"), "{}", answer.0);
    }
}

#[test]
fn an_update_works_in_toml() {
    let text = "[project]\nname = \"shop\" # one\nversion = \"1.0\"\n\n[project.urls]\nhome = \"x\"\n";
    let values = r#"{"version": "2.0", "urls": {"home": "x"}, "keywords": ["a"]}"#;
    let step = format!("{{\"update\": \"project\", \"values\": {values}}}");
    let expected = text.replace("\"1.0\"\n", "\"2.0\"\nkeywords = [\"a\"]\n");
    assert_eq!(change_toml(text, &step, "").at("text"), expected);
}

#[test]
fn a_map_that_is_there_already_stays_as_it_is() {
    let text = "a:\n  # one\n  b: 1.10\n  c: [no, 'x', 0x1F]  # two\n  d: &d {e: 2026-01-02}\nf: *d\n";
    for path in ["", "a", "a.c", "a.d"] {
        let value = get(text, path).0;
        let value = value
            .trim_end()
            .strip_prefix("{\"value\": ")
            .unwrap()
            .strip_suffix('}')
            .unwrap();
        let changed = change(text, &[set(path, value)], "");
        assert_eq!(
            (changed.at("text"), changed.at("notes")),
            (text.into(), "[]".into()),
            "{path}"
        );
    }
    // another order is another text
    let changed = change("a: {b: 1, c: 2}\n", &[set("a", r#"{"c": 2, "b": 1}"#)], "");
    assert_eq!(changed.at("text"), "a:\n  c: 2\n  b: 1\n");
}

#[test]
fn paths_lists_what_the_program_lists() {
    for (text, path) in [
        (COMPOSE, ""),
        (COMPOSE, "services.web"),
        (COMPOSE, "services[*].image"),
        (COMPOSE, "[**].image"),
        (COMPOSE, "services[*].nothing"),
        (STREAM, ""),
        (STREAM, "port"),
        (STREAM, "[*].name"),
        (SHARED, "[*].image"),
        ("a: {b: 1, a: {c: 2}}\n", "[**].a"),
        ("a: 1\na: 2\nb: \"x\\ty\\n\"\n", ""),
        ("# nothing\n", ""),
        ("", ""),
    ] {
        let answer = paths(text, path);
        let numbers = (0..).take_while(|number| answer.has(&format!("entries[{number}]")));
        let has_several = text == STREAM && path != "port";
        let entry = |number: usize| {
            let at = |field: &str| answer.at(&format!("entries[{number}].{field}"));
            let document = if has_several {
                format!("\t{}", at("document"))
            } else {
                String::new()
            };
            // the program writes each value in one line
            let value = at("value").replace('\n', "\\n").replace('\t', "\\t");
            format!("{}\t{value}{document}\n", at("path"))
        };
        let mut arguments = vec!["paths", "-", path];
        arguments.truncate(if path.is_empty() { 2 } else { 3 });
        let expected = Workplace::new(&[]).run_with(text, &arguments).output;
        assert_eq!(numbers.map(entry).collect::<String>(), expected, "{path} in {text}");
    }
    let web = paths(STREAM, "port");
    assert_eq!(
        (web.at("entries[0].line"), web.at("entries[0].document")),
        ("7".into(), "Service/web".into())
    );
    assert_eq!(paths("a: 1\n", "a").at("entries[0].document"), "1");
    // the values are the ones of get
    let values = paths("a: |\n  one\nb: &b {c: 0x1F}\nd: *b\ne: {}\nf: ~\n", "");
    let found = (0..5).map(|number| values.at(&format!("entries[{number}].value")));
    assert_eq!(found.collect::<Vec<_>>(), ["one\n", "31", "{\"c\": 31}", "{}", "null"]);
    // an action can write entries there, so {} would be wrong
    let action = paths("a: {\n  {{ include \"x\" . }}\n}\nb: {{ .y }}-z\nc: {}\n", "");
    let found = (0..3).map(|number| action.at(&format!("entries[{number}].value")));
    assert_eq!(
        found.collect::<Vec<_>>(),
        ["{\n  {{ include \"x\" . }}\n}", "{{ .y }}-z", "{}"]
    );
    let twice = paths("{{- if .x }}\na: {}\n{{- end }}\na: {}\n", "");
    assert_eq!(twice.at("entries[1].line"), "4");
    let odd = paths("\"\u{200b}k\": 1\n", "").at("entries[0].path");
    assert_eq!(get("\"\u{200b}k\": 1\n", &odd).at("value"), "1");
    assert_eq!(
        question("paths", STREAM, "\"2\"", "\"path\": \"\"").at("entries[0].path"),
        "kind"
    );
    assert!(!question("paths", STREAM, "\"2\"", "\"path\": \"\"").has("entries[3]"));
    paths("a: 1\n", "b[*]").fails("a.yml: there is nothing at b: the keys are a", "1", true);
    paths(COMPOSE, "services.wbe").fails(
        "a.yml: there is nothing at services.wbe: the keys are web, db (line 3), did you mean services.web",
        "3",
        true,
    );
    paths(COMPOSE, "services[*].imgae").fails(
        "a.yml: nothing here has services[*].imgae, but there is services[*].image",
        "null",
        true,
    );
}

/// `JSON.parse` refuses NaN and rounds a large number, so these come as a text behind a zero character.
#[test]
fn javascript_gets_every_number_as_it_is() {
    let place = Workplace::new(&[]);
    let value = |yaml: &str| {
        let text = string(&format!("a: {yaml}\n"));
        let fields = format!("\"do\": \"get\", \"file\": null, \"text\": {text}, \"document\": null, \"path\": \"a\"");
        let answer = ask_in("javascript", &place, &fields).0;
        let value = answer
            .strip_prefix("{\"value\": ")
            .and_then(|rest| rest.strip_suffix("}\n"));
        value.unwrap_or_else(|| panic!("{answer}")).to_string()
    };
    for (yaml, expected) in [
        ("9007199254740991", "9007199254740991"),
        ("9007199254740992", r#""\u00009007199254740992""#),
        ("-9007199254740991", "-9007199254740991"),
        ("-9007199254740992", r#""\u0000-9007199254740992""#),
        ("+0099999999999999999999", r#""\u000099999999999999999999""#),
        ("0x3FFFFFFFFFFFFF", r#""\u000018014398509481983""#),
        ("9007199254740993.0", "9007199254740992.0"),
        ("1e300", "1e300"),
        (".nan", r#""\u0000NaN""#),
        ("[.inf, -.inf, 1.0]", r#"["\u0000Infinity", "\u0000-Infinity", 1.0]"#),
        ("[null, true, '1', NaN]", r#"[null, true, "1", "NaN"]"#),
        (r#""\0NaN""#, r#""\u0000\u0000NaN""#),
        (r#""x\0""#, r#""x\u0000""#),
        (r#"{"\0": ""}"#, r#"{"\u0000": ""}"#),
    ] {
        assert_eq!(value(yaml), expected, "{yaml}");
    }
    let fields = "\"do\": \"paths\", \"file\": null, \"text\": \"a: .inf\", \"document\": null, \"path\": \"\"";
    let entries = ask_in("javascript", &place, fields).0;
    assert!(entries.contains(r#""value": "\u0000Infinity""#), "{entries}");
}

/// 1.0 is 1 there, so writing it again is no change.
#[test]
fn a_number_from_javascript_can_have_lost_its_point() {
    let place = Workplace::new(&[]);
    for (old, new, python, javascript) in [
        ("1.0", "1", "1", "1.0"),
        ("1.50", "1.5", "1.50", "1.50"),
        ("-0.0", "0", "0", "-0.0"),
        ("1e3", "1000", "1000", "1e3"),
        ("0x1F", "31", "0x1F", "0x1F"),
        ("1.0", "2", "2", "2"),
        ("1", "true", "true", "true"),
        (".nan", "1", "1", "1"),
        (
            "9007199254740993",
            "9007199254740992",
            "9007199254740992",
            "9007199254740992",
        ),
    ] {
        for (language, expected) in [("python", python), ("javascript", javascript)] {
            let fields = format!(
                "\"do\": \"change\", \"file\": null, \"text\": \"a: {old}\\n\", \"document\": null, \"steps\": [{}], \
                 \"create\": false, \"parse\": false, \"change_type\": false",
                set("a", new)
            );
            let changed = ask_in(language, &place, &fields).at("text");
            assert_eq!(
                changed,
                format!("a: {expected}\n"),
                "{language}: {new} in place of {old}"
            );
        }
    }
}

#[test]
fn a_new_section_needs_the_word_of_the_language() {
    let fields = format!(
        "\"do\": \"change\", \"file\": \"app.ini\", \"text\": \"[s]\\na = 1\\n\", \"document\": null, \"steps\": [{}], \
         \"create\": false, \"parse\": false, \"change_type\": false",
        set("cache.ttl", "60")
    );
    let answer = ask(&Workplace::new(&[]), &fields);
    answer.fails("app.ini: there is no section cache, create=True adds it", "null", true);
}

#[test]
fn an_error_names_the_way_out_in_words_of_python() {
    let one = |step: String| change(COMPOSE, &[step], "");
    one(set("services.web.imgae", "1")).fails(
        "a.yml: there is no key imgae, and it looks like a typo of image, create=True adds it as a new key",
        "4",
        true,
    );
    one(set("services[*].imgae", "1")).fails(
        "a.yml: nothing here has services[*].imgae, but there is services[*].image, create=True adds it as a new key",
        "null",
        true,
    );
    one(set("services.a.b", "1")).fails(
        "a.yml: there is nothing at services.a: the keys are web, db. The rest of the path is missing too, \
         create=True adds all of it",
        "null",
        true,
    );
    for path in ["services.web.imgae", "services[*].imgae", "services.a.b"] {
        let created = change(COMPOSE, &[set(path, "1")], "create=True");
        assert!(created.at("text").contains(": 1\n"), "{}", created.0);
    }
    let several = "a.yml: 2 documents have this path, choose one such as document=1:\n  1   Deployment/web  line 3\n  \
                   3                   line 9";
    change(STREAM, &[set("replicas", "5")], "").fails(several, "null", false);
    get(STREAM, "replicas").fails(several, "null", false);
    for (document, expected) in [("\"3\"", "replicas: 5\n"), ("\"Deployment/web\"", "replicas: 5\n---")] {
        let changed = change_in(document, STREAM, &[set("replicas", "5")], "").at("text");
        assert!(changed.contains(expected), "{changed}");
        assert_eq!(changed.matches("replicas: 5").count(), 1);
    }
    change("a: {}\n", &[set("a[*].b", "1")], "").fails("a.yml: a has no entries", "null", true);
    let action = "a.yml: b: a template action on line 2 belongs to this value";
    let template = "a: 1\nb: {{ .x }}\n";
    change(template, &[set("b", "1")], "").fails(action, "2", false);
    // nobody knows what the template writes there
    let below = format!("{action}, so only the template decides what it is");
    for path in ["b.c", "b[0]", "b.c.d"] {
        for arguments in ["", "create=True"] {
            change(template, &[set(path, "1")], arguments).fails(&below, "2", false);
        }
        get(template, path).fails(&below, "2", false);
    }
    change("{{ $x == 1 }}", &[set("", "1")], "").fails(
        "a.yml: a template action on line 1 belongs to this value",
        "1",
        false,
    );
    one(set(".services.web", "1")).fails(
        "a.yml: the path .services.web is written as for yq, did you mean services.web",
        "null",
        false,
    );
    get("l: [1, 2]\n", "l[-1]").fails(
        "a.yml: the path l[-1] needs a number such as [0] in place of [-1], items cannot be counted from the end",
        "null",
        false,
    );
    let star = one(set("services.*.image", "1")).at("error.message");
    assert!(star.ends_with(", every entry is [*]"), "{star}");
    change("a: [b: 1]\n", &[set("a[0].c", "2")], "").fails(
        "a.yml: a[0].c cannot be added: a pair without { } cannot get a second key",
        "null",
        false,
    );
    // the path is there, only the document is not
    let wrong = change_in("\"9\"", STREAM, &[set("replicas", "5")], "");
    assert!(
        wrong
            .at("error.message")
            .starts_with("a.yml: there is no document 9, the documents are:\n")
    );
    assert_ne!(wrong.at("error.code"), "missing");
    let template = change("a: 1\n", &[set_text("a", "{% x %}")], "parse=True");
    template.fails("a.yml: the new value: this is a template and not YAML", "null", false);
    for document in ["null", "\"1\""] {
        change_in(document, "a: 1\n", &[set_text("a", "1\n---\n2")], "parse=True").fails(
            "a.yml: the new value has more than one document",
            "null",
            false,
        );
    }
}

#[test]
fn an_error_stops_all_steps_and_a_broken_text_is_only_named() {
    let steps = [
        set_text("services.web.image", "x"),
        delete("nothing"),
        delete("services"),
    ];
    let answer = change(COMPOSE, &steps, "");
    assert!(answer.has("error") && !answer.has("text"), "{}", answer.0);
    let same = change(COMPOSE, &[], "");
    assert_eq!((same.at("text"), same.at("notes")), (COMPOSE.into(), "[]".into()));
    let broken = "a: 1\nb: \"hunter2\nc: 1\n";
    let message = "a.yml: this is not valid YAML (line 2)";
    change(broken, &[], "").fails(message, "2", false);
    change(broken, &[delete("a")], "").fails(message, "2", false);
    get(broken, "a").fails(message, "2", false);
    paths(broken, "").fails(message, "2", false);
    let fields = format!("\"file\": null, \"document\": null, \"text\": {}", string(broken));
    let nameless = ask(
        &Workplace::new(&[]),
        &format!("\"do\": \"get\", \"path\": \"a\", {fields}"),
    );
    nameless.fails("this is not valid YAML (line 2)", "2", false);
    let fields = "\"file\": \"a.json\", \"document\": null, \"text\": \"{\\\"a\\\": 1,, \\\"b\\\": 2}\"";
    let json = ask(
        &Workplace::new(&[]),
        &format!("\"do\": \"get\", \"path\": \"a\", {fields}"),
    );
    json.fails("a.json: this is not valid JSON (line 1)", "1", false);
}

#[test]
fn notes_are_in_the_answer() {
    let deleted = change("a: 1\n# hunter2\n\nb: 2\n", &[delete("a")], "");
    assert_eq!(deleted.messages(), ["a.yml: the comment below a goes with it"]);
    assert_eq!(deleted.at("notes[0].line"), "2");
    let shared = change(SHARED, &[set_text("x.image", "b"), set_text("x.new", "c")], "");
    let twice = "a.yml: the alias *x gets the new value too";
    assert_eq!(shared.messages(), [twice, twice, "a.yml: x.new is a new key"]);
    assert_eq!(
        (shared.at("notes[0].line"), shared.at("notes[1].line")),
        ("5".into(), "7".into())
    );
    assert_eq!(shared.at("notes[2].line"), "null");
    let nowhere = change(COMPOSE, &[delete("services[*].privileged")], "");
    assert_eq!(nowhere.at("text"), COMPOSE);
    let long = "the end of the new value is read as a comment";
    assert_eq!(
        change("a: 1\n", &[set_text("a", "2 # two")], "parse=True").messages(),
        [format!("a.yml: {long}")]
    );
    assert_eq!(change("a: 010\n", &[set("a", "1")], "").at("notes"), "[]");
    for (answer, message) in [
        (
            nowhere,
            "none of the 2 entries at services[*] has services[*].privileged",
        ),
        (
            change(HELM, &[set_text("image", "b")], ""),
            "this is a template, so only one of the two parsers could check the change",
        ),
        (
            change("a: |\n  one\n  two\n", &[set_text("a", "one\\ntwo")], ""),
            "\\n stays two characters here",
        ),
        (
            change("a: v1 # v1.2\n", &[set_text("a", "v3")], ""),
            "the comment behind the value stays, so it can still be about the old one, 'VALUE # COMMENT' with \
             parse=True changes both",
        ),
    ] {
        assert_eq!(answer.messages(), [format!("a.yml: {message}")]);
    }
}

/// The pages for Python and JavaScript promise these words.
#[test]
fn each_problem_has_a_code_that_stays() {
    let text = "a: 1\nl: [x]\nm: &m {k: 1}\nn: *m\no: {{ .Values.o }}\nd: 1\nd: 2\n";
    let path = |path: &str| format!("\"path\": {}", string(path));
    let two = "a: 1\n---\na: 2\n";
    for (answer, code) in [
        (get(text, "x"), "missing"),
        (get(text, "l[3]"), "missing"),
        (question("get", two, "\"5\"", &path("a")), "wrong-path"),
        (change(text, &[set_text("x.y", "1")], ""), "missing"),
        (get("a: [1\nb: 2\n", "a"), "not-valid"),
        (get(text, "a[b"), "wrong-path"),
        (get("a.b: 1\n", "a.b"), "wrong-path"),
        (get(two, "a"), "several-places"),
        (get(text, "[*].k"), "several-places"),
        (get(text, "d"), "several-places"),
        (change(text, &[set_text("a", "x")], ""), "other-type"),
        (change(text, &[set("m", "1")], ""), "other-type"),
        (change(text, &[set_text("a", "[1")], "parse=True"), "wrong-value"),
        (change(text, &[set("a", "\"\\ud800\"")], ""), "wrong-value"),
        (change(text, &[set_text("n.k", "2")], "change_type=True"), "alias"),
        (change(text, &[set_text("o.p", "2")], "create=True"), "template"),
        (
            change("{\n  // one\n  \"a\": 1\n}\n", &[set("a", "2")], ""),
            "not-possible",
        ),
    ] {
        assert_eq!(answer.at("error.code"), code, "{}", answer.0);
    }
    let place = Workplace::new(&[("a.yml", "a: 1\n"), ("folder/b.yml", "b: 1\n")]);
    for (file, code) in [
        ("a.yml", "file-changed"),
        ("b.yml", "file-changed"),
        ("folder", "not-written"),
    ] {
        let answer = save(&place, file, "a: 5\n", "a: 3\n");
        assert_eq!(answer.at("error.code"), code, "{}", answer.0);
    }
}

const TOML: &str = "# one\n[package]\nname = \"shop\"\nversion = '1.4.0'   # two\nedition = 2024\nmask = 0xFF_FF\nrate = 1_000.5\n\
                    when = 2026-01-02\non = true\n\n[dependencies]\nserde = { version = \"1.0\", features = [\"derive\"] }\n\n\
                    [[bin]]\nname = \"server\"\n\n[[bin]]\nname = \"worker\"\n";

/// A question about a TOML file.
#[track_caller]
fn in_toml(task: &str, text: &str, more: &str) -> Json {
    let text = string(text);
    ask(
        &Workplace::new(&[]),
        &format!("\"do\": \"{task}\", \"file\": \"a.toml\", \"text\": {text}, \"document\": null, {more}"),
    )
}

#[track_caller]
fn change_toml(text: &str, step: &str, arguments: &str) -> Json {
    let switch = |name: &str| arguments.contains(&format!("{name}=True"));
    let more = format!(
        "\"steps\": [{step}], \"create\": {}, \"change_type\": {}, \"parse\": {}",
        switch("create"),
        switch("change_type"),
        switch("parse")
    );
    in_toml("change", text, &more)
}

#[test]
fn a_toml_file_has_values_with_their_types() {
    let get = |path: &str| in_toml("get", TOML, &format!("\"path\": {}", string(path)));
    assert_eq!(
        get("package").at("value"),
        "{\"name\": \"shop\", \"version\": \"1.4.0\", \"edition\": 2024, \"mask\": 65535, \"rate\": 1000.5, \
         \"when\": \"2026-01-02\", \"on\": true}"
    );
    assert_eq!(
        get("bin").at("value"),
        "[{\"name\": \"server\"}, {\"name\": \"worker\"}]"
    );
    get("package.x").fails(
        "a.toml: there is nothing at package.x: the keys are name, version, edition, mask, rate, when, on (line 2)",
        "2",
        true,
    );
    let paths = in_toml("paths", TOML, "\"path\": \"bin[*].name\"");
    assert_eq!(
        (paths.at("entries[1].value"), paths.at("entries[1].line")),
        ("worker".into(), "18".into())
    );
    let source = in_toml("source", TOML, "\"path\": \"package.mask\"");
    assert_eq!(source.at("source"), "0xFF_FF");
}

/// The command reads a new value as TOML with `--yaml`.
#[test]
fn a_toml_file_gets_the_same_changes_as_from_the_command() {
    for (path, value, typed, flag) in [
        ("package.version", "\"1.5.0\"", "1.5.0", "--text"),
        ("package.name", "\"a \\\"b\\\"\"", "a \"b\"", "--text"),
        ("package.edition", "2027", "2027", "--yaml"),
        ("package.on", "false", "false", "--yaml"),
        ("package.license", "\"MIT\"", "MIT", "--text"),
        ("package.keywords", "[\"a\", 1.5]", "[\"a\", 1.5]", "--yaml"),
        (
            "dependencies.x",
            "{\"version\": \"1.0\", \"a.b\": []}",
            "{ version = \"1.0\", \"a.b\" = [] }",
            "--yaml",
        ),
        ("bin[+]", "{\"name\": \"b\"}", "{ name = \"b\" }", "--yaml"),
        ("bin[*].test", "false", "false", "--yaml"),
        ("profile.release.lto", "true", "true", "--yaml"),
    ] {
        let place = Workplace::new(&[("a.toml", TOML)]);
        let ran = place.run(&["set", "a.toml", path, typed, flag, "--create"]);
        assert_eq!(ran.code, 0, "{}", ran.messages);
        let answer = change_toml(TOML, &set(path, value), "create=True");
        assert_eq!(answer.at("text"), place.read("a.toml"), "{path}");
        assert_ne!(answer.at("text"), TOML, "{path}");
    }
    for path in ["dependencies.serde.features", "bin[0]", "dependencies"] {
        let place = Workplace::new(&[("a.toml", TOML)]);
        place.run(&["delete", "a.toml", path]);
        assert_eq!(
            change_toml(TOML, &delete(path), "").at("text"),
            place.read("a.toml"),
            "{path}"
        );
    }
    let date = change_toml(TOML, &set_text("package.when", "2027-01-02"), "parse=True");
    assert!(date.at("text").contains("\nwhen = 2027-01-02\n"), "{}", date.0);
    // values that are there already keep their form
    for (path, value) in [
        ("mask", "65535"),
        ("rate", "1000.5"),
        ("when", "\"2026-01-02\""),
        ("on", "true"),
    ] {
        let same = change_toml(TOML, &set(&format!("package.{path}"), value), "");
        assert_eq!(same.at("text"), TOML, "{path}");
    }
}

#[test]
fn what_toml_cannot_hold_is_an_error_with_a_code() {
    let broken = "[a]\nb = 1\nb = hunter2\n";
    in_toml("get", broken, "\"path\": \"a\"").fails("a.toml: this is not valid TOML (line 3)", "3", false);
    let number =
        "package.edition is a number and the new value is a text, so pass a number, or a text with change_type=True";
    let table = "package is a table, and the new value is a list (line 2), so name a key in it, or pass a dict";
    let tables =
        "bin is a list of tables, and the new value is a list (line 14), so name a key in it, or pass a list of dicts";
    let none = "bin is a list of tables, and the new value is an empty list (line 14), so delete it instead";
    for (step, arguments, message, code) in [
        (set_text("package.edition", "2027"), "", number, "other-type"),
        (
            set("package.x", "null"),
            "",
            "package.x: TOML has no null, so leave it out",
            "wrong-value",
        ),
        (
            set("package.x", "{\"a\": [null]}"),
            "",
            "package.x: TOML has no null, so leave it out",
            "wrong-value",
        ),
        (
            set_text("package.x", "2026-01-02 # a"),
            "parse=True",
            "package.x: the new value is not valid TOML",
            "wrong-value",
        ),
        (
            set_text("bin[+]", "x"),
            "",
            "bin is a list of tables, so a new item has to be one",
            "wrong-value",
        ),
        (set("package", "[1]"), "change_type=True", table, "not-possible"),
        (set("bin", "[1]"), "", tables, "not-possible"),
        (set("bin", "[]"), "", none, "not-possible"),
        (
            delete("package.x"),
            "",
            "there is nothing at package.x: the keys are name, version, edition, mask, rate, when, on (line 2)",
            "missing",
        ),
    ] {
        let answer = change_toml(TOML, &step, arguments);
        let start = format!("a.toml: {message}");
        assert!(answer.at("error.message").starts_with(&start), "{}", answer.0);
        assert_eq!(answer.at("error.code"), code, "{}", answer.0);
    }
    let broken = in_toml("get", broken, "\"path\": \"a\"");
    assert_eq!(broken.at("error.code"), "not-valid");
    // a text without a name is YAML
    assert_eq!(get("a: 1\n", "a").at("value"), "1");
}

#[test]
fn a_whole_table_of_toml_keeps_what_stays_the_same() {
    let place = Workplace::new(&[]);
    // JSON has a text for a date, and JavaScript writes 1000.0 as 1000
    let text = TOML.replace("1_000.5", "1_000.0");
    let package = |name: &str, rate: &str| {
        format!(
            "{{\"name\": \"{name}\", \"version\": \"1.4.0\", \"edition\": 2024, \"mask\": 65535, \"rate\": {rate}, \
             \"when\": \"2026-01-02\", \"on\": true}}"
        )
    };
    for (language, rate) in [("python", "1000.0"), ("javascript", "1000")] {
        let new = package("store", rate);
        let whole = format!("{{\"package\": {new}, \"bin\": [{{\"name\": \"server\"}}, {{\"name\": \"worker\"}}]}}");
        for step in [
            set("package", &new),
            format!("{{\"update\": \"\", \"values\": {whole}}}"),
        ] {
            let fields = format!(
                "\"do\": \"change\", \"file\": \"a.toml\", \"text\": {}, \"document\": null, \"steps\": [{step}], \
                 \"create\": false, \"parse\": false, \"change_type\": false",
                string(&text)
            );
            let answer = ask_in(language, &place, &fields);
            assert_eq!(answer.at("text"), text.replace("shop", "store"), "{language}: {step}");
        }
    }
    let answer = change_toml(TOML, &set("package", "{\"name\": \"shop\"}"), "");
    let after = "# one\n[package]\nname = \"shop\"\n\n[dependencies]";
    assert!(answer.at("text").starts_with(after), "{}", answer.0);
    assert_eq!(answer.messages(), ["a.toml: 1 comment in the old value is gone"]);
    // a new item, and one that goes
    let answer = change_toml(TOML, &set("bin", "[{\"name\": \"worker\"}, {\"name\": \"x\"}]"), "");
    let after = TOML.replace("[[bin]]\nname = \"server\"\n\n", "") + "\n[[bin]]\nname = \"x\"\n";
    assert_eq!(answer.at("text"), after);
}

#[test]
fn a_list_and_a_map_are_written_in_toml_as_the_command_writes_json() {
    let list = "features = [\n  2026-01-02, # first\n  'one',\n]\n";
    let text = format!("{list}{TOML}");
    let written = |step: &str| change_toml(&text, step, "create=True").at("text");
    let longer = list.replace("]", "  'two',\n]");
    assert_eq!(
        written(&set("features", r#"["2026-01-02", "one", "two"]"#)),
        text.replace(list, &longer)
    );
    let black = r#"{"line-length": 100, "deep": {"a": 1}}"#;
    let new = format!("{text}\n[tool.black]\nline-length = 100\n\n[tool.black.deep]\na = 1\n");
    assert_eq!(written(&set("tool.black", black)), new);
    for (path, json) in [
        ("features", r#"["2026-01-02"]"#),
        ("features", r#"[{"a": 1}]"#),
        ("tool.black", black),
        ("bin", r#"[{"name": "worker", "test": false}]"#),
        ("bin[+]", r#"{"name": "x"}"#),
        (
            "dependencies.serde",
            r#"{"version": "2", "features": ["derive", "rc"]}"#,
        ),
        ("dependencies.log", r#"{"version": "0.4"}"#),
        ("package.metadata", r#"{"docs": {"all": true}}"#),
        ("package.authors", r#"[{"name": "x"}]"#),
    ] {
        let place = Workplace::new(&[("a.toml", &text)]);
        let ran = place.run(&["set", "a.toml", path, json, "--create"]);
        assert_eq!(ran.code, 0, "{}", ran.messages);
        assert_eq!(written(&set(path, json)), place.read("a.toml"), "{path}");
        if let Some((around, key)) = path.rsplit_once('.') {
            let step = format!("{{\"update\": \"{around}\", \"values\": {{\"{key}\": {json}}}}}");
            assert_eq!(written(&step), place.read("a.toml"), "update {path}");
        }
    }
}

#[test]
fn a_new_text_for_a_package_has_its_name() {
    let text = "[project]\ndependencies = [\"click>=8 ; os_name == 'hunter2'\"]\n";
    let path = "project.dependencies[name=click]";
    let message =
        "a.toml: project.dependencies[0] is about click, and the new text does not start with this name (line 2)";
    for (new, arguments) in [(">=9", ""), ("\">=9\"", "parse=True"), ("flask>=9", "change_type=True")] {
        let answer = change_toml(text, &set_text(path, new), arguments);
        answer.fails(message, "2", false);
        assert_eq!(answer.at("error.code"), "wrong-value");
    }
    let twice = change_toml(text, &set_text("project.dependencies[+]", "click>=9"), "");
    assert_eq!(twice.messages(), ["a.toml: project.dependencies has click already"]);
    assert_eq!(twice.at("notes[0].line"), "2");
    let done = change_toml(text, &set_text(path, "Click>=9"), "");
    assert_eq!(done.at("text"), "[project]\ndependencies = [\"Click>=9\"]\n");
}

#[test]
fn no_message_about_toml_has_a_value() {
    let mut count = 0;
    for text in [
        "a = \"hunter2\" # hunter2\nb = 1\n",
        "a = hunter2\n",
        "a = \"hunter2\nb = 1\n",
        "a = 1\na = \"hunter2\"\n",
        "# hunter2\n[a]\nb = \"hunter2\"\n# hunter2\n\n# hunter2\n[b]\nc = 1\n",
        "a = [\n  \"hunter2\", # hunter2\n]\nb = { c = \"hunter2\" }\n",
        "[[a]]\nname = \"hunter2\"\n# hunter2\n[[a]]\nname = \"x\"\n",
        "a.b = \"hunter2\"\nb = 2026-01-02\n",
    ] {
        for path in [
            "a",
            "b",
            "a.b",
            "a.b.c",
            "[*].b",
            "a[0]",
            "a[+]",
            "a[name=x].b",
            "bb",
            "",
        ] {
            let mut answers = vec![
                in_toml("get", text, &format!("\"path\": {}", string(path))),
                change_toml(text, &delete(path), ""),
            ];
            answers.retain(|answer| answer.has("error") || answer.has("notes"));
            for value in [
                "hunter2",
                "\"hunter2",
                "[hunter2",
                "{ hunter2 = 1 }",
                "1 # hunter2",
                "1",
            ] {
                answers.push(change_toml(text, &set_text(path, value), "change_type=True"));
                answers.push(change_toml(
                    text,
                    &set_text(path, value),
                    "parse=True, create=True, change_type=True",
                ));
            }
            answers.push(change_toml(
                text,
                &set(path, "{\"c\": [\"hunter2\", null]}"),
                "change_type=True",
            ));
            for message in answers.iter().flat_map(Json::messages) {
                assert!(!message.contains("hunter2"), "{message}\n{text}");
                assert!(!message.contains(" --") && !message.contains("confq "), "{message}");
                count += 1;
            }
        }
    }
    assert!(count > 300, "{count} messages");
}

#[test]
fn json_with_comments_keeps_them() {
    let place = Workplace::new(&[]);
    let text = "{\n  // one\n  \"a\": 1, /* two */\n  \"b\": [],\n}\n";
    // a text without a file can be JSON too
    for file in ["\"tsconfig.json\"", "null"] {
        let in_json = |task: &str, more: &str| {
            let text = string(text);
            let fields = format!("\"do\": \"{task}\", \"file\": {file}, \"text\": {text}, \"document\": null");
            ask(&place, &format!("{fields}, {more}"))
        };
        assert_eq!(in_json("get", "\"path\": \"a\"").at("value"), "1");
        assert_eq!(in_json("paths", "\"path\": \"\"").at("entries[1].path"), "b");
        let change = |step: String| {
            let steps = format!("\"steps\": [{step}, {}]", set_text("b[+]", "x"));
            let more = format!("{steps}, \"create\": false, \"parse\": false, \"change_type\": false");
            in_json("change", &more).at("text")
        };
        let expected = text.replace("1,", "2,").replace("[]", "[\"x\"]");
        assert_eq!(change(set("a", "2")), expected);
        // the comment at the top can be about the whole file
        assert_eq!(change(delete("a")), "{\n  // one\n  \"b\": [\"x\"],\n}\n");
    }
    // in a .yml file, the comment is a part of the key below it
    let message =
        "a.yml: this is JSON with comments, and that is only possible in a file with a name such as .json (line 2)";
    get(text, "a").fails(message, "2", false);
    paths(text, "").fails(message, "2", false);
    change(text, &[set("a", "2")], "").fails(message, "2", false);
    assert_eq!(get("{\"a\": \"http://x\"} # two\n", "a").at("value"), "http://x");
}

/// Whoever writes a log of a script does not want a password in it.
#[test]
fn no_message_has_a_value_or_a_flag() {
    let place = Workplace::new(&[]);
    let mut count = 0;
    for text in [
        "a: hunter2 # hunter2\nb: 1\n",
        "a: \"hunter2\nb: 1\n",
        "a: hunter2: hunter2\n",
        "a: [hunter2\n",
        "a: *hunter2\nb: *hunter2\n",
        "a: !hunter2\nb: !hunter2 1\n",
        "a: {b: 1, # hunter2\n  c: hunter2}\nb: [hunter2, 1]\n",
        "a: hunter2\na: hunter2\nb: 1\n",
        "a:\n  # hunter2\n  b: hunter2\n  # hunter2\n\n  # hunter2\nb: |\n  hunter2\n  x\n",
        "a: {{ .Values.a | default \"hunter2\" }}\nb: 1\n",
        "a: {{ name }}\nb: hunter2\n",
        "a:\n  {{- /* hunter2 */}}\n  b: 1\nb: {{ hunter2 }}\n",
        "{# hunter2 #}\na: {% hunter2 %}\nb: 1\n",
        "{{- define \"x\" }}\nq: hunter2: hunter2\n{{- end }}\n",
        "a: hunter2\n---\na: hunter2\n---\nb: hunter2\n",
        "a: 1 # v1.2\n<<: hunter2\nb:\n",
        "a:\n  - name: hunter2\n  - {name: 1, hunter: hunter2}\nb: 1\n",
        "x: &x\n  b: hunter2 # hunter2\na: &a\n  <<: *x\n  c: hunter2 # hunter2\nb:\n  <<: [*a, *x]\n  # hunter2\n  b: 1\n",
        "x: &x {b: hunter2}\ny: &y {b: hunter2}\na:\n  <<: *x\n  <<: *y\nb: 1\n",
        "{\n  // hunter2\n  \"a\": \"hunter2\", // hunter2\n  \"b\": 1\n}\n",
        "a: 1\n<<<<<<< hunter2\nb: hunter2\n=======\nb: 2 # hunter2\n>>>>>>> hunter2\n",
    ] {
        for path in ["a", "b", "a.b", "a.b.c", "[*].b", "a[0]", "a[name=x].b", "bb", ""] {
            let path_only = format!("\"path\": {}", string(path));
            let mut answers = vec![
                question("get", text, "null", &path_only),
                question("paths", text, "null", &path_only),
                change(text, &[delete(path)], ""),
            ];
            answers.retain(|answer| answer.has("error") || answer.has("notes"));
            for value in [
                "hunter2",
                "hunter2 # hunter2",
                "\"hunter2",
                "*hunter2",
                "!hunter2",
                "hunter2: hunter2: 1",
                "{{ hunter2 }}",
                "hunter2\\nx",
                "--- hunter2\n--- hunter2\n",
                "0x_1",
            ] {
                answers.push(change(text, &[set_text(path, value)], ""));
                answers.push(change(text, &[set_text(path, value)], "parse=True, create=True"));
            }
            answers.push(change(text, &[set(path, "{\"a\": [\"hunter2 # hunter2\"]}")], ""));
            for message in answers.iter().flat_map(Json::messages) {
                assert!(!message.contains("hunter2"), "{message}\n{text}");
                assert!(!message.contains(" --") && !message.contains("confq "), "{message}");
                count += 1;
            }
        }
    }
    assert!(count > 1000 && place.names().is_empty(), "{count} messages");
}

#[test]
fn save_writes_only_over_the_text_that_was_read() {
    let marked = "\u{feff}a: 1\r\n";
    let place = Workplace::new(&[("a.yml", marked), ("other.yml", "a: 1\n"), ("folder/b.yml", "b: 1\n")]);
    assert_eq!(save(&place, "a.yml", marked, "\u{feff}a: 2\r\n").messages(), [""; 0]);
    assert_eq!(place.read("a.yml"), "\u{feff}a: 2\r\n");
    save(&place, "a.yml", marked, "a: 3\n").fails("a.yml was changed in the meantime", "null", false);
    assert_eq!(place.read("a.yml"), "\u{feff}a: 2\r\n");
    save(&place, "gone.yml", "a: 1\n", "a: 3\n").fails("gone.yml was removed in the meantime", "null", false);
    let folder = save(&place, "folder", "a: 1\n", "a: 3\n");
    assert!(
        folder.at("error.message").starts_with("folder is a folder"),
        "{}",
        folder.0
    );
    assert_eq!(place.names(), ["a.yml", "folder/", "folder/b.yml", "other.yml"]);
    let mut permissions = std::fs::metadata(place.path("other.yml")).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(place.path("other.yml"), permissions).unwrap();
    save(&place, "other.yml", "a: 1\n", "a: 3\n").fails("other.yml is read-only", "null", false);
    assert_eq!(place.read("other.yml"), "a: 1\n");
}

#[cfg(unix)]
#[test]
fn save_follows_a_link_and_says_where_it_leads() {
    let (place, other) = (
        Workplace::new(&[("a.yml", "a: 1\n")]),
        Workplace::new(&[("b.yml", "b: 1\n")]),
    );
    let link = |to: &std::path::Path, name: &str| std::os::unix::fs::symlink(to, place.path(name)).unwrap();
    link("a.yml".as_ref(), "near.yml");
    link(&other.path("b.yml"), "far.yml");
    link("nothing.yml".as_ref(), "dead.yml");
    assert_eq!(save(&place, "near.yml", "a: 1\n", "a: 2\n").messages(), [""; 0]);
    let far = save(&place, "far.yml", "b: 1\n", "b: 2\n").messages();
    assert!(
        far.len() == 1 && far[0].starts_with("far.yml leads through a link to "),
        "{far:?}"
    );
    assert_eq!(
        (place.read("a.yml"), other.read("b.yml")),
        ("a: 2\n".into(), "b: 2\n".into())
    );
    assert!(std::fs::symlink_metadata(place.path("near.yml")).unwrap().is_symlink());
    let dead = "dead.yml is a symbolic link that leads to nothing";
    save(&place, "dead.yml", "a: 1\n", "a: 2\n").fails(dead, "null", false);
}

#[test]
fn strange_texts_and_values_are_no_problem() {
    let strange = "a\0b\u{7f}\u{85}\u{2028}\u{feff}😀ä\"\\";
    let changed = change("a: x\n", &[set_text("a", strange)], "").at("text");
    assert_eq!(get(&changed, "a").at("value"), strange);
    change("a: x\0\n", &[delete("a")], "").fails("a.yml: this is not valid YAML (line 1)", "1", false);
    let long = "x".repeat(1 << 20);
    assert_eq!(
        change("a: y\n", &[set_text("a", &long)], "").at("text"),
        format!("a: {long}\n")
    );
    let deep = format!("{}1{}", "[".repeat(500), "]".repeat(500));
    let changed = change("a: 1\nb: 2\n", &[set("a", &deep)], "").at("text");
    assert_eq!(changed, format!("a: {deep}\nb: 2\n"));
    assert_eq!(
        paths(&changed, "a").at("entries[0].path"),
        format!("a{}", "[0]".repeat(500))
    );
    // half of a character, as Python writes it for a file name that is no UTF-8
    for text in ["\"a: \\ud800\"", "\"\\udcff\""] {
        let fields = format!("\"do\": \"get\", \"file\": null, \"document\": null, \"path\": \"a\", \"text\": {text}");
        let message = "a text has half of a character, such as \\ud800, and no file can hold that";
        ask(&Workplace::new(&[]), &fields).fails(message, "null", false);
    }
}

#[test]
fn a_request_that_nobody_understands_is_refused() {
    let place = Workplace::new(&[]);
    for request in [
        "",
        "{",
        "[]",
        "null",
        "\"x\"",
        "do: get\n",
        "{\"do\": \"get\",}x",
        "{\"do\": NaN}",
    ] {
        let ran = place.run_with(request, &["--library"]);
        ran.expect(2, "", &["error: the request is not a map in JSON\n"]);
    }
    let other = place.run_with("{\"version\": \"0.9.0\", \"new\": 1}", &["--library"]);
    let version = format!(
        "the module has the version 0.9.0, and the program has {}",
        env!("CARGO_PKG_VERSION")
    );
    other.expect(2, "", &[&version, "tip: install confq again"]);
    let usual = "\"file\": \"a.yml\", \"text\": \"a: 1\", \"document\": null, \"create\": false, \"parse\": false, \"change_type\": false";
    for (fields, message) in [
        (
            "\"do\": \"fly\"".to_string(),
            "the request wants fly, but there is only change, get, source, paths and save",
        ),
        (format!("\"do\": \"get\", {usual}"), "the request has no path"),
        (
            "\"do\": \"get\", \"path\": \"a\", \"file\": null".into(),
            "the request has no text",
        ),
        (format!("\"do\": \"save\", {usual}"), "the request has no before"),
        (
            format!("\"do\": \"save\", \"before\": \"\", \"file\": null, {usual}"),
            "the request has no file to write",
        ),
        (format!("\"do\": \"change\", {usual}"), "the request has no steps"),
        (
            format!("\"do\": \"change\", \"steps\": {{\"a\": 1}}, {usual}"),
            "the request has no list for steps",
        ),
        (
            format!("\"do\": \"change\", \"steps\": [1], {usual}"),
            "the request has no set",
        ),
        (
            format!("\"do\": \"change\", \"steps\": [{{\"set\": \"a\"}}], {usual}"),
            "the request has no value",
        ),
        (
            format!("\"do\": \"change\", \"steps\": [], \"parse\": 1, {usual}"),
            "the request has no true or false for parse",
        ),
        (
            format!("\"do\": \"get\", \"path\": 1, {usual}"),
            "the request has no text for path",
        ),
        (
            format!("\"do\": \"get\", \"path\": \"a\", {usual}"),
            "the request has a field too many",
        ),
        (
            format!("\"do\": \"change\", \"steps\": [{{\"set\": \"a\", \"value\": 1, \"delete\": \"b\"}}], {usual}"),
            "the request has a field too many",
        ),
        (
            format!("\"do\": \"change\", \"steps\": [{{\"set\": \"a\", \"value\": 1, \"new\": 2}}], {usual}"),
            "the request has a field too many",
        ),
    ] {
        send(&place, "python", &fields).expect(2, "", &[&format!("error: {message}\n")]);
    }
    let ruby = send(&place, "ruby", "\"do\": \"get\"");
    ruby.expect(2, "", &["error: the request has no language of a module\n"]);
    let with_words = place.run_with("{}", &["--library", "a.yml"]);
    with_words.expect(
        2,
        "",
        &["--library reads its request from standard input and takes no words"],
    );
}

#[cfg(target_os = "linux")]
#[test]
fn nobody_can_type_a_request() {
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    use std::io::Write;
    let main = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    grantpt(&main).unwrap();
    unlockpt(&main).unwrap();
    let name = ptsname(&main, Vec::new()).unwrap().into_string().unwrap();
    // Ctrl-D, so that nothing waits here forever
    std::fs::File::from(main.try_clone().unwrap())
        .write_all(b"\x04")
        .unwrap();
    let place = Workplace::new(&[]);
    let mut command = place.command(&["--library"]);
    let output = command.stdin(std::fs::File::open(name).unwrap()).output().unwrap();
    let message = "error: --library is for the modules of Python and JavaScript, which send a request in a pipe\n";
    assert_eq!(
        (output.status.code(), output.stderr.as_slice()),
        (Some(2), message.as_bytes())
    );
}

#[test]
fn the_call_stands_in_no_help() {
    let place = Workplace::new(&[]);
    for arguments in [&["--help"][..], &["help", "set"], &["completion", "bash"]] {
        assert!(!place.run(arguments).output.contains("--library"), "{arguments:?}");
    }
}

/// Only `get` gives a value, and every value is a text.
#[test]
fn an_env_file_gives_a_value_only_to_get() {
    let ask_env = |fields: &str| {
        let text = string("export PORT=80 # x\nSECRET='hunter2'\n");
        let fields = format!("\"file\": \".env\", \"text\": {text}, \"document\": null, {fields}");
        ask(&Workplace::new(&[]), &fields)
    };
    let change = |step: &str| {
        ask_env(&format!(
            "\"do\": \"change\", \"steps\": [{step}], \"create\": false, \"change_type\": false, \"parse\": false"
        ))
    };
    assert_eq!(
        ask_env("\"do\": \"get\", \"path\": \"PORT\"").0.trim(),
        "{\"value\": \"80\"}"
    );
    let paths = ask_env("\"do\": \"paths\", \"path\": \"\"");
    assert_eq!(paths.at("entries[1].path"), "SECRET");
    assert!(!paths.0.contains("hunter2"), "{}", paths.0);
    let expected = "export PORT=8080 # x\nSECRET='hunter2'\n";
    assert_eq!(change(&set("PORT", "8080")).at("text"), expected);
    assert_eq!(change(&set("PORT", "\"8080\"")).at("text"), expected);
    assert_eq!(change(&delete("SECRET")).at("text"), "export PORT=80 # x\n");
    change(&set("PORT", "[1]")).fails(".env: PORT: a .env file holds only single texts", "null", false);
}

/// The message names both lines, also for `update` and with `create`.
#[test]
fn a_name_inside_of_an_open_quote_is_not_added() {
    let text = string("HOST='hunter1\nPORT=1\nUSER='hunter2'\nPOTR=1\n");
    let message = ".env: PORT is on line 2, but the quote on line 1 is closed only on line 3, probably by the \
                   wrong one, close the quote on line 1 first";
    // bash finds an end for every quote
    let unclear = string("HOST='hunter1\nPORT=1\nUSER=' # hunter2'\nPOTR=1\n");
    let other_message = ".env: PORT is on line 2, but it is not clear if the value on line 1 really goes on to \
                         line 3, check the quotes on line 1 and on line 3 first";
    let step = || set("PORT", "\"hunter3\"");
    for (text, message, step) in [
        (&text, message, step()),
        (&unclear, other_message, step()),
        (
            &text,
            message,
            r#"{"update": "", "values": {"POTR": "2", "PORT": "hunter3"}}"#.into(),
        ),
    ] {
        for creates in [true, false] {
            let fields = format!(
                "\"file\": \".env\", \"text\": {text}, \"document\": null, \"do\": \"change\", \"steps\": [{step}], \
                 \"create\": {creates}, \"change_type\": false, \"parse\": false"
            );
            let answer = ask(&Workplace::new(&[]), &fields);
            answer.fails(message, "1", false);
            assert_eq!(answer.at("error.code"), "not-possible");
        }
    }
}

/// An expression and a block have the form of the JSON of Terraform, so a script can write back what it has read.
#[test]
fn a_file_of_terraform_goes_through_a_script_and_back() {
    const MAIN: &str = r#"module "vpc" {
  cidr = var.cidr # keep
  name = "p-${var.x}-$${y}"
  size = 2
  rule { port = 80 }
}
"#;
    let ask_hcl = |text: &str, fields: &str| {
        let text = string(text);
        let fields = format!("\"file\": \"main.tf\", \"text\": {text}, \"document\": null, {fields}");
        ask(&Workplace::new(&[]), &fields)
    };
    let change = |step: &str, parses: bool| {
        let more = "\"create\": false, \"change_type\": false";
        let fields = format!("\"do\": \"change\", \"steps\": [{step}], {more}, \"parse\": {parses}");
        ask_hcl(MAIN, &fields)
    };
    let data = r#"{"cidr": "${var.cidr}", "name": "p-${var.x}-$${y}", "size": 2, "rule": [{"port": 80}]}"#;
    for (path, value) in [
        ("module.vpc[0]", data),
        ("module.vpc", &format!("[{data}]")),
        ("module.vpc.cidr", r#""${var.cidr}""#),
        ("module.vpc.name", r#""p-${var.x}-$${y}""#),
        ("module.vpc.size", "2"),
        ("module.vpc.rule[0].port", "80"),
    ] {
        let answer = ask_hcl(MAIN, &format!("\"do\": \"get\", \"path\": \"{path}\""));
        assert_eq!(answer.0.trim(), format!("{{\"value\": {value}}}"), "{path}");
        assert_eq!(change(&set(path, value), false).at("text"), MAIN, "{path}");
    }
    let new = |text: &str| text.replace("80", "443").replace("var.cidr", "local.cidr");
    let whole = format!("[{}]", new(data));
    assert_eq!(change(&set("module.vpc", &whole), false).at("text"), new(MAIN));
    let update = r#"{"update": "module.vpc[0]", "values": {"cidr": "${local.cidr}", "size": 3}}"#;
    let expected = MAIN.replace("var.cidr", "local.cidr").replace("= 2", "= 3");
    assert_eq!(change(update, false).at("text"), expected);
    let answer = change(&set_text("module.vpc.cidr", "10.0.0.0/8"), false);
    assert_eq!(answer.at("text"), MAIN.replace("var.cidr", "\"10.0.0.0/8\""));
    let note = "module.vpc.cidr was an expression and is a text now";
    assert!(answer.0.contains(note), "{}", answer.0);
    let answer = change(&set_text("module.vpc.cidr", "f(var.a)"), true);
    assert_eq!(answer.at("text"), MAIN.replace("var.cidr", "f(var.a)"));
    let message = "main.tf: module.vpc.size: the new value is not valid HCL";
    change(&set_text("module.vpc.size", "1 +"), true).fails(message, "null", false);
    let broken = ask_hcl("a = {\n", "\"do\": \"get\", \"path\": \"a\"");
    broken.fails("main.tf: this is not valid HCL (line 1)", "1", false);
}
